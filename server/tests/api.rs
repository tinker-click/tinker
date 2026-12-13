//! The desktop app's `ApiStore` against the real server over a socket, with a
//! stand-in for Google so the whole sign-in can run.

// The helpers return ureq's own (large) error type.
#![allow(clippy::result_large_err)]

use axum::{
    extract::Form,
    http::HeaderMap,
    routing::{get, post},
    Json, Router,
};
use serde_json::{json, Value};
use std::{collections::HashMap, sync::Arc};
use tenkts_server::{Allow, Auth, Libraries, Provider};
use tenkts_store::{
    api::{testing::conformance, SignInPoll},
    ApiStore, SqliteStore, Store,
};

async fn spawn(router: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    format!("http://{addr}")
}

/// A pretend Google: the "code" is the person's first name; unknown names are
/// refused. Everyone has a verified `<name>@x.com`.
async fn fake_google() -> String {
    async fn token(Form(f): Form<HashMap<String, String>>) -> Json<Value> {
        match f.get("code").map(String::as_str) {
            Some(c)
                if f["client_secret"] == "secret" && f["grant_type"] == "authorization_code" =>
            {
                Json(json!({ "access_token": format!("at-{c}") }))
            }
            _ => Json(json!({ "error": "invalid_grant", "error_description": "bad code" })),
        }
    }
    async fn profile(headers: HeaderMap) -> Json<Value> {
        let t = headers["authorization"].to_str().unwrap();
        let name = t.strip_prefix("Bearer at-").unwrap();
        Json(json!({
            "sub": format!("sub-{name}"),
            "email": format!("{name}@x.com"),
            "email_verified": name != "unverified",
            "name": name,
        }))
    }
    spawn(
        Router::new()
            .route("/token", post(token))
            .route("/userinfo", get(profile)),
    )
    .await
}

struct Server {
    url: String,
    auth: Arc<Auth>,
}

async fn server_allowing(allow: &str) -> Server {
    server_with(allow, true).await
}

async fn server_with(allow: &str, ratings: bool) -> Server {
    server_set_up(allow, |auth| auth.with_ratings(ratings)).await
}

/// A server whose `Auth` is set up by `set_up`.
async fn server_set_up(allow: &str, set_up: impl FnOnce(Auth) -> Auth) -> Server {
    let google = fake_google().await;
    let mut p = Provider::google("client".into(), "secret".into());
    p.token_url = format!("{google}/token");
    p.profile_url = format!("{google}/userinfo");
    let auth = Arc::new(set_up(Auth::in_memory(
        vec![p],
        "https://tenkts.test",
        Allow::parse(allow),
    )));
    let url = spawn(tenkts_server::router(
        auth.clone(),
        Arc::new(Libraries::in_memory()),
    ))
    .await;
    Server { url, auth }
}

fn http() -> ureq::Agent {
    ureq::AgentBuilder::new().redirects(0).build()
}

/// What a person does: start in the app, approve in the browser, collect.
/// `who` is what the fake Google calls them. Returns the session token.
fn sign_in(url: &str, who: &str) -> Result<String, String> {
    sign_in_invited(url, who, "")
}

/// `sign_in` from the create-your-account card, with `invite` typed in.
fn sign_in_invited(url: &str, who: &str, invite: &str) -> Result<String, String> {
    let app = ApiStore::open(url, None).map_err(|e| e.to_string())?;
    let start = app
        .begin_signin("google", invite)
        .map_err(|e| e.to_string())?;
    assert!(start.url.contains("client_id=client"), "{}", start.url);
    assert!(start.url.contains(&format!("state={}", start.login_id)));
    assert!(matches!(
        app.poll_signin(&start).unwrap(),
        SignInPoll::Pending
    ));

    // The browser comes back from Google.
    let page = match http()
        .get(&format!(
            "{url}/v1/auth/callback/google?code={who}&state={}",
            start.login_id
        ))
        .call()
    {
        Ok(r) => r.into_string().unwrap(),
        Err(ureq::Error::Status(_, r)) => {
            let body = r.into_string().unwrap();
            return match app.poll_signin(&start).unwrap() {
                SignInPoll::Error { message } => {
                    assert!(body.contains("Sign-in failed"), "{body}");
                    Err(message)
                }
                other => panic!("expected an error, got {other:?}"),
            };
        }
        Err(e) => panic!("{e}"),
    };
    assert!(
        page.contains(&start.code),
        "the page shows the code of the sign-in"
    );
    // Not signed in until the person confirms.
    assert!(matches!(
        app.poll_signin(&start).unwrap(),
        SignInPoll::Pending
    ));
    assert!(!app.is_signed_in());

    // Whoever started the sign-in knows its id, but cannot press Confirm for the person.
    assert!(http()
        .post(&format!("{url}/v1/auth/confirm"))
        .send_form(&[("state", &start.login_id)])
        .is_err());
    assert!(http()
        .post(&format!("{url}/v1/auth/confirm"))
        .send_form(&[("state", &start.login_id), ("key", &start.poll_key)])
        .is_err());
    assert!(matches!(
        app.poll_signin(&start).unwrap(),
        SignInPoll::Pending
    ));

    http()
        .post(&format!("{url}/v1/auth/confirm"))
        .send_form(&[("state", &start.login_id), ("key", confirm_key(&page))])
        .unwrap();
    match app.poll_signin(&start).unwrap() {
        SignInPoll::Ok { token, user } => {
            assert_eq!(user.email, format!("{who}@x.com"));
            assert!(app.is_signed_in());
            // The session can be collected only once.
            assert!(matches!(
                app.poll_signin(&start).unwrap(),
                SignInPoll::Error { .. }
            ));
            Ok(token)
        }
        other => panic!("expected to be signed in, got {other:?}"),
    }
}

/// The key the Confirm button of the sign-in page sends.
fn confirm_key(page: &str) -> &str {
    let (_, rest) = page
        .split_once("name=\"key\" value=\"")
        .expect("the page has the confirm key");
    rest.split('"').next().unwrap()
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(f).await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn signing_in_gives_a_library_that_conforms_over_http() {
    let s = server_allowing("*").await;
    blocking(move || {
        let token = sign_in(&s.url, "ann").unwrap();
        let client = ApiStore::connect(&s.url, &token).unwrap();
        assert_eq!(client.me().unwrap().unwrap().email, "ann@x.com");
        assert_eq!(client.providers(), ["google", "password"]);
        conformance(&client);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_server_notes_which_app_and_system_each_session_uses() {
    let s = server_allowing("*").await;
    blocking(move || {
        let token = sign_in(&s.url, "ann").unwrap();
        let ann = s.auth.user_for_token(&token).unwrap();
        // An app that does not say (a server, or one too old): nothing known.
        ApiStore::connect(&s.url, &token).unwrap();
        assert!(s.auth.clients(&ann.id).is_empty());
        // What the desktop app sets once at start; the OnceLock is this test binary's.
        tenkts_store::api::set_client("0.9.1", "windows x86_64");
        ApiStore::connect(&s.url, &token).unwrap();
        assert_eq!(
            s.auth.clients(&ann.id),
            [("0.9.1".to_string(), "windows x86_64".to_string())]
        );
        // A phone signed in as well, sending the headers itself.
        let phone = sign_in(&s.url, "ann").unwrap();
        http()
            .get(&format!("{}/v1/auth/me", s.url))
            .set("Authorization", &format!("Bearer {phone}"))
            .set("X-Tinker-Version", "0.9.0")
            .set("X-Tinker-OS", "iOS 18.1")
            .call()
            .unwrap();
        let both = s.auth.clients(&ann.id);
        assert_eq!(both.len(), 2, "{both:?}");
        assert!(
            both.contains(&("0.9.0".into(), "iOS 18.1".into())),
            "{both:?}"
        );
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn everybody_has_a_library_of_their_own() {
    let s = server_allowing("*").await;
    blocking(move || {
        let ann = ApiStore::connect(&s.url, &sign_in(&s.url, "ann").unwrap()).unwrap();
        let bob = ApiStore::connect(&s.url, &sign_in(&s.url, "bob").unwrap()).unwrap();
        ann.insert_app("clock", "Clock", "<p>clock</p>", "p", "m", "")
            .unwrap();
        assert_eq!(ann.count_apps().unwrap(), 1);
        assert_eq!(bob.count_apps().unwrap(), 0);
        // Signing in again is the same person, with the same library.
        let again = ApiStore::connect(&s.url, &sign_in(&s.url, "ann").unwrap()).unwrap();
        assert_eq!(again.count_apps().unwrap(), 1);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn every_device_of_an_account_gets_the_same_gun_pair() {
    let s = server_allowing("*").await;
    blocking(move || {
        const PUB: &str = "PowQqzMVPdcYScnt1bBe60WqYVt9G5_Hbu8hjuquwAs.IpTHX7GhwDKXg2bPgfWsXJwxMXUrOqSgeW4x5taZWyI";
        let pair = serde_json::json!({ "pub": PUB, "epub": PUB, "priv": "a".repeat(43), "epriv": "b".repeat(43) });
        let laptop = ApiStore::connect(&s.url, &sign_in(&s.url, "ann").unwrap()).unwrap();
        assert!(laptop.gun_pair().unwrap().is_none(), "no pair before a device keeps one");
        laptop.gun_save_pair(&pair).unwrap();
        // Another sign-in of the same account (another device) gets the same pair.
        let phone = ApiStore::connect(&s.url, &sign_in(&s.url, "ann").unwrap()).unwrap();
        assert_eq!(phone.gun_pair().unwrap(), Some(pair.clone()));
        // Someone else gets nothing of it, and cannot register it as theirs.
        let bob = ApiStore::connect(&s.url, &sign_in(&s.url, "bob").unwrap()).unwrap();
        assert!(bob.gun_pair().unwrap().is_none());
        assert!(bob.gun_save_pair(&pair).is_err());
        // A pair whose halves do not match is refused.
        let mut odd = pair.clone();
        odd["priv"] = "x".into();
        assert!(laptop.gun_save_pair(&odd).is_err());
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sent_app_reaches_the_library_only_once_accepted() {
    let s = server_allowing("*").await;
    blocking(move || {
        let ann = ApiStore::connect(&s.url, &sign_in(&s.url, "ann").unwrap()).unwrap();
        let bob = ApiStore::connect(&s.url, &sign_in(&s.url, "bob").unwrap()).unwrap();
        let id = ann
            .insert_app("a clock", "Clock", "<p>clock</p>", "p", "m", "")
            .unwrap();
        assert!(ann.inbox_send("nobody@x.com", id, "").is_err());
        assert!(
            ann.inbox_send("bob@x.com", id + 100, "").is_err(),
            "not in ann's library"
        );
        ann.inbox_send("Bob@x.com", id, "for you").unwrap();

        // Waiting in Bob's inbox, not in his library.
        assert_eq!(bob.count_apps().unwrap(), 0);
        let items = bob.inbox(true).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(
            (
                items[0].title.as_str(),
                items[0].prompt.as_str(),
                items[0].note.as_str(),
                items[0].from_email.as_str()
            ),
            ("Clock", "a clock", "for you", "ann@x.com")
        );
        assert!(ann.inbox(true).unwrap().is_empty());
        assert!(
            ann.inbox_app(items[0].id).unwrap().is_none(),
            "only Bob reads it"
        );
        let sent = bob.inbox_app(items[0].id).unwrap().unwrap();
        assert_eq!(sent.html, "<p>clock</p>");

        // Accepting is copying it into the library, then taking it out of the inbox.
        bob.insert_app(
            &sent.item.prompt,
            &sent.item.title,
            &sent.html,
            "shared",
            "",
            "",
        )
        .unwrap();
        bob.inbox_remove(sent.item.id).unwrap();
        assert!(bob.inbox(true).unwrap().is_empty());
        assert_eq!(bob.list_apps().unwrap()[0].title, "Clock");
        bob.inbox_remove(sent.item.id).unwrap();

        // Declining throws it away.
        ann.inbox_send("bob@x.com", id, "").unwrap();
        let again = bob.inbox(true).unwrap();
        bob.inbox_remove(again[0].id).unwrap();
        assert!(bob.inbox(true).unwrap().is_empty());
        assert_eq!(bob.count_apps().unwrap(), 1);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn public_apps_are_visible_to_others_and_private_ones_are_not() {
    let s = server_allowing("*").await;
    blocking(move || {
        let (ann_token, bob_token) = (
            sign_in(&s.url, "ann").unwrap(),
            sign_in(&s.url, "bob").unwrap(),
        );
        let ann = ApiStore::connect(&s.url, &ann_token).unwrap();
        let id = ann
            .insert_app("clock", "Clock", "<p>clock</p>", "p", "m", "")
            .unwrap();
        #[allow(clippy::result_large_err)]
        let get = |token: &str, path: &str| {
            http()
                .get(&format!("{}{path}", s.url))
                .set("Authorization", &format!("Bearer {token}"))
                .call()
        };
        let list = |token: &str| -> Vec<Value> {
            get(token, "/v1/public/apps").unwrap().into_json().unwrap()
        };

        // Private by default: Bob sees nothing and cannot open it by guessing.
        assert!(list(&bob_token).is_empty());
        let owner = ann.me().unwrap().unwrap().id;
        let path = format!("/v1/public/apps/{owner}/{id}");
        assert!(matches!(
            get(&bob_token, &path),
            Err(ureq::Error::Status(404, _))
        ));

        assert!(ann.set_app_public(id, true).unwrap());
        let seen = list(&bob_token);
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0]["title"], "Clock");
        assert_eq!(seen[0]["design_system"], Value::Null);
        assert!(ann
            .set_app_design_system(id, Some("Luminous Docs"))
            .unwrap());
        assert_eq!(list(&bob_token)[0]["design_system"], "Luminous Docs");
        let app: Value = get(&bob_token, &path).unwrap().into_json().unwrap();
        assert_eq!(app["html"], "<p>clock</p>");
        // Your own are listed too, flagged as yours.
        let own = list(&ann_token);
        assert_eq!((own.len(), &own[0]["mine"]), (1, &Value::Bool(true)));
        assert_eq!(seen[0]["mine"], false);
        // The request that made it stays the owner's until they share it too.
        assert_eq!(
            (&seen[0]["prompt"], &own[0]["prompt"]),
            (&Value::from(""), &Value::from("clock"))
        );
        // The description is written to be seen: everyone gets it, and finds the app by it.
        assert_eq!(seen[0].get("description"), None);
        assert!(ann
            .set_app_description(id, "A clock with big hands")
            .unwrap());
        let seen = list(&bob_token);
        assert_eq!(
            (&seen[0]["description"], &seen[0]["prompt"]),
            (&Value::from("A clock with big hands"), &Value::from(""))
        );
        let found: Value = get(&bob_token, "/v1/public/apps?limit=10&q=hands")
            .unwrap()
            .into_json()
            .unwrap();
        assert_eq!(found["total"], 1);
        assert!(ann.set_app_description(id, "").unwrap());
        assert_eq!(list(&bob_token)[0].get("description"), None);
        assert!(ann.set_app_prompts_public(id, true).unwrap());
        assert_eq!(list(&bob_token)[0]["prompt"], "clock");

        // Without signing in, only apps marked anon_readable can be seen; a bad token is refused.
        assert!(list("").is_empty());
        assert!(matches!(get("", &path), Err(ureq::Error::Status(404, _))));
        assert!(matches!(
            get("tk_bad", "/v1/public/apps"),
            Err(ureq::Error::Status(401, _))
        ));
        assert!(ann.set_app_anon_readable(id, true).unwrap());
        let anon = list("");
        assert_eq!(
            (anon.len(), &anon[0]["title"], &anon[0]["mine"]),
            (1, &Value::from("Clock"), &Value::Bool(false))
        );
        let app: Value = get("", &path).unwrap().into_json().unwrap();
        assert_eq!(app["html"], "<p>clock</p>");
        // Ratings and everything else still need a token; a private app stays hidden.
        assert!(matches!(
            get("", &format!("{path}/ratings")),
            Err(ureq::Error::Status(401, _))
        ));
        ann.set_app_public(id, false).unwrap();
        assert!(list("").is_empty());
        ann.set_app_public(id, true).unwrap();

        ann.set_app_public(id, false).unwrap();
        assert!(list(&bob_token).is_empty());
        assert!(list(&ann_token).is_empty());
        assert!(matches!(
            get(&bob_token, &path),
            Err(ureq::Error::Status(404, _))
        ));
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_public_apps_come_in_pages_that_fit_the_query() {
    use tenkts_store::PublicQuery;
    let s = server_allowing("*").await;
    blocking(move || {
        let ann = ApiStore::connect(&s.url, &sign_in(&s.url, "ann").unwrap()).unwrap();
        let bob = ApiStore::connect(&s.url, &sign_in(&s.url, "bob").unwrap()).unwrap();
        let owner = ann.me().unwrap().unwrap().id;
        let mut ids = Vec::new();
        for i in 0..5 {
            let id = ann
                .insert_app(
                    &format!("secret plan {i}"),
                    &format!("Clock {i}"),
                    "<p>c</p>",
                    "p",
                    "m",
                    "",
                )
                .unwrap();
            ann.set_app_public(id, true).unwrap();
            ids.push(id);
        }
        let private = ann
            .insert_app("hidden", "Hidden", "<p>h</p>", "p", "m", "")
            .unwrap();
        let bobs = bob
            .insert_app("tea", "Tea timer", "<p>t</p>", "p", "m", "")
            .unwrap();
        bob.set_app_public(bobs, true).unwrap();
        let q = |f: fn(&mut PublicQuery)| {
            let mut q = PublicQuery {
                limit: Some(2),
                ..Default::default()
            };
            f(&mut q);
            q
        };

        // Page by page, nothing twice and nothing left out.
        let mut query = q(|_| {});
        let mut seen = Vec::new();
        loop {
            let page = bob.public_page(&query).unwrap();
            assert_eq!((page.total, page.all, page.mine), (6, 6, 1));
            assert!(page.apps.len() <= 2);
            seen.extend(page.apps.iter().map(|a| (a.owner.clone(), a.id)));
            match page.next {
                Some(next) => query.cursor = Some(next),
                None => break,
            }
        }
        let distinct: std::collections::HashSet<_> = seen.iter().collect();
        assert_eq!((seen.len(), distinct.len()), (6, 6));
        assert!(!seen.contains(&(owner.clone(), private)));

        // Filters, and a word of the name and one of the owner's together.
        let page = bob.public_page(&q(|q| q.hide_mine = true)).unwrap();
        assert_eq!((page.total, page.apps.iter().any(|a| a.mine)), (5, false));
        let page = bob.public_page(&q(|q| q.q = "ann CLOCK".into())).unwrap();
        assert_eq!(page.total, 5);
        assert_eq!(
            bob.public_page(&q(|q| q.q = "tea".into())).unwrap().apps[0].title,
            "Tea timer"
        );
        let by_name = bob.public_page(&q(|q| q.sort = "name".into())).unwrap();
        assert_eq!(by_name.apps[0].title, "Clock 0");
        let mut only_ann = q(|_| {});
        only_ann.owner = owner.clone();
        assert_eq!(bob.public_page(&only_ann).unwrap().total, 5);

        // A request its owner keeps to themselves cannot be found by searching for it.
        assert_eq!(
            bob.public_page(&q(|q| q.q = "secret".into()))
                .unwrap()
                .total,
            0
        );
        assert_eq!(
            ann.public_page(&q(|q| q.q = "secret".into()))
                .unwrap()
                .total,
            5
        );
        ann.set_app_prompts_public(ids[0], true).unwrap();
        let found = bob.public_page(&q(|q| q.q = "secret".into())).unwrap();
        assert_eq!(
            (found.total, found.apps[0].prompt.as_str()),
            (1, "secret plan 0")
        );

        // Categories and design systems.
        ann.set_app_category(ids[1], "games").unwrap();
        ann.set_app_design_system(ids[2], Some("Luminous Docs"))
            .unwrap();
        assert_eq!(
            bob.public_page(&q(|q| q.category = "games".into()))
                .unwrap()
                .total,
            1
        );
        assert_eq!(
            bob.public_page(&q(|q| q.category = "other".into()))
                .unwrap()
                .total,
            5
        );
        let designed = bob
            .public_page(&q(|q| q.design = "ds:Luminous Docs".into()))
            .unwrap();
        assert_eq!(
            (designed.total, designed.designs.as_slice()),
            (1, ["Luminous Docs".to_string()].as_slice())
        );
        assert_eq!(
            bob.public_page(&q(|q| q.design = "none".into()))
                .unwrap()
                .total,
            5
        );

        // The limit is capped.
        let mut big = q(|_| {});
        big.limit = Some(100_000);
        assert_eq!(big.window().1, tenkts_store::PUBLIC_PAGE_MAX);
        assert_eq!(bob.public_page(&big).unwrap().apps.len(), 6);

        // One app, for the screens that need only that; and the old way, all at once.
        let info = bob.public_app_info(&owner, ids[3]).unwrap().unwrap();
        assert_eq!(
            (
                info.title.as_str(),
                info.owner_name.as_str(),
                info.prompt.as_str()
            ),
            ("Clock 3", "ann", "")
        );
        assert!(bob.public_app_info(&owner, private).unwrap().is_none());
        assert_eq!(bob.public_apps().unwrap().len(), 6);
        // A change shows at once, in the list and in the lookup.
        ann.set_app_title(ids[3], "Renamed").unwrap();
        assert_eq!(
            bob.public_app_info(&owner, ids[3]).unwrap().unwrap().title,
            "Renamed"
        );
        ann.set_app_public(ids[3], false).unwrap();
        assert!(bob.public_app_info(&owner, ids[3]).unwrap().is_none());
        assert_eq!(bob.public_page(&q(|_| {})).unwrap().total, 5);
        // Without signing in: nothing but what is marked for that.
        let anon = ApiStore::open(&s.url, None).unwrap();
        assert_eq!(anon.public_page(&q(|_| {})).unwrap().all, 0);
        assert!(anon.public_app_info(&owner, ids[4]).unwrap().is_none());
        ann.set_app_anon_readable(ids[4], true).unwrap();
        let open = anon.public_page(&q(|_| {})).unwrap();
        assert_eq!((open.all, open.mine, open.apps[0].id), (1, 0, ids[4]));
        assert!(anon.public_app_info(&owner, ids[4]).unwrap().is_some());
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn design_systems_come_without_guides_until_one_is_asked_for() {
    let s = server_allowing("*").await;
    blocking(move || {
        let ann = ApiStore::connect(&s.url, &sign_in(&s.url, "ann").unwrap()).unwrap();
        let bob = ApiStore::connect(&s.url, &sign_in(&s.url, "bob").unwrap()).unwrap();
        let list = |public: bool, guide: &str| {
            json!([{ "id": "ds-nordic", "name": "Nordic", "public": public, "colors": [], "guide": guide }]).to_string()
        };
        ann.meta_set("design_systems", &list(true, "A long guide"));
        let brief = bob.public_design_systems_brief().unwrap();
        assert_eq!((brief.len(), brief[0]["guide"].is_null()), (1, true));
        let id = brief[0]["id"].as_str().unwrap().to_string();
        assert_eq!(bob.public_design_system(&id).unwrap().unwrap()["guide"], "A long guide");
        assert_eq!(bob.public_design_systems().unwrap()[0]["guide"], "A long guide");
        // Not your own, and a change shows at once.
        assert!(ann.public_design_systems_brief().unwrap().is_empty());
        assert!(ann.public_design_system(&id).unwrap().is_none());
        ann.meta_set("design_systems", &list(true, "Shorter"));
        assert_eq!(bob.public_design_system(&id).unwrap().unwrap()["guide"], "Shorter");
        ann.meta_set("design_systems", &list(false, "Shorter"));
        assert!(bob.public_design_system(&id).unwrap().is_none());
        assert!(bob.public_design_systems_brief().unwrap().is_empty());
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn public_themes_come_without_logos_until_one_is_asked_for() {
    let s = server_allowing("*").await;
    blocking(move || {
        let ann = ApiStore::connect(&s.url, &sign_in(&s.url, "ann").unwrap()).unwrap();
        let bob = ApiStore::connect(&s.url, &sign_in(&s.url, "bob").unwrap()).unwrap();
        let list = |logo: &str| {
            json!([{ "id": "custom-sea", "name": "Sea", "public": true, "logo": logo }]).to_string()
        };
        ann.meta_set("custom_themes", &list("data:image/png;base64,AA"));
        let brief = bob.public_themes_brief().unwrap();
        assert!(brief[0]["logo"].is_null());
        let id = brief[0]["id"].as_str().unwrap().to_string();
        let rev = brief[0]["logo_rev"].clone();
        assert!(rev.is_string());
        assert_eq!(
            bob.public_theme(&id).unwrap().unwrap()["logo"],
            "data:image/png;base64,AA"
        );
        assert!(ann.public_theme(&id).unwrap().is_none());
        ann.meta_set("custom_themes", &list("data:image/png;base64,BB"));
        assert_ne!(bob.public_themes_brief().unwrap()[0]["logo_rev"], rev);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn inbox_pictures_are_the_receivers_and_my_apps_come_in_pages() {
    use tenkts_store::{files::VFileQuery, AppsQuery};
    let s = server_allowing("*").await;
    blocking(move || {
        let ann = ApiStore::connect(&s.url, &sign_in(&s.url, "ann").unwrap()).unwrap();
        let bob = ApiStore::connect(&s.url, &sign_in(&s.url, "bob").unwrap()).unwrap();
        let id = ann
            .insert_app("clock", "Clock", "<p>c</p>", "p", "m", "")
            .unwrap();
        ann.set_app_thumb(id, Some("data:image/png;base64,AA"))
            .unwrap();
        ann.inbox_send("bob@x.com", id, "").unwrap();
        let sent = bob.inbox(false).unwrap()[0].id;
        assert_eq!(
            bob.inbox_thumb(sent).unwrap().as_deref(),
            Some("data:image/png;base64,AA")
        );
        assert_eq!(ann.inbox_thumb(sent).unwrap(), None);

        let page = ann
            .apps_page(&AppsQuery {
                limit: Some(10),
                q: "CLOCK".into(),
                ..Default::default()
            })
            .unwrap();
        assert_eq!((page.total, page.all, page.apps[0].id), (1, 1, id));
        assert_eq!(bob.vfile_page(&VFileQuery::default()).unwrap().total, 0);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_kept_list_is_brought_up_to_date_one_app_at_a_time() {
    let s = server_allowing("*").await;
    blocking(move || {
        let ann = ApiStore::connect(&s.url, &sign_in(&s.url, "ann").unwrap()).unwrap();
        let bob = ApiStore::connect(&s.url, &sign_in(&s.url, "bob").unwrap()).unwrap();
        let clock = ann
            .insert_app("clock", "Clock", "<p>c</p>", "p", "m", "")
            .unwrap();
        let timer = ann
            .insert_app("timer", "Timer", "<p>t</p>", "p", "m", "")
            .unwrap();
        ann.update_app(clock, "smaller", "<p>c2</p>", "p", "m")
            .unwrap();
        let theirs = bob
            .insert_app("notes", "Notes", "<p>n</p>", "p", "m", "")
            .unwrap();

        // Opening one app changes its fingerprint only.
        let before = ann.app_revs().unwrap();
        assert_eq!(
            before.iter().map(|r| r.0).collect::<Vec<_>>(),
            [clock, timer]
        );
        ann.touch(timer).unwrap();
        let after = ann.app_revs().unwrap();
        assert_eq!(before[0], after[0]);
        assert_ne!(before[1], after[1]);

        // The whole chain of requests comes back, and only of one's own apps.
        let got = ann.apps_by_ids(&[clock, theirs]).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(
            (got[0].id, got[0].prompt.as_str()),
            (clock, "clock → smaller")
        );
        assert!(bob.apps_by_ids(&[clock, timer]).unwrap().is_empty());
        assert_eq!(bob.app_revs().unwrap().len(), 1);
        assert!(ann.apps_by_ids(&vec![clock; 501]).is_err());

        // A deleted app leaves both.
        ann.delete_current(timer).unwrap();
        assert_eq!(ann.app_revs().unwrap().len(), 1);
        assert!(ann.apps_by_ids(&[timer]).unwrap().is_empty());
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn checking_the_inbox_needs_no_pictures_and_a_library_gives_fingerprints() {
    let s = server_allowing("*").await;
    blocking(move || {
        let ann = ApiStore::connect(&s.url, &sign_in(&s.url, "ann").unwrap()).unwrap();
        let bob = ApiStore::connect(&s.url, &sign_in(&s.url, "bob").unwrap()).unwrap();
        let id = ann
            .insert_app("clock", "Clock", "<p>c</p>", "p", "m", "")
            .unwrap();
        ann.update_app(id, "smaller", "<p>c2</p>", "p", "m")
            .unwrap();
        ann.set_app_thumb(id, Some("data:image/png;base64,AA"))
            .unwrap();
        ann.inbox_send("bob@x.com", id, "").unwrap();
        assert!(bob.inbox(true).unwrap()[0].thumb.is_some());
        let polled = bob.inbox(false).unwrap();
        assert_eq!(
            (polled[0].title.as_str(), polled[0].thumb.is_none()),
            ("Clock", true)
        );

        let revs = ann.app_thumb_revs().unwrap();
        assert_eq!((revs.len(), revs[0].0), (1, id));
        assert!(bob.app_thumb_revs().unwrap().is_empty());
        assert_eq!(ann.app_briefs(5).unwrap()[0].prompt, "clock");
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn public_themes_are_shown_to_others_until_made_private() {
    let s = server_allowing("*").await;
    blocking(move || {
        let ann = ApiStore::connect(&s.url, &sign_in(&s.url, "ann").unwrap()).unwrap();
        let bob = ApiStore::connect(&s.url, &sign_in(&s.url, "bob").unwrap()).unwrap();
        let palette = json!({"bg": "#ffffff", "fg": "#000000"});
        let theme = |public: bool| {
            json!([
                {"id": "custom-acme", "name": "Acme", "light": palette, "dark": palette,
                 "radius": 8, "public": public, "secret": "not shared"},
                {"id": "custom-draft", "name": "Draft", "light": palette, "dark": palette},
            ])
            .to_string()
        };

        // Private by default: nobody else sees them.
        ann.meta_store("custom_themes", &theme(false)).unwrap();
        assert!(bob.public_themes().unwrap().is_empty());

        ann.meta_store("custom_themes", &theme(true)).unwrap();
        let seen = bob.public_themes().unwrap();
        assert_eq!(seen.len(), 1);
        let t = &seen[0];
        assert_eq!(
            (&t["name"], &t["radius"], &t["owner_name"]),
            (&json!("Acme"), &json!(8), &json!("ann"))
        );
        let id = t["id"].as_str().unwrap();
        assert!(id.starts_with("public-") && id.ends_with("-acme"), "{id}");
        // Only the theme's own fields go out, and never your own back to you.
        assert!(t.get("secret").is_none() && t.get("public").is_none());
        assert!(ann.public_themes().unwrap().is_empty());
        // The same id every time, so a chosen theme stays chosen.
        assert_eq!(bob.public_themes().unwrap()[0]["id"], t["id"]);

        ann.meta_store("custom_themes", &theme(false)).unwrap();
        assert!(bob.public_themes().unwrap().is_empty());
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn public_design_systems_are_shown_to_others_until_made_private() {
    let s = server_allowing("*").await;
    blocking(move || {
        let ann = ApiStore::connect(&s.url, &sign_in(&s.url, "ann").unwrap()).unwrap();
        let bob = ApiStore::connect(&s.url, &sign_in(&s.url, "bob").unwrap()).unwrap();
        let list = |public: bool| {
            json!([
                {"id": "ds-acme", "name": "Acme", "about": "Bold", "guide": "8 px grid.",
                 "colors": [{"name": "Ink", "value": "#111111"}], "fonts": [],
                 "public": public, "secret": "not shared"},
                {"id": "ds-draft", "name": "Draft", "colors": [{"name": "Ink", "value": "#222222"}]},
            ])
            .to_string()
        };

        ann.meta_store("design_systems", &list(false)).unwrap();
        assert!(bob.public_design_systems().unwrap().is_empty());

        ann.meta_store("design_systems", &list(true)).unwrap();
        let seen = bob.public_design_systems().unwrap();
        assert_eq!(seen.len(), 1);
        let d = &seen[0];
        assert_eq!(
            (&d["name"], &d["guide"], &d["owner_name"]),
            (&json!("Acme"), &json!("8 px grid."), &json!("ann"))
        );
        assert_eq!(d["colors"][0]["value"], "#111111");
        let id = d["id"].as_str().unwrap();
        assert!(id.starts_with("public-") && id.ends_with("-acme"), "{id}");
        assert!(d.get("secret").is_none() && d.get("public").is_none());
        assert!(ann.public_design_systems().unwrap().is_empty());

        ann.meta_store("design_systems", &list(false)).unwrap();
        assert!(bob.public_design_systems().unwrap().is_empty());
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn public_apps_can_be_rated_and_commented() {
    let s = server_allowing("*").await;
    blocking(move || {
        let (ann_token, bob_token) = (
            sign_in(&s.url, "ann").unwrap(),
            sign_in(&s.url, "bob").unwrap(),
        );
        let cy_token = sign_in(&s.url, "cy").unwrap();
        let ann = ApiStore::connect(&s.url, &ann_token).unwrap();
        let bob = ApiStore::connect(&s.url, &bob_token).unwrap();
        let cy = ApiStore::connect(&s.url, &cy_token).unwrap();
        let id = ann
            .insert_app("clock", "Clock", "<p>clock</p>", "p", "m", "")
            .unwrap();
        let owner = ann.me().unwrap().unwrap().id;

        // A private app cannot be rated or even looked up.
        assert!(bob.rate_app(&owner, id, 5, "nice").is_err());
        assert!(bob.app_ratings(&owner, id).is_err());
        ann.set_app_public(id, true).unwrap();

        // Unrated to begin with.
        let listed = bob.public_apps().unwrap();
        assert_eq!((listed[0].rating, listed[0].ratings), (0.0, 0));

        // Stars are 1 to 5, and you cannot rate your own app.
        assert!(bob.rate_app(&owner, id, 0, "").is_err());
        assert!(bob.rate_app(&owner, id, 6, "").is_err());
        assert!(ann.rate_app(&owner, id, 5, "mine is best").is_err());

        bob.rate_app(&owner, id, 5, "  Great  ").unwrap();
        cy.rate_app(&owner, id, 2, "").unwrap();
        let listed = ann.public_apps().unwrap();
        assert_eq!((listed[0].rating, listed[0].ratings), (3.5, 2));

        // Rating again replaces the earlier rating.
        bob.rate_app(&owner, id, 4, "Good").unwrap();
        let seen = cy.app_ratings(&owner, id).unwrap();
        assert_eq!(seen.len(), 2);
        let bobs = seen.iter().find(|r| r.user_name == "bob").unwrap();
        assert_eq!(
            (bobs.stars, bobs.comment.as_str(), bobs.mine),
            (4, "Good", false)
        );
        assert!(seen.iter().find(|r| r.user_name == "cy").unwrap().mine);
        assert_eq!(ann.public_apps().unwrap()[0].rating, 3.0);

        // Withdrawing, and making the app private again hides everything.
        cy.unrate_app(&owner, id).unwrap();
        assert_eq!(ann.public_apps().unwrap()[0].ratings, 1);
        ann.set_app_public(id, false).unwrap();
        assert!(bob.app_ratings(&owner, id).is_err());
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn no_session_no_library() {
    let s = server_allowing("*").await;
    blocking(move || {
        let err = ApiStore::connect(&s.url, "tk_not-a-session")
            .err()
            .expect("must fail")
            .to_string();
        assert!(err.contains("signed_out"), "{err}");
        let err = ApiStore::connect("http://127.0.0.1:1", "x")
            .err()
            .expect("must fail")
            .to_string();
        assert!(err.contains("could not reach"), "{err}");

        // Without a token the app can still reach the server, and knows it must sign in.
        let anon = ApiStore::open(&s.url, None).unwrap();
        assert!(!anon.is_signed_in());
        assert!(anon.me().unwrap().is_none());
        for path in ["/v1/rpc/count_apps", "/v1/export", "/v1/files/1/data"] {
            let r = http().post(&format!("{}{path}", s.url)).send_string("null");
            assert!(
                matches!(
                    r,
                    Err(ureq::Error::Status(401, _) | ureq::Error::Status(405, _))
                ),
                "{path}"
            );
        }
        assert!(matches!(
            http()
                .post(&format!("{}/v1/rpc/count_apps", s.url))
                .send_string("null"),
            Err(ureq::Error::Status(401, _))
        ));
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn signing_out_ends_the_session() {
    let s = server_allowing("*").await;
    blocking(move || {
        let token = sign_in(&s.url, "ann").unwrap();
        let client = ApiStore::connect(&s.url, &token).unwrap();
        client.sign_out();
        assert!(!client.is_signed_in());
        assert!(ApiStore::connect(&s.url, &token).is_err());
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_people_on_the_list_get_in() {
    let s = server_allowing("ann@x.com").await;
    blocking(move || {
        sign_in(&s.url, "ann").unwrap();
        let err = sign_in(&s.url, "bob").unwrap_err();
        assert!(err.contains("bob@x.com is not allowed"), "{err}");
        let err = sign_in(&s.url, "unverified").unwrap_err();
        assert!(err.contains("verified email"), "{err}");
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sign_in_cannot_be_hijacked_or_replayed() {
    let s = server_allowing("*").await;
    blocking(move || {
        let app = ApiStore::open(&s.url, None).unwrap();
        let start = app.begin_signin("google", "").unwrap();

        // Someone who knows only the (public) login id cannot collect the session.
        let mut stolen = start.clone();
        stolen.poll_key = "guess".into();
        assert!(matches!(
            app.poll_signin(&stolen).unwrap(),
            SignInPoll::Error { .. }
        ));
        assert!(!app.is_signed_in());

        // The browser step cannot be skipped, nor made up.
        assert!(http()
            .post(&format!("{}/v1/auth/confirm", s.url))
            .send_form(&[("state", &start.login_id)])
            .is_err());
        assert!(http()
            .get(&format!(
                "{}/v1/auth/callback/google?code=ann&state=nope",
                s.url
            ))
            .call()
            .is_err());
        assert!(app.begin_signin("myspace", "").is_err());

        // A callback without a code ends the attempt.
        let bad = app.begin_signin("google", "").unwrap();
        let r = http()
            .get(&format!(
                "{}/v1/auth/callback/google?code=&state={}",
                s.url, bad.login_id
            ))
            .call();
        assert!(matches!(r, Err(ureq::Error::Status(400, _))));
        match app.poll_signin(&bad).unwrap() {
            SignInPoll::Error { message } => assert!(message.contains("no code"), "{message}"),
            other => panic!("{other:?}"),
        }

        // The confirmation page cannot be framed (no click-jacking of the button).
        let ok = app.begin_signin("google", "").unwrap();
        let r = http()
            .get(&format!(
                "{}/v1/auth/callback/google?code=ann&state={}",
                s.url, ok.login_id
            ))
            .call()
            .unwrap();
        assert_eq!(r.header("x-frame-options"), Some("DENY"));
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn exports_and_merges_whole_libraries() {
    let s = server_allowing("*").await;
    blocking(move || {
        let client = ApiStore::connect(&s.url, &sign_in(&s.url, "ann").unwrap()).unwrap();
        let _dir_tmp = tempfile::tempdir().unwrap();
        let dir = _dir_tmp.path().to_path_buf();
        std::fs::create_dir_all(&dir).unwrap();

        // A local library with one app, merged into the server twice.
        let local_path = dir.join("local.sqlite");
        {
            let local = SqliteStore::open(local_path.clone()).unwrap();
            local
                .insert_app("clock", "Clock", "<p>clock</p>", "p", "m", "")
                .unwrap();
        }
        let first = client.merge_from_file(&local_path).unwrap();
        assert_eq!(first["apps"], 1);
        let again = client.merge_from_file(&local_path).unwrap();
        assert_eq!(again["apps"], 0);
        assert_eq!(client.count_apps().unwrap(), 1);

        // The server's whole library comes back as a SQLite file.
        let out = dir.join("export.sqlite");
        client.export_to(&out).unwrap();
        let copy = SqliteStore::open(out).unwrap();
        assert_eq!(copy.count_apps().unwrap(), 1);

        // Garbage is rejected with a message, not a crash.
        let junk = dir.join("junk.sqlite");
        std::fs::write(&junk, "not a database").unwrap();
        assert!(client.merge_from_file(&junk).is_err());
        assert!(client.import_from(&junk).is_err());
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn my_account_gives_my_data_and_deletes_it_all() {
    let s = server_allowing("*").await;
    blocking(move || {
        let ann = ApiStore::connect(&s.url, &sign_in(&s.url, "ann").unwrap()).unwrap();
        let bob = ApiStore::connect(&s.url, &sign_in(&s.url, "bob").unwrap()).unwrap();
        bob.insert_app("clock", "Clock", "<p>clock</p>", "p", "m", "")
            .unwrap();

        // Usage: nothing called yet, so nothing used.
        let usage = bob.account_usage().unwrap().unwrap();
        assert_eq!(usage["calls"], 0);
        assert_eq!(usage["cost"], "$0.00");
        assert_eq!(usage["week"]["calls"], 0);
        assert_eq!(usage["week"]["cost"], "$0.00");

        // The data: the account and its session, without the secrets.
        let data = bob.account_data().unwrap();
        let text = data.to_string();
        assert!(data["tables"]["users"].is_array(), "{text}");
        assert!(data["tables"]["sessions"].is_array(), "{text}");
        assert!(!text.contains("token_hash") && !text.contains("password_hash"), "{text}");
        assert!(!text.contains("ann@x.com"), "only bob's: {text}");

        // The library, whatever the role.
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("bob.sqlite");
        bob.account_library_to(&out).unwrap();
        assert_eq!(SqliteStore::open(out).unwrap().count_apps().unwrap(), 1);

        // Deleting asks for the address again.
        let wrong = bob.delete_account("ann@x.com").unwrap_err().to_string();
        assert!(wrong.contains("email"), "{wrong}");
        assert!(bob.is_signed_in());
        bob.delete_account(&bob.me().unwrap().unwrap().email).unwrap();
        assert!(!bob.is_signed_in());
        assert!(!s.auth.users().iter().any(|u| u.0 == "bob@x.com"));

        // Ann, the first account, is the only administrator: she may not leave the server with none.
        let only = ann.delete_account("ann@x.com").unwrap_err().to_string();
        assert!(only.contains("administrator"), "{only}");
        // Ann is untouched, and signing in again as bob starts from nothing.
        assert!(ann.me().unwrap().is_some());
        let again = ApiStore::connect(&s.url, &sign_in(&s.url, "bob").unwrap()).unwrap();
        assert_eq!(again.count_apps().unwrap(), 0);
    })
    .await;
}

const PASSWORD: &str = "correct horse battery";

#[tokio::test(flavor = "multi_thread")]
async fn a_library_takes_no_more_than_the_server_lets_one_account_hold() {
    // 40 KB an account.
    let s = server_set_up("*", |auth| auth.with_max_library(40_000)).await;
    blocking(move || {
        let client = ApiStore::connect(&s.url, &sign_in(&s.url, "ann").unwrap()).unwrap();
        let page = |bytes: usize| format!("<p>{}</p>", "x".repeat(bytes));
        let first = client
            .insert_app("one", "One", &page(15_000), "p", "m", "")
            .unwrap();
        client
            .insert_app("two", "Two", &page(15_000), "p", "m", "")
            .unwrap();
        // No room for a third, nor for another version of the first.
        let full = client
            .insert_app("three", "Three", &page(15_000), "p", "m", "")
            .unwrap_err()
            .to_string();
        assert!(full.contains("Your library is full"), "{full}");
        assert_eq!(client.count_apps().unwrap(), 2);
        // Nor for a whole library sent to be merged.
        let dir = tempfile::tempdir().unwrap();
        let big = dir.path().join("big.sqlite");
        std::fs::write(&big, vec![0u8; 50_000]).unwrap();
        let full = client.merge_from_file(&big).unwrap_err().to_string();
        assert!(full.contains("Your library is full"), "{full}");
        // Someone else's library is their own.
        let bob = ApiStore::connect(&s.url, &sign_in(&s.url, "bob").unwrap()).unwrap();
        bob.insert_app("one", "One", &page(15_000), "p", "m", "")
            .unwrap();
        // Room comes back with what is deleted for good.
        client.delete_app(first).unwrap();
        client.purge_all().unwrap();
        client
            .insert_app("three", "Three", &page(15_000), "p", "m", "")
            .unwrap();
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn registering_with_a_password_gives_a_library_of_your_own() {
    let s = server_allowing("*").await;
    blocking(move || {
        let app = ApiStore::open(&s.url, None).unwrap();
        let user = app.register("Cy@X.com ", PASSWORD, "Cy").unwrap();
        assert_eq!(user.email, "cy@x.com");
        assert!(app.is_signed_in());
        app.insert_app("clock", "Clock", "<p>clock</p>", "p", "m", "")
            .unwrap();
        assert_eq!(app.me().unwrap().unwrap().name, "Cy");

        // Signing in again (case does not matter in the address) finds the same library.
        let again = ApiStore::open(&s.url, None).unwrap();
        assert!(!again.is_signed_in());
        again.sign_in_with_password("CY@x.com", PASSWORD).unwrap();
        assert_eq!(again.count_apps().unwrap(), 1);

        // Somebody else starts empty.
        let other = ApiStore::open(&s.url, None).unwrap();
        other.register("di@x.com", PASSWORD, " Di ").unwrap();
        assert_eq!(other.count_apps().unwrap(), 0);
        assert_eq!(other.me().unwrap().unwrap().name, "Di");
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_invite_code_makes_a_power_user_with_credit_whoever_the_allow_list_names() {
    let s = server_allowing("boss@x.com").await;
    blocking(move || {
        // The first account administers; invited ones come after it.
        s.auth.register("boss@x.com", PASSWORD, "Boss").unwrap();
        let (_, codes) = s
            .auth
            .create_invites("Beta", 3, 30, 100_000_000, "test")
            .unwrap();

        // By password: not on the list, but the code lets them in.
        let app = ApiStore::open(&s.url, None).unwrap();
        let refused = app
            .register("cy@y.com", PASSWORD, "Cy")
            .unwrap_err()
            .to_string();
        assert!(refused.contains("may not register"), "{refused}");
        let user = app
            .register_with_invite("cy@y.com", PASSWORD, "Cy", &codes[0].to_lowercase())
            .unwrap();
        assert_eq!(user.role, tenkts_store::api::Role::PowerUser);
        // A code works once, and a wrong one says so.
        let other = ApiStore::open(&s.url, None).unwrap();
        let used = other
            .register_with_invite("di@y.com", PASSWORD, "Di", &codes[0])
            .unwrap_err()
            .to_string();
        assert!(used.contains("already been used"), "{used}");
        let wrong = other
            .register_with_invite("di@y.com", PASSWORD, "Di", "AAAA-BBBB-CCCC")
            .unwrap_err()
            .to_string();
        assert!(wrong.contains("does not exist"), "{wrong}");
        // Signing in again later needs no code.
        let again = ApiStore::open(&s.url, None).unwrap();
        again.sign_in_with_password("cy@y.com", PASSWORD).unwrap();

        // With Google (the fake one calls them ann@x.com, not on the list).
        assert!(sign_in(&s.url, "ann").is_err());
        let bad = sign_in_invited(&s.url, "ann", "AAAA-BBBB-CCCC").unwrap_err();
        assert!(bad.contains("does not exist"), "{bad}");
        sign_in_invited(&s.url, "ann", &codes[1]).unwrap();
        sign_in(&s.url, "ann").unwrap();
        assert_eq!(
            s.auth.model_balances(Some("ann@x.com")).unwrap()[0].1,
            100_000_000
        );
        assert_eq!(
            s.auth.model_balances(Some("cy@y.com")).unwrap()[0].1,
            100_000_000
        );
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_forgotten_password_is_reset_through_the_mailed_link() {
    let s = server_allowing("*").await;
    blocking(move || {
        let app = ApiStore::open(&s.url, None).unwrap();
        app.register("ed@x.com", PASSWORD, "Ed").unwrap();
        // This server sends no email: the app is told so, for an address with an account or not.
        let refused = app.forgot_password("ed@x.com").unwrap_err().to_string();
        assert!(refused.contains("does not send email"), "{refused}");
        assert_eq!(
            app.forgot_password("nobody@x.com").unwrap_err().to_string(),
            refused
        );

        // The link the mail would carry.
        let (_, link) = s.auth.reset_link("ed@x.com").unwrap().unwrap();
        let token = link.split("token=").nth(1).unwrap().to_string();
        let local = link.replace("https://tenkts.test", &s.url);
        let page = http().get(&local).call().unwrap().into_string().unwrap();
        assert!(
            page.contains("Set a new password") && page.contains(&token),
            "{page}"
        );
        // In the language the link carries, else the browser's.
        let read = |url: String, accept: &str| {
            http()
                .get(&url)
                .set("Accept-Language", accept)
                .call()
                .unwrap()
                .into_string()
                .unwrap()
        };
        let german = read(local.clone(), "de-DE,en;q=0.5");
        assert!(
            german.contains("Neues Passwort festlegen") && german.contains("lang=\"de\""),
            "{german}"
        );
        let formal = read(local.replacen("?token=", "?lang=de-formal&token=", 1), "fr");
        assert!(formal.contains("value=\"de-formal\""), "{formal}");
        let form = |password: &str, again: &str| match http()
            .post(&format!("{}/v1/auth/reset-password", s.url))
            .send_form(&[("token", &token), ("password", password), ("again", again)])
        {
            Ok(r) => (r.status(), r.into_string().unwrap()),
            Err(ureq::Error::Status(code, r)) => (code, r.into_string().unwrap()),
            Err(e) => panic!("{e}"),
        };
        let (code, body) = form("new-password-1", "new-password-2");
        assert_eq!(code, 400);
        assert!(body.contains("different"), "{body}");
        let (code, _) = form("new-password-1", "new-password-1");
        assert_eq!(code, 200);
        assert!(
            !app.is_signed_in() || app.me().unwrap().is_none(),
            "the old session ended"
        );
        let (code, body) = form("new-password-3", "new-password-3");
        assert_eq!(code, 400);
        assert!(body.contains("does not work"), "a link works once: {body}");

        let again = ApiStore::open(&s.url, None).unwrap();
        assert!(again.sign_in_with_password("ed@x.com", PASSWORD).is_err());
        again
            .sign_in_with_password("ed@x.com", "new-password-1")
            .unwrap();
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn registration_refuses_bad_input_and_duplicates() {
    let s = server_allowing("*").await;
    blocking(move || {
        let app = ApiStore::open(&s.url, None).unwrap();
        let refused = |r: anyhow::Result<_>| r.expect_err("must be refused").to_string();
        assert!(refused(app.register("not-an-email", PASSWORD, "A")).contains("not an email"));
        assert!(refused(app.register("a b@x.com", PASSWORD, "A")).contains("not an email"));
        assert!(refused(app.register("a@x.com", "short", "A")).contains("at least 10"));
        // A name is part of the account: the address does not stand in for it.
        assert!(refused(app.register("a@x.com", PASSWORD, "")).contains("your name"));
        assert!(refused(app.register("a@x.com", PASSWORD, "  ")).contains("your name"));
        app.register("a@x.com", PASSWORD, "A").unwrap();
        assert!(refused(
            ApiStore::open(&s.url, None)
                .unwrap()
                .register("A@x.com", PASSWORD, "A")
        )
        .contains("already has an account"));
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_passwords_are_refused_and_then_throttled() {
    let s = server_allowing("*").await;
    blocking(move || {
        ApiStore::open(&s.url, None)
            .unwrap()
            .register("ed@x.com", PASSWORD, "Ed")
            .unwrap();
        let app = ApiStore::open(&s.url, None).unwrap();
        for _ in 0..5 {
            let e = app
                .sign_in_with_password("ed@x.com", "wrong password!!")
                .err()
                .unwrap()
                .to_string();
            assert_eq!(e, "wrong email or password");
        }
        // Unknown accounts look the same as wrong passwords.
        let e = app
            .sign_in_with_password("nobody@x.com", PASSWORD)
            .err()
            .unwrap()
            .to_string();
        assert_eq!(e, "wrong email or password");
        // Locked out, even with the right password.
        let e = app
            .sign_in_with_password("ed@x.com", PASSWORD)
            .err()
            .unwrap()
            .to_string();
        assert!(e.contains("too many"), "{e}");
        assert!(!app.is_signed_in());
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn passwords_are_only_for_addresses_that_are_listed_exactly() {
    // An unverified address proves nothing, so `@x.com` does not admit it.
    let s = server_allowing("ann@x.com,@x.com").await;
    blocking(move || {
        let app = ApiStore::open(&s.url, None).unwrap();
        app.register("ann@x.com", PASSWORD, "Ann").unwrap();
        let e = ApiStore::open(&s.url, None)
            .unwrap()
            .register("bob@x.com", PASSWORD, "Bob")
            .err()
            .unwrap()
            .to_string();
        assert!(e.contains("exact address"), "{e}");
        // The same domain is fine through Google, which does verify.
        sign_in(&s.url, "bob").unwrap();
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_password_account_moves_to_google_and_loses_its_password() {
    let s = server_allowing("*").await;
    blocking(move || {
        // Registered with a password first: Google (same address, verified) takes the
        // account over. Whoever set the password is out: it goes, and so do the sessions.
        let first = ApiStore::open(&s.url, None).unwrap();
        let registered = first.register("ann@x.com", PASSWORD, "Ann").unwrap();
        assert!(first.me().unwrap().is_some());
        s.auth.set_email_verified("ann@x.com").unwrap();

        let token = sign_in(&s.url, "ann").unwrap();
        let google = ApiStore::open(&s.url, Some(&token)).unwrap();
        let me = google.me().unwrap().expect("signed in with Google");
        assert_eq!(me.id, registered.id, "the same account, library and all");
        assert!(first.me().unwrap().is_none(), "the password session ended");
        let e = ApiStore::open(&s.url, None)
            .unwrap()
            .sign_in_with_password("ann@x.com", PASSWORD)
            .err()
            .unwrap()
            .to_string();
        assert!(!e.is_empty(), "the password no longer signs in");
        // And Google again lands in it, as before.
        let again = sign_in(&s.url, "ann").unwrap();
        let me = ApiStore::open(&s.url, Some(&again))
            .unwrap()
            .me()
            .unwrap()
            .unwrap();
        assert_eq!(me.id, registered.id);

        // An account that never confirmed the address may be anyone's: its owner, coming
        // in with Google, gets an account of their own, with nothing of the other in it.
        let squatter = ApiStore::open(&s.url, None).unwrap();
        let squatted = squatter.register("cat@x.com", PASSWORD, "Not Cat").unwrap();
        squatter
            .insert_app("trap", "Trap", "<p>trap</p>", "p", "m", "")
            .unwrap();
        let cat = ApiStore::open(&s.url, Some(&sign_in(&s.url, "cat").unwrap())).unwrap();
        assert_ne!(cat.me().unwrap().unwrap().id, squatted.id);
        assert_eq!(cat.count_apps().unwrap(), 0);
        assert!(squatter.me().unwrap().is_none(), "the squatter is out");

        // Google first: the address cannot be registered with a password.
        sign_in(&s.url, "bob").unwrap();
        let e = ApiStore::open(&s.url, None)
            .unwrap()
            .register("bob@x.com", PASSWORD, "Bob")
            .err()
            .unwrap()
            .to_string();
        assert!(e.contains("already has an account"), "{e}");
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn error_reports_are_accepted_signed_in_or_not() {
    let s = server_allowing("*").await;
    let url = s.url.clone();
    blocking(move || {
        // ureq's error is large, but this is a test helper.
        #[allow(clippy::result_large_err)]
        let post = |token: &str, body: Value| {
            let mut req = http().post(&format!("{url}/v1/errors"));
            if !token.is_empty() {
                req = req.set("Authorization", &format!("Bearer {token}"));
            }
            req.send_json(body)
        };
        let report =
            json!({ "kind": "ui", "message": "boom", "stack": "at x", "app_version": "0.2.0" });
        assert_eq!(post("", report.clone()).unwrap().status(), 204);
        let token = sign_in(&url, "ann").unwrap();
        assert_eq!(post(&token, report).unwrap().status(), 204);
        // A bad token is refused, not recorded anonymously.
        assert!(matches!(
            post("tk_bad", json!({ "kind": "ui", "message": "x" })),
            Err(ureq::Error::Status(401, _))
        ));
        // Malformed and oversized bodies are refused.
        assert!(post("", json!({ "nope": 1 })).is_err());
        assert!(post("", json!({ "kind": "ui", "message": "x".repeat(100_000) })).is_err());
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_error_log_needs_the_errors_key() {
    const KEY: &str = "k3y-k3y-k3y-k3y-k3y-k3y-k3y-k3y-k3y";
    // Without a key the endpoint is not there at all.
    let off = server_allowing("*").await;
    let off_url = off.url.clone();
    let on = server_set_up("*", |a| a.with_errors_key(Some(KEY.into()))).await;
    let url = on.url.clone();
    blocking(move || {
        #[allow(clippy::result_large_err)]
        let get = |base: &str, query: &str, key: &str| {
            let mut req = http().get(&format!("{base}/v1/admin/errors{query}"));
            if !key.is_empty() {
                req = req.set("Authorization", &format!("Bearer {key}"));
            }
            req.call()
        };
        assert!(matches!(
            get(&off_url, "", KEY),
            Err(ureq::Error::Status(404, _))
        ));
        for kind in ["ui", "panic", "ui"] {
            http()
                .post(&format!("{url}/v1/errors"))
                .send_json(
                    json!({ "kind": kind, "message": format!("{kind} boom"), "stack": "at x" }),
                )
                .unwrap();
        }
        assert!(matches!(
            get(&url, "", ""),
            Err(ureq::Error::Status(401, _))
        ));
        assert!(matches!(
            get(&url, "", "wrong"),
            Err(ureq::Error::Status(401, _))
        ));
        // A session token is not the key, even an administrator's.
        let token = sign_in(&url, "ann").unwrap();
        assert!(matches!(
            get(&url, "", &token),
            Err(ureq::Error::Status(401, _))
        ));

        let all: Value = get(&url, "", KEY).unwrap().into_json().unwrap();
        assert_eq!(all["total"], 3);
        assert_eq!(all["errors"][0]["kind"], "ui", "newest first");
        assert_eq!(all["errors"][0]["stack"], "at x");
        let first = all["errors"][2]["id"].as_i64().unwrap();
        let panics: Value = get(&url, "?kind=panic", KEY).unwrap().into_json().unwrap();
        assert_eq!(panics["total"], 1);
        assert_eq!(panics["errors"][0]["message"], "panic boom");
        let later: Value = get(&url, &format!("?after_id={first}&limit=1&oldest=true"), KEY)
            .unwrap()
            .into_json()
            .unwrap();
        assert_eq!(
            (later["total"].as_i64(), later["count"].as_i64()),
            (Some(2), Some(1))
        );
        assert_eq!(later["errors"][0]["kind"], "panic");
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn feedback_is_accepted_signed_in_or_not() {
    let s = server_allowing("*").await;
    let url = s.url.clone();
    blocking(move || {
        #[allow(clippy::result_large_err)]
        let post = |token: &str, body: Value| {
            let mut req = http().post(&format!("{url}/v1/feedback"));
            if !token.is_empty() {
                req = req.set("Authorization", &format!("Bearer {token}"));
            }
            req.send_json(body)
        };
        let feedback = json!({ "stars": 4, "message": "Good, but slow.", "app_version": "0.2.0" });
        assert_eq!(post("", feedback.clone()).unwrap().status(), 204);
        let token = sign_in(&url, "ann").unwrap();
        assert_eq!(post(&token, feedback).unwrap().status(), 204);
        // Stars alone, or words alone, are enough.
        assert_eq!(post("", json!({ "stars": 2 })).unwrap().status(), 204);
        assert_eq!(post("", json!({ "message": "hi" })).unwrap().status(), 204);
        // Nothing at all, or stars out of range, are refused.
        assert!(matches!(
            post("", json!({ "message": "  " })),
            Err(ureq::Error::Status(422, _))
        ));
        assert!(matches!(
            post("", json!({ "stars": 6 })),
            Err(ureq::Error::Status(422, _))
        ));
        assert!(matches!(
            post("tk_bad", json!({ "stars": 3 })),
            Err(ureq::Error::Status(401, _))
        ));
        assert!(post("", json!({ "stars": 3, "message": "x".repeat(100_000) })).is_err());
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn ratings_can_be_turned_off_for_the_whole_server() {
    for (on, label) in [(true, "on"), (false, "off")] {
        let s = server_with("*", on).await;
        blocking(move || {
            let (ann_token, bob_token) = (
                sign_in(&s.url, "ann").unwrap(),
                sign_in(&s.url, "bob").unwrap(),
            );
            let ann = ApiStore::connect(&s.url, &ann_token).unwrap();
            let bob = ApiStore::connect(&s.url, &bob_token).unwrap();
            assert_eq!(bob.ratings_enabled(), on, "health says ratings {label}");
            let id = ann
                .insert_app("clock", "Clock", "<p>clock</p>", "p", "m", "")
                .unwrap();
            let owner = ann.me().unwrap().unwrap().id;
            ann.set_app_public(id, true).unwrap();
            if on {
                bob.rate_app(&owner, id, 4, "ok").unwrap();
                assert_eq!(bob.app_ratings(&owner, id).unwrap().len(), 1);
                assert_eq!(bob.public_apps().unwrap()[0].ratings, 1);
            } else {
                assert!(bob.rate_app(&owner, id, 4, "ok").is_err());
                assert!(bob.app_ratings(&owner, id).is_err());
                // The app itself is still listed, just without stars.
                let listed = bob.public_apps().unwrap();
                assert_eq!(
                    (listed.len(), listed[0].rating, listed[0].ratings),
                    (1, 0.0, 0)
                );
            }
        })
        .await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn capabilities_change_while_the_server_runs_and_the_app_follows_when_it_starts() {
    let s = server_allowing("*").await;
    blocking(move || {
        let ann = ApiStore::connect(&s.url, &sign_in(&s.url, "ann").unwrap()).unwrap();
        let bob_token = sign_in(&s.url, "bob").unwrap();
        let bob = ApiStore::connect(&s.url, &bob_token).unwrap();
        let id = ann
            .insert_app("clock", "Clock", "<p>clock</p>", "p", "m", "")
            .unwrap();
        let owner = ann.me().unwrap().unwrap().id;
        ann.set_app_public(id, true).unwrap();
        bob.rate_app(&owner, id, 4, "ok").unwrap();
        assert!(bob.ratings_enabled() && bob.chat_enabled());

        s.auth.set_capability("ratings", false).unwrap();
        s.auth.set_capability("chat", false).unwrap();
        assert!(
            bob.ratings_enabled(),
            "not asked again until the app starts"
        );
        assert!(
            bob.app_ratings(&owner, id).is_err(),
            "the server refuses at once"
        );
        assert_eq!(bob.public_apps().unwrap()[0].ratings, 0);
        let bob = ApiStore::connect(&s.url, &bob_token).unwrap();
        assert!(!bob.ratings_enabled() && !bob.chat_enabled());

        s.auth.set_capability("ratings", true).unwrap();
        s.auth.set_capability("chat", true).unwrap();
        let bob = ApiStore::connect(&s.url, &bob_token).unwrap();
        assert!(bob.ratings_enabled() && bob.chat_enabled());
        assert_eq!(bob.app_ratings(&owner, id).unwrap().len(), 1, "it was kept");
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn files_people_add_are_limited_in_size_and_type() {
    use tenkts_store::files::{NewVFile, ADDED_BY_USER};
    let s = server_set_up("*", |auth| auth.with_max_upload(1024)).await;
    blocking(move || {
        let ann = ApiStore::connect(&s.url, &sign_in(&s.url, "ann").unwrap()).unwrap();
        assert_eq!(ann.max_upload(), 1024, "health says the limit");
        let file = |name: &str, source: &str| NewVFile {
            name: name.into(),
            folder_id: None,
            mime: "text/plain".into(),
            description: String::new(),
            tags: vec![],
            source: source.into(),
            source_path: None,
            original_modified_at: None,
        };
        assert!(
            ann.vfile_insert(&file("small.txt", ADDED_BY_USER), &[b'a'; 1024])
                .unwrap()
                .1
        );
        let err = ann
            .vfile_insert(&file("big.txt", ADDED_BY_USER), &[b'a'; 1025])
            .unwrap_err()
            .to_string();
        assert!(err.contains("too large"), "{err}");
        let err = ann
            .vfile_insert(&file("report.pdf", ADDED_BY_USER), b"%PDF-1")
            .unwrap_err()
            .to_string();
        assert!(err.contains("Only images, text"), "{err}");
        // What the model or an app makes is not the person's upload.
        assert!(
            ann.vfile_insert(&file("made.pdf", "generated"), &[b'a'; 4096])
                .unwrap()
                .1
        );
        // A guest has no model and no apps of their own, whatever the file claims to be.
        let g = ApiStore::connect(&s.url, &sign_in(&s.url, "guest").unwrap()).unwrap();
        s.auth
            .set_role("guest@x.com", tenkts_store::api::Role::Guest)
            .unwrap();
        let err = g
            .vfile_insert(&file("tool.exe", "generated"), b"MZ")
            .unwrap_err()
            .to_string();
        assert!(err.contains("Only images, text"), "{err}");
        let err = g
            .vfile_insert(&file("big.txt", "generated"), &[b'a'; 1025])
            .unwrap_err()
            .to_string();
        assert!(err.contains("too large"), "{err}");
        assert!(
            g.vfile_insert(&file("note.txt", "generated"), b"hi")
                .unwrap()
                .1
        );
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn health_announces_the_newest_release_when_one_is_set() {
    let release = tenkts_store::api::Release {
        latest: "9.0.0".into(),
        minimum: "1.0".into(),
        url: "https://example.com/get".into(),
        notes: "New look".into(),
    };
    let plain = server_allowing("*").await;
    let announced = server_set_up("*", {
        let release = release.clone();
        move |auth| auth.with_release(Some(release))
    })
    .await;
    blocking(move || {
        let health = |url: &str| -> tenkts_store::api::Health {
            http()
                .get(&format!("{url}/v1/health"))
                .call()
                .unwrap()
                .into_json()
                .unwrap()
        };
        assert_eq!(
            health(&plain.url).release,
            None,
            "nothing set, nothing said"
        );
        assert_eq!(health(&announced.url).release, Some(release));
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_release_announced_while_running_shows_at_once() {
    let auth = Arc::new(Auth::in_memory(
        vec![],
        "https://tenkts.test",
        Allow::parse("*"),
    ));
    let url = spawn(tenkts_server::router(
        auth.clone(),
        Arc::new(Libraries::in_memory()),
    ))
    .await;
    blocking(move || {
        let health = || -> tenkts_store::api::Health {
            http()
                .get(&format!("{url}/v1/health"))
                .call()
                .unwrap()
                .into_json()
                .unwrap()
        };
        use tenkts_store::api::Platform;
        assert_eq!(health().release, None);
        assert!(health().releases.is_empty());
        // What `tinker-cli release set` does, beside the running server.
        auth.announce_release(
            Platform::Desktop,
            &tenkts_store::api::Release {
                latest: "0.9.0".into(),
                url: "https://example.com/get".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let r = health().release.expect("announced without a restart");
        assert_eq!(r.latest, "0.9.0");
        assert!(r.nudge("0.4.0").is_some());
        assert_eq!(
            health().releases.desktop,
            Some(r),
            "the same, for newer apps"
        );
        // Each phone app has its own version and page; older desktop apps never see them.
        auth.announce_release(
            Platform::Android,
            &tenkts_store::api::Release {
                latest: "3.0.0".into(),
                url: "https://play.google.com/store/apps/details?id=x".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let h = health();
        assert_eq!(h.release.unwrap().latest, "0.9.0");
        assert_eq!(h.releases.android.unwrap().latest, "3.0.0");
        assert_eq!(h.releases.ios, None);
        auth.withdraw_release(Platform::Desktop).unwrap();
        auth.withdraw_release(Platform::Android).unwrap();
        assert_eq!(health().release, None);
        assert!(health().releases.is_empty());
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn published_apps_are_served_to_anyone_and_only_changed_by_their_owner() {
    let s = server_set_up("*", |a| a.with_site_url("https://site.test/")).await;
    blocking(move || {
        let (ann, bob) = (
            sign_in(&s.url, "ann").unwrap(),
            sign_in(&s.url, "bob").unwrap(),
        );
        let call = |method: &str, token: &str, path: &str, body: Option<Value>| {
            let r = http()
                .request(method, &format!("{}{path}", s.url))
                .set("Authorization", &format!("Bearer {token}"));
            match body {
                Some(b) => r.send_json(b),
                None => r.call(),
            }
        };
        let json = |r: ureq::Response| -> Value { r.into_json().unwrap() };

        // Apps older than shared data on GUN, asking the old engine: told to update (a refusal
        // they show), not a 404 that would show an empty draft.
        for (token, path) in [
            (ann.as_str(), "/v1/site/apps/Pong/shared"),
            ("", "/v1/site/ann/Pong/shared"),
        ] {
            match call("GET", token, path, None) {
                Err(ureq::Error::Status(422, r)) => {
                    let v: Value = r.into_json().unwrap();
                    assert!(v["message"]
                        .as_str()
                        .unwrap()
                        .contains(if token.is_empty() {
                            "reload"
                        } else {
                            "Update Tinker"
                        }));
                }
                other => panic!("{path}: {other:?}"),
            }
        }

        // A handle comes first, and it is unique.
        let page = json!({ "title": "Pong", "html": "<p>pong</p>" });
        assert!(matches!(
            call("PUT", &ann, "/v1/site/apps/Pong", Some(page.clone())),
            Err(ureq::Error::Status(422, _))
        ));
        let me = json(call("GET", &ann, "/v1/site/me", None).unwrap());
        assert_eq!(
            (me["handle"].clone(), me["site"].clone()),
            (Value::Null, json!("https://site.test"))
        );
        // Offered a handle made from their name (here the sign-in gives "ann"), until they have one.
        assert_eq!(me["handle_suggestion"], "ann");
        call(
            "PUT",
            &ann,
            "/v1/site/handle",
            Some(json!({ "handle": "Ann" })),
        )
        .unwrap();
        let after = json(call("GET", &ann, "/v1/site/me", None).unwrap());
        assert_eq!(
            (
                after["handle"].as_str(),
                after["handle_suggestion"].is_null()
            ),
            (Some("ann"), true)
        );
        // Bob's own name is free, so he is offered it; Ann's taken name would get a number.
        let bob_me = json(call("GET", &bob, "/v1/site/me", None).unwrap());
        assert_eq!(bob_me["handle_suggestion"], "bob");
        assert!(matches!(
            call(
                "PUT",
                &bob,
                "/v1/site/handle",
                Some(json!({ "handle": "ann" }))
            ),
            Err(ureq::Error::Status(422, _))
        ));

        let done = json(call("PUT", &ann, "/v1/site/apps/Pong", Some(page)).unwrap());
        assert_eq!(done["url"], "https://site.test/ann/Pong");

        // Anyone, with no token at all, can read it; case does not matter.
        let open = |path: &str| http().get(&format!("{}{path}", s.url)).call();
        let got = json(open("/v1/site/ann/pong").unwrap());
        assert_eq!(
            (got["html"].as_str(), got["title"].as_str()),
            (Some("<p>pong</p>"), Some("Pong"))
        );
        assert!(matches!(
            open("/v1/site/ann/nope"),
            Err(ureq::Error::Status(404, _))
        ));
        assert!(matches!(
            open("/v1/site/bob/Pong"),
            Err(ureq::Error::Status(404, _))
        ));

        // Pictures go up apart from the page, named by their hash, then the page lists them.
        let picture = {
            let chunk = |kind: &[u8], data: &[u8]| {
                let mut c = (data.len() as u32).to_be_bytes().to_vec();
                c.extend_from_slice(kind);
                c.extend_from_slice(data);
                c.extend_from_slice(&[0, 0, 0, 0]);
                c
            };
            let mut p = b"\x89PNG\r\n\x1a\n".to_vec();
            p.extend(chunk(b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0]));
            p.extend(chunk(b"IEND", &[]));
            p
        };
        let sha: String = {
            use sha2::Digest;
            sha2::Sha256::digest(&picture)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect()
        };
        let missing = json(
            call(
                "POST",
                &ann,
                "/v1/site/files/missing",
                Some(json!({ "files": [sha] })),
            )
            .unwrap(),
        );
        assert_eq!(missing["missing"], json!([sha]));
        let with_files = json!({ "title": "Pong", "html": "<p>pong</p>", "files": [sha] });
        assert!(
            matches!(
                call("PUT", &ann, "/v1/site/apps/Pong", Some(with_files.clone())),
                Err(ureq::Error::Status(422, _))
            ),
            "not uploaded yet"
        );
        let put_file = |token: &str, name: &str, bytes: &[u8]| {
            http()
                .put(&format!("{}/v1/site/files/{name}", s.url))
                .set("Authorization", &format!("Bearer {token}"))
                .send_bytes(bytes)
        };
        assert!(matches!(
            put_file(&ann, &"0".repeat(64), &picture),
            Err(ureq::Error::Status(422, _))
        ));
        assert_eq!(put_file(&ann, &sha, &picture).unwrap().status(), 204);
        let missing = json(
            call(
                "POST",
                &ann,
                "/v1/site/files/missing",
                Some(json!({ "files": [sha] })),
            )
            .unwrap(),
        );
        assert_eq!(missing["missing"], json!([]));
        call("PUT", &ann, "/v1/site/apps/Pong", Some(with_files)).unwrap();
        let got = open(&format!("/v1/site/ann/pong/files/{sha}")).unwrap();
        assert_eq!(got.content_type(), "image/png");
        assert!(got.header("cache-control").unwrap().contains("immutable"));
        assert_eq!(got.header("x-content-type-options"), Some("nosniff"));
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut got.into_reader(), &mut bytes).unwrap();
        assert_eq!(bytes, picture);
        assert!(matches!(
            open(&format!("/v1/site/bob/Pong/files/{sha}")),
            Err(ureq::Error::Status(404, _))
        ));

        // Bob cannot take it down; Ann can, and then it is gone.
        assert!(matches!(
            call("DELETE", &bob, "/v1/site/apps/Pong", None),
            Err(ureq::Error::Status(404, _))
        ));
        assert!(open("/v1/site/ann/Pong").is_ok());
        let listed = json(call("GET", &ann, "/v1/site/me", None).unwrap());
        assert_eq!(listed["pages"][0]["url"], "https://site.test/ann/Pong");
        call("DELETE", &ann, "/v1/site/apps/Pong", None).unwrap();
        assert!(matches!(
            open("/v1/site/ann/Pong"),
            Err(ureq::Error::Status(404, _))
        ));

        // Publishing and changing a handle need a session.
        assert!(matches!(
            call("PUT", "", "/v1/site/apps/x", Some(json!({"html": "x"}))),
            Err(ureq::Error::Status(401, _))
        ));
    })
    .await;
}

/// A pretend SMTP server on this machine that takes every message and keeps what it was sent.
async fn fake_smtp() -> (u16, Arc<std::sync::Mutex<Vec<String>>>) {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let got = Arc::new(std::sync::Mutex::new(Vec::new()));
    let kept = got.clone();
    tokio::spawn(async move {
        loop {
            let (socket, _) = listener.accept().await.unwrap();
            let kept = kept.clone();
            tokio::spawn(async move {
                let (read, mut write) = socket.into_split();
                let mut lines = BufReader::new(read).lines();
                write.write_all(b"220 fake ESMTP\r\n").await.unwrap();
                let mut data: Option<String> = None;
                while let Ok(Some(line)) = lines.next_line().await {
                    if let Some(d) = data.as_mut() {
                        if line == "." {
                            kept.lock().unwrap().push(data.take().unwrap());
                            write.write_all(b"250 queued\r\n").await.unwrap();
                        } else {
                            d.push_str(&line);
                            d.push('\n');
                        }
                        continue;
                    }
                    let verb = line.get(..4).unwrap_or("").to_uppercase();
                    let reply: &[u8] = match verb.as_str() {
                        "EHLO" | "HELO" => b"250 fake\r\n",
                        "DATA" => {
                            data = Some(String::new());
                            b"354 go on\r\n"
                        }
                        "QUIT" => {
                            write.write_all(b"221 bye\r\n").await.unwrap();
                            break;
                        }
                        _ => b"250 ok\r\n",
                    };
                    write.write_all(reply).await.unwrap();
                }
            });
        }
    });
    (port, got)
}

#[tokio::test(flavor = "multi_thread")]
async fn email_goes_out_through_the_server_in_the_senders_name() {
    use tenkts_server::mail::{MailSettings, Mailer, Security};
    let (port, got) = fake_smtp().await;
    let mailer = Mailer::new(MailSettings {
        host: "localhost".into(),
        port,
        security: Security::None,
        user: String::new(),
        password: String::new(),
        from: "Tinker <no-reply@tenkts.test>".into(),
        daily_limit: 2,
    })
    .unwrap();
    let s = server_set_up("*", |auth| auth.with_mailer(Some(mailer))).await;
    blocking(move || {
        let ann = ApiStore::connect(&s.url, &sign_in(&s.url, "ann").unwrap()).unwrap();
        assert!(ann.mail_enabled(), "the server says it sends email");
        let to = vec!["bob@example.org".to_string()];
        assert!(
            ann.mail_send(&[], "Hi", "Body").is_err(),
            "nobody to send it to"
        );
        assert!(
            ann.mail_send(&to, "Hi\nBcc: x@y.z", "Body").is_err(),
            "one-line subject"
        );
        ann.mail_send(
            &to,
            "Clock",
            "I made a clock:\n\nhttps://tinker.click/ann/clock",
        )
        .unwrap();
        let sent = got.lock().unwrap().clone();
        assert_eq!(sent.len(), 1);
        let m = &sent[0];
        assert!(
            m.contains("From: \"ann via Tinker\" <no-reply@tenkts.test>"),
            "{m}"
        );
        assert!(m.contains("Reply-To: ann@x.com"), "{m}");
        assert!(m.contains("To: bob@example.org"), "{m}");
        assert!(m.contains("Subject: Clock"), "{m}");
        assert!(m.contains("https://tinker.click/ann/clock"), "{m}");
        // Two a day: the third is refused and does not go out.
        ann.mail_send(&to, "Again", "Body").unwrap();
        let refused = ann.mail_send(&to, "Third", "Body").unwrap_err().to_string();
        assert!(refused.contains("24 hours"), "{refused}");
        assert_eq!(got.lock().unwrap().len(), 2);

        // Anyone can register any address, so none goes out in its name until it is confirmed.
        let boss = ApiStore::open(&s.url, None).unwrap();
        boss.register("boss@x.com", PASSWORD, "The boss").unwrap();
        let refused = boss.mail_send(&to, "Raise", "Body").unwrap_err().to_string();
        assert!(refused.contains("Confirm your email address"), "{refused}");
        s.auth.set_email_verified("boss@x.com").unwrap();
        boss.mail_send(&to, "Raise", "Body").unwrap();
        let raises = |sent: &[String]| sent.iter().filter(|m| m.contains("Subject: Raise")).count();
        assert_eq!(raises(&got.lock().unwrap()), 1);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn without_smtp_the_server_sends_no_email() {
    let s = server_allowing("*").await;
    blocking(move || {
        let ann = ApiStore::connect(&s.url, &sign_in(&s.url, "ann").unwrap()).unwrap();
        assert!(!ann.mail_enabled());
        assert!(ann
            .mail_send(&["bob@example.org".to_string()], "Hi", "Body")
            .is_err());
    })
    .await;
}

// ------------------------------------------------------------ charged model calls

type Seen = Arc<std::sync::Mutex<Vec<(String, Value)>>>;

/// A pretend model provider: answers with a stream of what `events` holds, and
/// notes the key it was called with and the body it got.
async fn fake_provider(events: Vec<Value>) -> (String, Seen) {
    let seen: Seen = Default::default();
    let noted = seen.clone();
    let answer = move |headers: HeaderMap, body: String| {
        let (noted, events) = (noted.clone(), events.clone());
        async move {
            let key = ["x-api-key", "authorization"]
                .iter()
                .find_map(|h| headers.get(*h)?.to_str().ok())
                .unwrap_or("")
                .to_string();
            noted
                .lock()
                .unwrap()
                .push((key, serde_json::from_str(&body).unwrap()));
            let text: String = events.iter().map(|e| format!("data: {e}\n\n")).collect();
            (
                [
                    ("content-type", "text/event-stream"),
                    ("request-id", "req-9"),
                ],
                text,
            )
        }
    };
    let url = spawn(
        Router::new()
            .route("/v1/messages", post(answer.clone()))
            .route("/chat/completions", post(answer))
            .route(
                "/v1/models",
                get(|| async { Json(json!({ "data": [{ "id": "m" }] })) }),
            ),
    )
    .await;
    (url, seen)
}

fn anthropic_stream() -> Vec<Value> {
    vec![
        json!({"type": "message_start", "message": {"usage": {"input_tokens": 1000, "output_tokens": 1,
            "cache_read_input_tokens": 10000}}}),
        json!({"type": "content_block_delta", "delta": {"text": "hello"}}),
        json!({"type": "message_delta", "usage": {"output_tokens": 100}}),
        json!({"type": "message_stop"}),
    ]
}

/// A server with one model login, and its first account (an administrator) signed in,
/// so the next ones are users. The administrator's session too.
async fn server_with_login(provider: &str, base_url: &str, model: &str) -> (Server, String) {
    let server = server_allowing("*").await;
    server
        .auth
        .save_model_login(&tenkts_server::ModelLogin {
            name: "official".into(),
            provider: provider.into(),
            api_key: "real-provider-key".into(),
            base_url: base_url.into(),
            model: model.into(),
            context_window: 0,
            is_default: false,
        })
        .unwrap();
    let boss = signed_in(&server.url, "boss").await;
    (server, boss)
}

fn set_price(server: &Server) {
    server
        .auth
        .set_model_price(&tenkts_server::auth::metering::Price {
            model: "m".into(),
            input: 1_000_000,
            output: 10_000_000,
            cache_read: 100_000,
            cache_write: 2_000_000,
            ..Default::default()
        })
        .unwrap();
}

async fn signed_in(url: &str, who: &'static str) -> String {
    let url = url.to_string();
    tokio::task::spawn_blocking(move || sign_in(&url, who).unwrap())
        .await
        .unwrap()
}

/// POST as the app's Anthropic client does; the status and the body.
async fn ask_model(base: &str, token: &str, model: &str) -> (u16, String) {
    let (base, token, model) = (base.to_string(), token.to_string(), model.to_string());
    tokio::task::spawn_blocking(move || {
        let sent = http()
            .post(&format!("{base}/v1/messages"))
            .set("x-api-key", &token)
            .set("anthropic-version", "2023-06-01")
            .send_json(
                json!({ "model": model, "max_tokens": 100, "stream": true, "messages": [] }),
            );
        match sent {
            Ok(r) => (r.status(), r.into_string().unwrap()),
            Err(ureq::Error::Status(code, r)) => (code, r.into_string().unwrap()),
            Err(e) => panic!("{e}"),
        }
    })
    .await
    .unwrap()
}

/// The balance once the call's charge, made just after its stream ends, has landed.
async fn balance_settles(server: &Server, email: &str, want: i64) {
    for _ in 0..100 {
        if server.auth.model_balances(Some(email)).unwrap()[0].1 == want {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("{:?}", server.auth.model_balances(Some(email)));
}

async fn model_login(url: &str, token: &str) -> Value {
    let (url, token) = (url.to_string(), token.to_string());
    tokio::task::spawn_blocking(move || {
        http()
            .get(&format!("{url}/v1/model-login"))
            .set("authorization", &format!("Bearer {token}"))
            .call()
            .unwrap()
            .into_json()
            .unwrap()
    })
    .await
    .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_users_calls_go_through_the_server_and_are_charged() {
    let (provider, seen) = fake_provider(anthropic_stream()).await;
    let (server, _) = server_with_login("anthropic", &provider, "m").await;
    set_price(&server);
    let token = signed_in(&server.url, "ann").await;

    // A user's app is sent here, with its own session, and the key stays home.
    let login = model_login(&server.url, &token).await;
    assert_eq!(login["api_key"], json!(token));
    assert_eq!(login["base_url"], json!("https://tenkts.test/v1/llm"));
    assert!(!login.to_string().contains("real-provider-key"));

    let proxy = format!("{}/v1/llm", server.url);
    // Nobody signed in, no credit, another model: all refused before the provider.
    assert_eq!(ask_model(&proxy, "wrong", "m").await.0, 401);
    let (status, refused) = ask_model(&proxy, &token, "m").await;
    assert_eq!(status, 402);
    let refused: Value = serde_json::from_str(&refused).unwrap();
    assert_eq!(refused["error"]["type"], "insufficient_credit");
    assert_eq!(
        refused["error"]["message"],
        tenkts_server::llm_proxy::OUT_OF_CREDIT
    );
    assert_eq!(ask_model(&proxy, &token, "other").await.0, 403);
    assert!(seen.lock().unwrap().is_empty());

    server
        .auth
        .add_model_credit("ann@x.com", 1_000_000, "test")
        .unwrap();
    let (status, body) = ask_model(&proxy, &token, "m").await;
    assert_eq!(status, 200);
    assert!(body.contains("hello"), "{body}");
    assert_eq!(seen.lock().unwrap()[0].0, "real-provider-key");

    // 1000 input + 100 output + 10000 cache read, each at its own price.
    balance_settles(&server, "ann@x.com", 1_000_000 - 3_000).await;
    let usage = server
        .auth
        .model_usage(Some("ann@x.com"), None, None)
        .unwrap();
    assert_eq!((usage[0].calls, usage[0].estimated_calls), (1, 0));
    assert_eq!(
        (usage[0].input, usage[0].output, usage[0].cache_read),
        (1000, 100, 10000)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn everyone_is_charged_whatever_their_role() {
    use tenkts_store::api::Role;
    let (provider, seen) = fake_provider(anthropic_stream()).await;
    let (server, boss) = server_with_login("anthropic", &provider, "m").await;
    set_price(&server);
    let ann = signed_in(&server.url, "ann").await;
    let proxy = format!("{}/v1/llm", server.url);

    // The administrator, and a user whatever role they are given, get the server's
    // address and their own session, never the key.
    for role in [Role::PowerUser, Role::VerifiedUser, Role::User] {
        server.auth.set_role("ann@x.com", role).unwrap();
        for token in [&boss, &ann] {
            let login = model_login(&server.url, token).await;
            assert_eq!(login["api_key"], json!(token), "{role:?}");
            assert_eq!(login["base_url"], json!("https://tenkts.test/v1/llm"));
            assert!(!login.to_string().contains("real-provider-key"));
        }
        // Without credit, a priced model is refused to them all.
        for token in [&boss, &ann] {
            assert_eq!(ask_model(&proxy, token, "m").await.0, 402, "{role:?}");
        }
    }
    assert!(seen.lock().unwrap().is_empty());

    // With credit, the administrator's calls are charged like anyone's.
    let boss_email = server
        .auth
        .model_balances(None)
        .unwrap()
        .into_iter()
        .map(|(email, _)| email)
        .find(|e| e != "ann@x.com")
        .unwrap();
    server
        .auth
        .add_model_credit(&boss_email, 1_000_000, "test")
        .unwrap();
    let (status, body) = ask_model(&proxy, &boss, "m").await;
    assert_eq!(status, 200, "{body}");
    balance_settles(&server, &boss_email, 1_000_000 - 3_000).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_model_without_a_price_is_free() {
    let (provider, seen) = fake_provider(anthropic_stream()).await;
    let (server, _) = server_with_login("anthropic", &provider, "").await;
    let token = signed_in(&server.url, "ann").await;
    let proxy = format!("{}/v1/llm", server.url);
    // No price and no credit: the call goes through, and is counted at $0.
    let (status, body) = ask_model(&proxy, &token, "m").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(seen.lock().unwrap().len(), 1);
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let usage = server.auth.model_usage(None, None, None).unwrap();
    assert_eq!(usage.len(), 1);
    assert_eq!((usage[0].calls, usage[0].cost), (1, 0));
    assert_eq!(
        server.auth.model_balances(Some("ann@x.com")).unwrap()[0].1,
        0
    );
    // And it is among the latest calls, by email, with its model.
    let recent = server.auth.recent_calls().unwrap();
    assert_eq!(recent.len(), 1);
    assert_eq!(
        (recent[0].email.as_str(), recent[0].model.as_str()),
        ("ann@x.com", "m")
    );
    assert!(recent[0].complete && recent[0].charged);

    // Once it has a price, a user without credit hears that.
    set_price(&server);
    let (status, body) = ask_model(&proxy, &token, "m").await;
    assert_eq!(status, 402, "{body}");
    assert!(body.contains("insufficient_credit"), "{body}");
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chat_completions_call_always_asks_for_its_usage() {
    let (provider, seen) = fake_provider(vec![
        json!({"choices": [{"delta": {"content": "hi"}}]}),
        json!({"choices": [], "usage": {"prompt_tokens": 1000, "completion_tokens": 100}}),
    ])
    .await;
    let (server, _) = server_with_login("custom:x", &provider, "").await;
    set_price(&server);
    let token = signed_in(&server.url, "ann").await;
    server
        .auth
        .add_model_credit("ann@x.com", 1_000_000, "")
        .unwrap();

    let url = server.url.clone();
    tokio::task::spawn_blocking(move || {
        http()
            .post(&format!("{url}/v1/llm/chat/completions"))
            .set("authorization", &format!("Bearer {token}"))
            .send_json(json!({ "model": "m", "stream": true, "messages": [] }))
            .unwrap()
            .into_string()
            .unwrap()
    })
    .await
    .unwrap();
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen[0].1["stream_options"]["include_usage"], json!(true));
        assert!(seen[0].0.ends_with("real-provider-key"), "{}", seen[0].0);
    }
    balance_settles(&server, "ann@x.com", 1_000_000 - 2_000).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_user_lists_the_providers_models_free() {
    let (provider, _) = fake_provider(vec![]).await;
    let (server, _) = server_with_login("anthropic", &provider, "").await;
    let token = signed_in(&server.url, "ann").await;
    let url = server.url.clone();
    let models: Value = tokio::task::spawn_blocking(move || {
        http()
            .get(&format!("{url}/v1/llm/v1/models?limit=100"))
            .set("x-api-key", &token)
            .call()
            .unwrap()
            .into_json()
            .unwrap()
    })
    .await
    .unwrap();
    assert_eq!(models["data"][0]["id"], json!("m"));
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_goes_out_in_the_name_of_an_address_that_is_not_confirmed() {
    let s = server_allowing("*").await;
    let (url, auth) = (s.url.clone(), s.auth.clone());
    blocking(move || {
        let ann = sign_in(&url, "ann").unwrap();
        let (st, _) = group_call(&url, &ann, "POST", "/v1/groups", Some(json!({"name": "Chess"})));
        assert_eq!(st, 201);

        // Anyone can register any address: here, the boss's.
        let app = ApiStore::open(&url, None).unwrap();
        let user = app.register("boss@x.com", PASSWORD, "The boss").unwrap();
        let clock = app
            .insert_app("clock", "Clock", "<p>clock</p>", "p", "m", "")
            .unwrap();
        let token = app.token();
        let call = |m: &str, p: &str, b: Value| group_call(&url, &token, m, p, Some(b)).0;
        let send = || call("POST", "/v1/inbox/send", json!({"to": "ann@x.com", "app": clock}));
        let group = || call("POST", "/v1/groups", json!({"name": "Raise", "emails": ["ann@x.com"]}));
        let join = || call("POST", "/v1/groups/join", json!({"name": "Chess", "owner_email": "ann@x.com"}));
        assert_eq!((send(), group(), join()), (422, 422, 422));
        let inbox = |path: &str| group_call(&url, &ann, "GET", path, None).1;
        assert_eq!(inbox("/v1/inbox"), json!([]));
        assert_eq!(inbox("/v1/groups/invitations")["requests"], json!([]));
        // Reading is not refused.
        assert_eq!(group_call(&url, &token, "GET", "/v1/groups", None).0, 200);

        // Once the address is theirs, or the server does not ask, all of it works.
        auth.set_capability("verification", false).unwrap();
        assert_eq!(send(), 204);
        auth.set_capability("verification", true).unwrap();
        assert_eq!(send(), 422);
        auth.set_email_verified(&user.email).unwrap();
        assert_eq!((send(), group(), join()), (204, 201, 204));
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_registered_address_gets_no_keys_until_it_is_confirmed() {
    let s = server_allowing("boss@x.com,google@x.com").await;
    let (url, auth) = (s.url.clone(), s.auth.clone());
    tokio::task::spawn_blocking(move || {
        auth.save_model_login(&tenkts_server::ModelLogin {
            name: "main".into(),
            provider: "anthropic".into(),
            api_key: "sk-server".into(),
            base_url: String::new(),
            model: String::new(),
            context_window: 0,
            is_default: true,
        })
        .unwrap();
        auth.save_clarifier(&tenkts_server::Clarifier {
            name: "jev".into(),
            api_key: "jev-server".into(),
            enabled: true,
            ..Default::default()
        })
        .unwrap();
        // The third is the clarifier's proxy: 403 when refused, 400 for the empty
        // body it is sent once it lets the call through (so nothing reaches TypeSafe).
        let keys = |token: &str| -> (u16, u16, u16) {
            let status = |path: &str| {
                http()
                    .get(&format!("{url}/v1/{path}"))
                    .set("Authorization", &format!("Bearer {token}"))
                    .call()
                    .unwrap()
                    .status()
            };
            let proxy = match http()
                .post(&format!("{url}/v1/clarifier/v1/systemone"))
                .set("Authorization", &format!("Bearer {token}"))
                .send_json(json!({}))
            {
                Ok(r) => r.status(),
                Err(ureq::Error::Status(code, _)) => code,
                Err(e) => panic!("{e}"),
            };
            (status("model-login"), status("clarifier-login"), proxy)
        };

        // Anyone can register an address on the allow list: it proves nothing yet.
        let app = ApiStore::open(&url, None).unwrap();
        let user = app
            .register("boss@x.com", PASSWORD, "Not the boss")
            .unwrap();
        assert_eq!(keys(&app.token()), (204, 204, 403));
        // The app learns why, to say so instead of asking for a model of their own.
        assert!(app.model_login().unwrap().is_none());
        assert!(app.awaits_confirmation());
        // With the check turned off (tinker-tui's Settings), the model comes at once.
        auth.set_capability("verification", false).unwrap();
        assert!(app.model_login().unwrap().is_some());
        assert!(!app.awaits_confirmation());
        auth.set_capability("verification", true).unwrap();
        assert_eq!(keys(&app.token()), (204, 204, 403));

        // Opening the mailed link is not enough; a mail scanner opens it too.
        let link = auth.verify_link(&user.id).unwrap().unwrap();
        let token = link.split("token=").nth(1).unwrap().to_string();
        let local = format!("{url}/v1/auth/verify");
        let page = http()
            .get(&format!("{local}?token={token}"))
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        assert!(page.contains("<form method=\"post\""), "{page}");
        assert_eq!(keys(&app.token()), (204, 204, 403));
        assert_eq!(
            http().get(&local).call().unwrap_err().kind(),
            ureq::ErrorKind::HTTP
        );

        // The button is.
        let confirm = |t: &str| http().post(&local).send_form(&[("token", t)]);
        assert!(confirm("wrong").is_err());
        assert_eq!(confirm(&token).unwrap().status(), 200);
        assert_eq!(keys(&app.token()), (200, 200, 400));
        assert!(confirm(&token).is_err(), "a link works once");

        // Google has checked its address already.
        let token = sign_in(&url, "google").unwrap();
        assert_eq!(keys(&token), (200, 200, 400));
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn one_address_gets_a_limited_number_of_password_attempts() {
    let s = server_allowing("*").await;
    let url = s.url.clone();
    tokio::task::spawn_blocking(move || {
        // Not an email address: refused before any hashing, but it still counts.
        let attempt = |from: &str| {
            let r = http()
                .post(&format!("{url}/v1/auth/register"))
                .set("X-Forwarded-For", from)
                .send_json(json!({ "email": "nope", "password": PASSWORD, "name": "" }));
            match r {
                Err(ureq::Error::Status(code, _)) => code,
                other => panic!("{other:?}"),
            }
        };
        for _ in 0..30 {
            assert_eq!(attempt("203.0.113.1"), 400);
        }
        assert_eq!(attempt("203.0.113.1"), 429);
        // What a client puts in front of the address its proxy saw does not help it.
        assert_eq!(attempt("198.51.100.7, 203.0.113.1"), 429);
        assert_eq!(attempt("203.0.113.2"), 400);
        // The register and sign-in addresses share the limit.
        let r = http()
            .post(&format!("{url}/v1/auth/password"))
            .set("X-Forwarded-For", "203.0.113.1")
            .send_json(json!({ "email": "a@x.com", "password": PASSWORD }));
        assert!(matches!(r, Err(ureq::Error::Status(429, _))));
        // So does starting a sign-in with a provider, which also needs no account.
        let start = |from: &str| {
            http()
                .post(&format!("{url}/v1/auth/start"))
                .set("X-Forwarded-For", from)
                .send_json(json!({ "provider": "google" }))
        };
        assert!(matches!(start("203.0.113.1"), Err(ureq::Error::Status(429, _))));
        assert!(start("203.0.113.3").is_ok());
        // Far more than an email address and a password.
        let r = http()
            .post(&format!("{url}/v1/auth/password"))
            .send_json(json!({ "email": "a".repeat(20_000), "password": PASSWORD }));
        assert!(matches!(r, Err(ureq::Error::Status(413, _))));
    })
    .await
    .unwrap();
}

/// A pretend Apple: it checks that the client secret is a JWT signed with the
/// server's key, and answers with an ID token for `<code>@x.com`.
#[tokio::test(flavor = "multi_thread")]
async fn signing_in_with_apple_posts_back_and_brings_the_name_once() {
    use base64::Engine as _;
    use p256::{
        ecdsa::{signature::Verifier, Signature, SigningKey, VerifyingKey},
        pkcs8::{EncodePrivateKey, LineEnding},
    };
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let signing = SigningKey::from_bytes(&[7u8; 32].into()).unwrap();
    let public = *signing.verifying_key();
    let pem = signing.to_pkcs8_pem(LineEnding::LF).unwrap();

    let token = move |Form(f): Form<HashMap<String, String>>| async move {
        let secret = &f["client_secret"];
        let (input, sig) = secret.rsplit_once('.').unwrap();
        let sig = Signature::from_slice(&b64.decode(sig).unwrap()).unwrap();
        let signed = VerifyingKey::verify(&public, input.as_bytes(), &sig).is_ok();
        let claims: Value =
            serde_json::from_slice(&b64.decode(input.split('.').nth(1).unwrap()).unwrap()).unwrap();
        if !signed || claims["iss"] != "TEAM" || claims["sub"] != "com.test.signin" {
            return Json(json!({ "error": "invalid_client" }));
        }
        let who = &f["code"];
        let id = json!({
            "iss": "https://appleid.apple.com",
            "aud": "com.test.signin",
            "exp": 4_000_000_000i64,
            "sub": format!("apple-{who}"),
            "email": format!("{who}@x.com"),
            "email_verified": "true",
        });
        Json(json!({
            "access_token": "at",
            "id_token": format!("e30.{}.sig", b64.encode(id.to_string())),
        }))
    };
    let apple = spawn(Router::new().route("/token", post(token))).await;
    let key = tenkts_server::AppleKey::new("TEAM".into(), "KEY".into(), &pem).unwrap();
    let mut p = Provider::apple("com.test.signin".into(), key);
    p.token_url = format!("{apple}/token");
    let auth = Arc::new(Auth::in_memory(
        vec![p],
        "https://tenkts.test",
        Allow::parse("*"),
    ));
    let url = spawn(tenkts_server::router(
        auth,
        Arc::new(Libraries::in_memory()),
    ))
    .await;

    blocking(move || {
        let once = |user: Option<&str>| {
            let app = ApiStore::open(&url, None).unwrap();
            let start = app.begin_signin("apple", "").unwrap();
            assert!(
                start.url.contains("response_mode=form_post"),
                "{}",
                start.url
            );
            let mut form = vec![("code", "ann"), ("state", start.login_id.as_str())];
            if let Some(u) = user {
                form.push(("user", u));
            }
            let page = http()
                .post(&format!("{url}/v1/auth/callback/apple"))
                .send_form(&form)
                .unwrap()
                .into_string()
                .unwrap();
            assert!(page.contains(&start.code), "{page}");
            http()
                .post(&format!("{url}/v1/auth/confirm"))
                .send_form(&[("state", &start.login_id), ("key", confirm_key(&page))])
                .unwrap();
            match app.poll_signin(&start).unwrap() {
                SignInPoll::Ok { user, .. } => user,
                other => panic!("expected to be signed in, got {other:?}"),
            }
        };
        let first = once(Some(
            r#"{"name":{"firstName":"Ann","lastName":"Lee"},"email":"ann@x.com"}"#,
        ));
        assert_eq!(first.email, "ann@x.com");
        assert_eq!(first.name, "Ann Lee");
        // Apple tells the name only the first time; the account keeps it.
        let again = once(None);
        assert_eq!(again.id, first.id);
        assert_eq!(again.name, "Ann Lee");

        // Cancelling at Apple comes back as a posted error.
        let app = ApiStore::open(&url, None).unwrap();
        let start = app.begin_signin("apple", "").unwrap();
        let refused = http()
            .post(&format!("{url}/v1/auth/callback/apple"))
            .send_form(&[
                ("error", "user_cancelled_authorize"),
                ("state", &start.login_id),
            ]);
        assert!(matches!(refused, Err(ureq::Error::Status(400, _))));
        assert!(matches!(
            app.poll_signin(&start).unwrap(),
            SignInPoll::Error { .. }
        ));
    })
    .await;
}

/// A Paddle webhook signed as Paddle signs it (`ts=…;h1=…`, HMAC-SHA256 of `ts:body`).
fn paddle_signature(secret: &str, ts: i64, body: &str) -> String {
    use hmac::{Hmac, Mac};
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(format!("{ts}:{body}").as_bytes());
    let hex: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("ts={ts};h1={hex}")
}

const PADDLE_EVENT: &str = r#"{"event_id":"evt_01","event_type":"transaction.completed","occurred_at":"2026-11-12T10:00:00.000000Z","data":{"id":"txn_01"}}"#;

/// The status of posting `PADDLE_EVENT` to the webhook with this signature.
async fn post_paddle_event(hook: &str, signature: String) -> u16 {
    let hook = hook.to_string();
    blocking(move || {
        match http()
            .post(&hook)
            .set("Paddle-Signature", &signature)
            .set("Content-Type", "application/json")
            .send_string(PADDLE_EVENT)
        {
            Ok(r) => r.status(),
            Err(ureq::Error::Status(code, _)) => code,
            Err(e) => panic!("{e}"),
        }
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn paddle_webhooks_are_taken_once_and_only_when_signed() {
    use tenkts_server::auth::billing::PaddleSetting;
    let server = server_allowing("*").await;
    let hook = format!("{}/v1/paddle/webhook", server.url);
    let secret = "pdl_ntfset_01test";
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let signed = |secret: &str, ts: i64| paddle_signature(secret, ts, PADDLE_EVENT);
    // Before the server has a secret, Paddle is asked to send it again later.
    assert_eq!(post_paddle_event(&hook, signed(secret, now)).await, 503);
    let auth = server.auth.clone();
    blocking(move || {
        auth.set_paddle_setting(PaddleSetting::WebhookSecret, secret)
            .unwrap()
    })
    .await;
    assert_eq!(
        post_paddle_event(&hook, signed("pdl_ntfset_other", now)).await,
        401
    );
    assert_eq!(post_paddle_event(&hook, String::new()).await, 401);
    assert_eq!(post_paddle_event(&hook, signed(secret, now)).await, 200);
    // A second delivery of the same event is answered 200 and changes nothing.
    assert_eq!(post_paddle_event(&hook, signed(secret, now + 1)).await, 200);
    let auth = server.auth.clone();
    let kept = blocking(move || auth.paddle_event("evt_01").unwrap()).await;
    assert_eq!(
        kept,
        Some((
            "transaction.completed".into(),
            "txn_01 is not a purchase of this server".into(),
            true
        ))
    );
}

/// A pretend Paddle API: makes customer `ctm_1` and transactions `txn_1`, `txn_2`, …
/// whose checkout is `<store>/pay?_ptxn=…`, and keeps every request body it was sent.
async fn fake_paddle(store: String) -> (String, Arc<std::sync::Mutex<Vec<(String, Value)>>>) {
    let seen: Arc<std::sync::Mutex<Vec<(String, Value)>>> = Arc::default();
    let (s1, s2, s3, s4) = (seen.clone(), seen.clone(), seen.clone(), seen.clone());
    let router = Router::new()
        .route(
            "/subscriptions/{id}/preview",
            axum::routing::patch(move |Json(body): Json<Value>| {
                let seen = s3.clone();
                async move {
                    seen.lock().unwrap().push(("preview".into(), body));
                    Json(json!({ "data": { "currency_code": "USD", "immediate_transaction":
                        { "currency_code": "USD", "details": { "totals": { "grand_total": "1500" } } } } }))
                }
            }),
        )
        .route(
            "/subscriptions/{id}",
            axum::routing::patch(move |axum::extract::Path(id): axum::extract::Path<String>, Json(body): Json<Value>| {
                let seen = s4.clone();
                async move {
                    seen.lock().unwrap().push((format!("change {id}"), body));
                    Json(json!({ "data": { "id": id } }))
                }
            }),
        )
        .route(
            "/customers/{id}/portal-sessions",
            post(|| async {
                Json(json!({ "data": { "urls": { "general": { "overview": "https://customer-portal.paddle.com/cpl_1" } } } }))
            }),
        )
        .route(
            "/customers",
            post(move |Json(body): Json<Value>| {
                let seen = s1.clone();
                async move {
                    seen.lock().unwrap().push(("customer".into(), body));
                    Json(json!({ "data": { "id": "ctm_1" } }))
                }
            }),
        )
        .route(
            "/transactions",
            post(move |headers: HeaderMap, Json(body): Json<Value>| {
                let seen = s2.clone();
                let store = store.clone();
                async move {
                    assert_eq!(
                        headers.get("authorization").unwrap(),
                        "Bearer pdl_sdbx_apikey_01test"
                    );
                    let mut seen = seen.lock().unwrap();
                    seen.push(("transaction".into(), body));
                    let id = format!("txn_{}", seen.len());
                    Json(json!({ "data": { "id": id, "checkout": { "url": format!("{store}/pay?_ptxn={id}") } } }))
                }
            }),
        );
    (spawn(router).await, seen)
}

fn cookie_of(response: &ureq::Response) -> String {
    response
        .header("set-cookie")
        .and_then(|c| c.split(';').next())
        .unwrap_or("")
        .to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_credit_pack_is_bought_through_the_billing_page_and_credited_by_the_webhook() {
    use tenkts_server::auth::billing::{Pack, PaddleSetting};
    let server = server_allowing("*").await;
    let (paddle, seen) = fake_paddle(server.url.clone()).await;
    let secret = "pdl_ntfset_01test";
    let auth = server.auth.clone();
    let url = server.url.clone();
    blocking(move || {
        for (s, v) in [
            (PaddleSetting::Environment, "sandbox"),
            (PaddleSetting::ApiKey, "pdl_sdbx_apikey_01test"),
            (PaddleSetting::WebhookSecret, secret),
            (PaddleSetting::ClientToken, "test_client_token"),
            (PaddleSetting::CheckoutUrl, &format!("{url}/pay")),
        ] {
            auth.set_paddle_setting(s, v).unwrap();
        }
        auth.set_paddle_api_base(&paddle).unwrap();
        auth.set_billing_pack(&Pack {
            key: "usd-10".into(),
            name: "$10".into(),
            price_id: "pri_10".into(),
            credit: 10_000_000,
            sort: 0,
        })
        .unwrap();
    })
    .await;
    let url = server.url.clone();
    let ann = blocking(move || sign_in(&url, "ann").unwrap()).await;

    let url = server.url.clone();
    let token = ann.clone();
    let (before, link) = blocking(move || {
        let summary: Value = http()
            .get(&format!("{url}/v1/billing"))
            .set("Authorization", &format!("Bearer {token}"))
            .call()
            .unwrap()
            .into_json()
            .unwrap();
        assert_eq!(summary["payments"], json!(true));
        assert_eq!(summary["plan"], json!("payg"));
        assert_eq!(summary["packs"][0]["credit"], json!("$10.00"));
        let link: Value = http()
            .post(&format!("{url}/v1/billing/link"))
            .set("Authorization", &format!("Bearer {token}"))
            .call()
            .unwrap()
            .into_json()
            .unwrap();
        (
            summary["balance_micros"].as_i64().unwrap(),
            link["url"].as_str().unwrap().to_string(),
        )
    })
    .await;
    assert!(
        link.starts_with(&format!("{}/billing?t=", server.url)),
        "{link}"
    );

    let url = server.url.clone();
    let checkout = blocking(move || {
        // The link signs the browser in and comes back without the token.
        let opened = http().get(&link).call().unwrap();
        assert_eq!(opened.status(), 303);
        assert_eq!(opened.header("location"), Some("/billing"));
        let cookie = cookie_of(&opened);
        assert!(cookie.starts_with("tinker_billing="), "{cookie}");
        assert!(
            matches!(http().get(&link).call(), Err(ureq::Error::Status(401, _))),
            "only once"
        );
        let page = http()
            .get(&format!("{url}/billing"))
            .set("Cookie", &cookie)
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        assert!(
            page.contains("ann@x.com") && page.contains("name=\"pack\" value=\"usd-10\""),
            "{page}"
        );
        assert!(matches!(
            http().get(&format!("{url}/billing")).call(),
            Err(ureq::Error::Status(401, _))
        ));
        // The cookie alone does not buy: the form's key, which only the page has, must come too.
        let buy = |key: &str| {
            http()
                .post(&format!("{url}/billing/buy"))
                .set("Cookie", &cookie)
                .send_form(&[("pack", "usd-10"), ("key", key)])
        };
        assert!(matches!(buy(""), Err(ureq::Error::Status(403, _))));
        assert!(matches!(buy("guess"), Err(ureq::Error::Status(403, _))));
        let bought = buy(confirm_key(&page)).unwrap();
        assert_eq!(bought.status(), 303);
        bought.header("location").unwrap().to_string()
    })
    .await;
    assert_eq!(checkout, format!("{}/pay?_ptxn=txn_2", server.url));
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen[0].0, "customer");
        assert_eq!(seen[0].1["email"], json!("ann@x.com"));
        let txn = &seen[1].1;
        assert_eq!(
            txn["items"],
            json!([{ "price_id": "pri_10", "quantity": 1 }])
        );
        assert_eq!(txn["customer_id"], json!("ctm_1"));
        assert_eq!(txn["custom_data"]["kind"], json!("pack"));
    }

    let pay = blocking(move || http().get(&checkout).call().unwrap().into_string().unwrap()).await;
    assert!(pay.contains("cdn.paddle.com/paddle/v2/paddle.js"));
    assert!(pay.contains("Paddle.Environment.set(\"sandbox\")"));
    assert!(pay.contains("\"test_client_token\""));
    assert!(pay.contains(&format!("{}/pay/done", server.url)));

    // Nothing is credited until Paddle says the transaction was paid.
    let auth = server.auth.clone();
    let open = blocking(move || auth.purchases(Some("ann@x.com")).unwrap()).await;
    assert_eq!(
        (open[0].transaction_id.as_str(), open[0].status.as_str()),
        ("txn_2", "open")
    );
    let paid = r#"{"event_id":"evt_paid","event_type":"transaction.completed","occurred_at":"2026-11-12T10:00:00.000000Z","data":{"id":"txn_2","status":"completed","currency_code":"USD","items":[{"price":{"id":"pri_10"},"quantity":1}],"details":{"totals":{"grand_total":"1000"}}}}"#;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let hook = format!("{}/v1/paddle/webhook", server.url);
    for _ in 0..2 {
        let (hook, signature) = (hook.clone(), paddle_signature(secret, now, paid));
        let status = blocking(move || {
            http()
                .post(&hook)
                .set("Paddle-Signature", &signature)
                .send_string(paid)
                .unwrap()
                .status()
        })
        .await;
        assert_eq!(status, 200);
    }
    let url = server.url.clone();
    let after = blocking(move || {
        let summary: Value = http()
            .get(&format!("{url}/v1/billing"))
            .set("Authorization", &format!("Bearer {ann}"))
            .call()
            .unwrap()
            .into_json()
            .unwrap();
        summary["balance_micros"].as_i64().unwrap()
    })
    .await;
    assert_eq!(
        after,
        before + 10_000_000,
        "credited once, though sent twice"
    );
}

/// Post a Paddle event to the server's webhook, signed with `secret`; the status.
async fn send_paddle_event(server: &Server, secret: &str, body: String) -> u16 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let (hook, signature) = (
        format!("{}/v1/paddle/webhook", server.url),
        paddle_signature(secret, now, &body),
    );
    blocking(move || {
        http()
            .post(&hook)
            .set("Paddle-Signature", &signature)
            .send_string(&body)
            .map(|r| r.status())
            .unwrap_or_else(|e| match e {
                ureq::Error::Status(code, _) => code,
                e => panic!("{e}"),
            })
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_subscription_bought_on_the_billing_page_gives_its_model_login_and_credit() {
    use tenkts_server::auth::billing::{PaddleSetting, Plan};
    let server = server_allowing("*").await;
    let (paddle, seen) = fake_paddle(server.url.clone()).await;
    let secret = "pdl_ntfset_01test";
    let auth = server.auth.clone();
    let url = server.url.clone();
    blocking(move || {
        for (s, v) in [
            (PaddleSetting::Environment, "sandbox"),
            (PaddleSetting::ApiKey, "pdl_sdbx_apikey_01test"),
            (PaddleSetting::WebhookSecret, secret),
            (PaddleSetting::ClientToken, "test_client_token"),
            (PaddleSetting::CheckoutUrl, &format!("{url}/pay")),
        ] {
            auth.set_paddle_setting(s, v).unwrap();
        }
        auth.set_paddle_api_base(&paddle).unwrap();
        for (name, default) in [("everyday", true), ("better", false)] {
            auth.save_model_login(&tenkts_server::ModelLogin {
                name: name.into(),
                provider: "anthropic".into(),
                api_key: format!("sk-{name}"),
                base_url: String::new(),
                model: format!("model-{name}"),
                context_window: 0,
                is_default: default,
            })
            .unwrap();
        }
        auth.set_billing_plan(&Plan {
            key: "plus".into(),
            name: "Plus".into(),
            price_id: "pri_plus".into(),
            model_login: "better".into(),
            monthly_credit: 30_000_000,
            sort: 0,
        })
        .unwrap();
    })
    .await;
    let ann = signed_in(&server.url, "ann").await;
    let url = server.url.clone();
    let token = ann.clone();
    let get = move |path: &str| -> Value {
        http()
            .get(&format!("{url}{path}"))
            .set("Authorization", &format!("Bearer {token}"))
            .call()
            .unwrap()
            .into_json()
            .unwrap()
    };
    let (get2, get3) = (get.clone(), get.clone());
    let before = blocking(move || {
        assert_eq!(get2("/v1/model-login")["model"], json!("model-everyday"));
        get2("/v1/billing")
    })
    .await;
    assert_eq!(before["plans"][0]["monthly_credit"], json!("$30.00"));

    let url = server.url.clone();
    let token = ann.clone();
    let checkout = blocking(move || {
        let link: Value = http()
            .post(&format!("{url}/v1/billing/link"))
            .set("Authorization", &format!("Bearer {token}"))
            .call()
            .unwrap()
            .into_json()
            .unwrap();
        let cookie = cookie_of(&http().get(link["url"].as_str().unwrap()).call().unwrap());
        let page = http()
            .get(&format!("{url}/billing"))
            .set("Cookie", &cookie)
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        assert!(page.contains("name=\"plan\" value=\"plus\""), "{page}");
        let bought = http()
            .post(&format!("{url}/billing/buy"))
            .set("Cookie", &cookie)
            .send_form(&[("plan", "plus"), ("key", confirm_key(&page))])
            .unwrap();
        let key = confirm_key(&page).to_string();
        (cookie, key, bought.header("location").unwrap().to_string())
    })
    .await;
    let (cookie, key, checkout) = checkout;
    let txn = checkout.rsplit("_ptxn=").next().unwrap().to_string();
    {
        let seen = seen.lock().unwrap();
        let body = &seen.last().unwrap().1;
        assert_eq!(
            body["items"],
            json!([{ "price_id": "pri_plus", "quantity": 1 }])
        );
        assert_eq!(body["custom_data"]["kind"], json!("subscription"));
    }

    let paid = json!({
        "event_id": "evt_sub_paid", "event_type": "transaction.completed",
        "occurred_at": "2026-11-12T10:00:01.000000Z",
        "data": { "id": txn, "status": "completed", "subscription_id": "sub_1", "customer_id": "ctm_1",
                  "currency_code": "USD", "details": { "totals": { "grand_total": "3000" } },
                  "items": [{ "price": { "id": "pri_plus" }, "quantity": 1 }],
                  "billing_period": { "starts_at": "2026-11-12T10:00:00Z", "ends_at": "2026-12-12T10:00:00Z" } }
    });
    assert_eq!(
        send_paddle_event(&server, secret, paid.to_string()).await,
        200
    );
    let created = json!({
        "event_id": "evt_sub_created", "event_type": "subscription.created",
        "occurred_at": "2026-11-12T10:00:00.500000Z",
        "data": { "id": "sub_1", "status": "active", "customer_id": "ctm_1",
                  "items": [{ "price": { "id": "pri_plus" }, "quantity": 1 }],
                  "current_billing_period": { "starts_at": "2026-11-12T10:00:00Z", "ends_at": "2026-12-12T10:00:00Z" },
                  "scheduled_change": null }
    });
    assert_eq!(
        send_paddle_event(&server, secret, created.to_string()).await,
        200
    );

    let after = blocking(move || {
        assert_eq!(
            get3("/v1/model-login")["model"],
            json!("model-better"),
            "the plan's login"
        );
        get3("/v1/billing")
    })
    .await;
    assert_eq!(after["plan"], json!("plus"));
    assert_eq!(after["plan_credit"], json!("$30.00"));
    assert_eq!(after["subscription"]["status"], json!("active"));
    assert_eq!(
        after["subscription"]["period_ends_at"],
        json!("2026-12-12T10:00:00Z")
    );

    // A second subscription cannot be bought while this one stands.
    let url = server.url.clone();
    let (page, again) = blocking(move || {
        let page = http()
            .get(&format!("{url}/billing"))
            .set("Cookie", &cookie)
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        let again = http()
            .post(&format!("{url}/billing/buy"))
            .set("Cookie", &cookie)
            .send_form(&[("plan", "plus"), ("key", &key)]);
        (page, again)
    })
    .await;
    assert!(
        page.contains("Your plan: <b>Plus</b>, renews on 2026-12-12"),
        "{page}"
    );
    assert!(matches!(again, Err(ureq::Error::Status(409, _))));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_subscriber_switches_plan_after_seeing_the_cost_and_opens_the_portal() {
    use tenkts_server::auth::billing::{PaddleSetting, Plan};
    let server = server_allowing("*").await;
    let (paddle, seen) = fake_paddle(server.url.clone()).await;
    let secret = "pdl_ntfset_01test";
    let ann = signed_in(&server.url, "ann").await;
    let auth = server.auth.clone();
    let url = server.url.clone();
    let token = ann.clone();
    let link = blocking(move || {
        for (s, v) in [
            (PaddleSetting::Environment, "sandbox"),
            (PaddleSetting::ApiKey, "pdl_sdbx_apikey_01test"),
            (PaddleSetting::WebhookSecret, secret),
            (PaddleSetting::ClientToken, "test_client_token"),
            (PaddleSetting::CheckoutUrl, &format!("{url}/pay")),
        ] {
            auth.set_paddle_setting(s, v).unwrap();
        }
        auth.set_paddle_api_base(&paddle).unwrap();
        for (key, price, credit) in [
            ("plus", "pri_plus", 30_000_000),
            ("pro", "pri_pro", 60_000_000),
        ] {
            auth.set_billing_plan(&Plan {
                key: key.into(),
                name: key.to_uppercase(),
                price_id: price.into(),
                model_login: String::new(),
                monthly_credit: credit,
                sort: 0,
            })
            .unwrap();
        }
        let link: Value = http()
            .post(&format!("{url}/v1/billing/link"))
            .set("Authorization", &format!("Bearer {token}"))
            .call()
            .unwrap()
            .into_json()
            .unwrap();
        link["url"].as_str().unwrap().to_string()
    })
    .await;
    // Ann is on plus, through a payment of the server's own checkout.
    let auth = server.auth.clone();
    blocking(move || {
        let id = auth.user_for_token(&ann).unwrap().id;
        auth.record_purchase("txn_1", &id, "subscription", "plus", "pri_plus", 30_000_000)
            .unwrap();
        auth.save_paddle_customer(&id, "ctm_1").unwrap();
    })
    .await;
    let paid = json!({
        "event_id": "evt_paid", "event_type": "transaction.completed", "occurred_at": "2026-11-12T10:00:01Z",
        "data": { "id": "txn_1", "status": "completed", "subscription_id": "sub_9", "customer_id": "ctm_1",
                  "currency_code": "USD", "details": { "totals": { "grand_total": "3000" } },
                  "items": [{ "price": { "id": "pri_plus" }, "quantity": 1 }],
                  "billing_period": { "starts_at": "2026-11-12T10:00:00Z", "ends_at": "2026-12-12T10:00:00Z" } }
    });
    assert_eq!(
        send_paddle_event(&server, secret, paid.to_string()).await,
        200
    );

    let url = server.url.clone();
    let (page, preview, done, portal) = blocking(move || {
        let cookie = cookie_of(&http().get(&link).call().unwrap());
        let page = http()
            .get(&format!("{url}/billing"))
            .set("Cookie", &cookie)
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        // Another page cannot change the plan with the browser's cookie: it has no key.
        let forged = http()
            .post(&format!("{url}/billing/change"))
            .set("Cookie", &cookie)
            .send_form(&[("plan", "pro"), ("confirm", "1")]);
        assert!(matches!(forged, Err(ureq::Error::Status(403, _))));
        let preview = http()
            .post(&format!("{url}/billing/change"))
            .set("Cookie", &cookie)
            .send_form(&[("plan", "pro"), ("key", confirm_key(&page))])
            .unwrap()
            .into_string()
            .unwrap();
        let done = http()
            .post(&format!("{url}/billing/change"))
            .set("Cookie", &cookie)
            .send_form(&[("plan", "pro"), ("confirm", "1"), ("key", confirm_key(&preview))])
            .unwrap()
            .into_string()
            .unwrap();
        let portal = http()
            .get(&format!("{url}/billing/portal"))
            .set("Cookie", &cookie)
            .call()
            .unwrap();
        (
            page,
            preview,
            done,
            portal.header("location").unwrap_or("").to_string(),
        )
    })
    .await;
    assert!(
        page.contains("Your plan: <b>PLUS</b>") && page.contains("action=\"/billing/change\""),
        "{page}"
    );
    assert!(
        preview.contains("15.00 USD") && preview.contains("name=\"confirm\""),
        "{preview}"
    );
    assert!(done.contains("You are moving to PRO"), "{done}");
    assert_eq!(portal, "https://customer-portal.paddle.com/cpl_1");
    let seen = seen.lock().unwrap();
    let kinds: Vec<&str> = seen.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        kinds,
        ["preview", "change sub_9"],
        "only the confirmed press changes it"
    );
    assert_eq!(
        seen[1].1["proration_billing_mode"],
        json!("prorated_immediately")
    );
    assert_eq!(
        seen[1].1["items"],
        json!([{ "price_id": "pri_pro", "quantity": 1 }])
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn without_paddle_settings_the_app_is_told_there_are_no_payments() {
    let server = server_allowing("*").await;
    let url = server.url.clone();
    blocking(move || {
        let ann = sign_in(&url, "ann").unwrap();
        let summary: Value = http()
            .get(&format!("{url}/v1/billing"))
            .set("Authorization", &format!("Bearer {ann}"))
            .call()
            .unwrap()
            .into_json()
            .unwrap();
        assert_eq!(summary["payments"], json!(false));
        assert!(matches!(
            http()
                .post(&format!("{url}/v1/billing/link"))
                .set("Authorization", &format!("Bearer {ann}"))
                .call(),
            Err(ureq::Error::Status(503, _))
        ));
    })
    .await;
}

/// One call to the server as `token`: the status and the JSON answer (`Null` when none).
fn group_call(
    url: &str,
    token: &str,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> (u16, Value) {
    let req = http()
        .request(method, &format!("{url}{path}"))
        .set("Authorization", &format!("Bearer {token}"));
    let res = match body {
        Some(b) => req.send_json(b),
        None => req.call(),
    };
    let r = match res {
        Ok(r) => r,
        Err(ureq::Error::Status(_, r)) => r,
        Err(e) => panic!("{e}"),
    };
    let status = r.status();
    let text = r.into_string().unwrap();
    (status, serde_json::from_str(&text).unwrap_or(Value::Null))
}

#[tokio::test(flavor = "multi_thread")]
async fn groups_invite_join_and_block_over_http() {
    let s = server_allowing("*").await;
    blocking(move || {
        let (ann, bob, cat) = (
            sign_in(&s.url, "ann").unwrap(),
            sign_in(&s.url, "bob").unwrap(),
            sign_in(&s.url, "cat").unwrap(),
        );
        let call = |t: &str, m: &str, p: &str, b: Option<Value>| group_call(&s.url, t, m, p, b);

        // Ann makes a group and invites Bob, who uses the server, and Dan, who doesn't yet.
        let (st, made) = call(
            &ann,
            "POST",
            "/v1/groups",
            Some(json!({"name": "Chess club", "emails": ["bob@x.com", "dan@y.org"], "message": "hi"})),
        );
        assert_eq!(st, 201, "{made}");
        let gid = made["group"]["id"].as_str().unwrap().to_string();
        assert_eq!(made["invites"][0]["outcome"], "invited");
        assert_eq!(made["invites"][1]["outcome"], "no_mail", "this server sends no email");
        assert_eq!(call(&bob, "GET", &format!("/v1/groups/{gid}"), None).0, 404, "not a member yet");

        // Bob accepts.
        let (_, inbox) = call(&bob, "GET", "/v1/groups/invitations", None);
        let inv = inbox["invitations"][0]["id"].as_i64().unwrap();
        assert_eq!(inbox["invitations"][0]["group_name"], "Chess club");
        let (st, joined) = call(&bob, "POST", &format!("/v1/groups/invitations/{inv}"), Some(json!({"answer": "accept"})));
        assert_eq!((st, joined["role"].as_str()), (200, Some("member")));
        let (st, detail) = call(&bob, "GET", &format!("/v1/groups/{gid}"), None);
        assert_eq!((st, detail["members"].as_array().unwrap().len()), (200, 2));
        assert_eq!(
            call(&bob, "PATCH", &format!("/v1/groups/{gid}"), Some(json!({"name": "Mine"}))).0,
            422,
            "only the owner renames"
        );
        // POST renames too (Android's HTTP client has no PATCH).
        let (st, renamed) = call(&ann, "POST", &format!("/v1/groups/{gid}"), Some(json!({"name": "Chess club!"})));
        assert_eq!((st, renamed["name"].as_str()), (200, Some("Chess club!")));
        call(&ann, "POST", &format!("/v1/groups/{gid}"), Some(json!({"name": "Chess club"})));

        // Cat asks to join; the answer is the same for a group that does not exist.
        let ask = |name: &str| call(&cat, "POST", "/v1/groups/join", Some(json!({"name": name, "owner_email": "ann@x.com"}))).0;
        assert_eq!((ask("chess CLUB"), ask("No such group")), (204, 204));
        let (_, inbox) = call(&ann, "GET", "/v1/groups/invitations", None);
        let req = inbox["requests"].as_array().unwrap();
        assert_eq!(req.len(), 1);
        let rid = req[0]["id"].as_i64().unwrap();
        assert_eq!(call(&ann, "POST", &format!("/v1/groups/requests/{rid}"), Some(json!({"answer": "maybe"}))).0, 422);
        assert_eq!(call(&ann, "POST", &format!("/v1/groups/requests/{rid}"), Some(json!({"answer": "block"}))).0, 204);
        let (_, blocked) = call(&ann, "GET", "/v1/blocks", None);
        let cat_id = blocked[0]["id"].as_str().unwrap().to_string();
        assert_eq!(blocked[0]["email"], "cat@x.com");
        assert_eq!(call(&ann, "DELETE", &format!("/v1/blocks/{cat_id}"), None).0, 204);
        assert_eq!(call(&ann, "DELETE", &format!("/v1/blocks/{cat_id}"), None).0, 404);

        // Bob leaves; Ann deletes the group.
        assert_eq!(call(&bob, "DELETE", &format!("/v1/groups/{gid}/members/me"), None).0, 204);
        assert_eq!(call(&bob, "GET", "/v1/groups", None).1, json!([]));
        assert_eq!(call(&ann, "DELETE", &format!("/v1/groups/{gid}"), None).0, 204);
        assert_eq!(call(&ann, "GET", "/v1/groups", None).1, json!([]));
        assert_eq!(group_call(&s.url, "nonsense", "GET", "/v1/groups", None).0, 401);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn people_without_an_account_are_emailed_a_group_invitation() {
    use tenkts_server::mail::{MailSettings, Mailer, Security};
    let (port, got) = fake_smtp().await;
    let mailer = Mailer::new(MailSettings {
        host: "localhost".into(),
        port,
        security: Security::None,
        user: String::new(),
        password: String::new(),
        from: "Tinker <no-reply@tenkts.test>".into(),
        daily_limit: 2,
    })
    .unwrap();
    let s = server_set_up("*", |auth| auth.with_mailer(Some(mailer))).await;
    blocking(move || {
        let ann = sign_in(&s.url, "ann").unwrap();
        let _bob = sign_in(&s.url, "bob").unwrap();
        let (st, made) = group_call(
            &s.url,
            &ann,
            "POST",
            "/v1/groups",
            Some(json!({
                "name": "Chess club",
                "emails": ["bob@x.com", "dan@y.org", "eve@y.org", "fay@y.org"],
                "message": "Come play",
                "lang": "en"
            })),
        );
        assert_eq!(st, 201, "{made}");
        let outcomes: Vec<&str> = made["invites"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["outcome"].as_str().unwrap())
            .collect();
        // Bob uses the server: no email. Two a day for Ann: the third is not sent, but waits.
        assert_eq!(outcomes, ["invited", "emailed", "emailed", "not_emailed"]);
        let sent = got.lock().unwrap().clone();
        assert_eq!(sent.len(), 2);
        let m = &sent[0];
        assert!(
            m.contains("From: \"ann via Tinker\" <no-reply@tenkts.test>"),
            "{m}"
        );
        assert!(m.contains("Reply-To: ann@x.com"), "{m}");
        assert!(m.contains("To: dan@y.org"), "{m}");
        assert!(
            m.contains("Subject: ann invited you to Chess club on Tinker"),
            "{m}"
        );
        let gid = made["group"]["id"].as_str().unwrap();
        let (_, detail) = group_call(&s.url, &ann, "GET", &format!("/v1/groups/{gid}"), None);
        let waiting = detail["invites"].as_array().unwrap();
        assert_eq!(waiting.len(), 4, "every invitation waits, emailed or not");
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_groups_gallery_shows_its_members_apps_to_members_only() {
    let s = server_allowing("*").await;
    blocking(move || {
        let (ann, bob, cat) = (
            sign_in(&s.url, "ann").unwrap(),
            sign_in(&s.url, "bob").unwrap(),
            sign_in(&s.url, "cat").unwrap(),
        );
        let call = |t: &str, m: &str, p: &str, b: Option<Value>| group_call(&s.url, t, m, p, b);
        let (_, made) = call(
            &ann,
            "POST",
            "/v1/groups",
            Some(json!({"name": "Club", "emails": ["bob@x.com"]})),
        );
        let gid = made["group"]["id"].as_str().unwrap().to_string();
        let (_, inbox) = call(&bob, "GET", "/v1/groups/invitations", None);
        let inv = inbox["invitations"][0]["id"].as_i64().unwrap();
        call(
            &bob,
            "POST",
            &format!("/v1/groups/invitations/{inv}"),
            Some(json!({"answer": "accept"})),
        );

        let bob_lib = ApiStore::connect(&s.url, &bob).unwrap();
        let clock = bob_lib
            .insert_app("a clock", "Clock", "<p>clock</p>", "p", "m", "")
            .unwrap();
        let apps = format!("/v1/groups/{gid}/apps");
        assert_eq!(
            call(&bob, "POST", &apps, Some(json!({"app": clock + 100}))).0,
            422,
            "not in his library"
        );
        assert_eq!(
            call(&cat, "POST", &apps, Some(json!({"app": clock}))).0,
            404,
            "not a member"
        );
        assert_eq!(
            call(&bob, "POST", &apps, Some(json!({"app": clock}))).0,
            204
        );

        let (st, list) = call(&ann, "GET", &apps, None);
        assert_eq!(st, 200);
        assert_eq!(list.as_array().unwrap().len(), 1);
        assert_eq!(
            (list[0]["title"].as_str(), list[0]["mine"].as_bool()),
            (Some("Clock"), Some(false))
        );
        let owner = list[0]["owner_id"].as_str().unwrap().to_string();
        let one = format!("/v1/groups/{gid}/apps/{owner}/{clock}");
        let (st, got) = call(&ann, "GET", &one, None);
        assert_eq!((st, got["html"].as_str()), (200, Some("<p>clock</p>")));
        assert_eq!(call(&cat, "GET", &one, None).0, 404);
        assert_eq!(call(&cat, "GET", &apps, None).0, 404);
        assert_eq!(
            call(&ann, "GET", &format!("{one}/thumb"), None).0,
            404,
            "it has no picture"
        );

        // An app deleted from the library leaves the gallery.
        let gone = bob_lib
            .insert_app("a dial", "Dial", "<p>dial</p>", "p", "m", "")
            .unwrap();
        call(&bob, "POST", &apps, Some(json!({"app": gone})));
        assert_eq!(
            call(&ann, "GET", &apps, None).1.as_array().unwrap().len(),
            2
        );
        bob_lib.delete_current(gone).unwrap();
        assert_eq!(
            call(&ann, "GET", &apps, None).1.as_array().unwrap().len(),
            1
        );

        // The owner takes it out.
        assert_eq!(call(&ann, "DELETE", &one, None).0, 204);
        assert_eq!(call(&ann, "GET", &apps, None).1, json!([]));
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_app_sends_a_pages_pictures_once_and_lists_them() {
    use tinker_core::publish::{self, Kept, ListedFile, PageList};
    let s = server_allowing("*").await;
    blocking(move || {
        let token = sign_in(&s.url, "ann").unwrap();
        let api = ApiStore::connect(&s.url, &token).unwrap();
        api.site_set_handle("ann").unwrap();
        // A picture as Publish makes it ready: cleaned, named by its hash.
        let chunk = |kind: &[u8], data: &[u8]| {
            let mut c = (data.len() as u32).to_be_bytes().to_vec();
            c.extend_from_slice(kind);
            c.extend_from_slice(data);
            c.extend_from_slice(&[0, 0, 0, 0]);
            c
        };
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend(chunk(b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0]));
        png.extend(chunk(b"tEXt", b"Location\0Lisbon"));
        png.extend(chunk(b"IEND", &[]));
        let k = Kept::new("cat.png", &png).unwrap();
        let shas = vec![k.sha256.clone()];
        assert_eq!(api.site_files_missing(&shas).unwrap(), Some(shas.clone()));
        api.site_file_put(&k.sha256, &k.bytes).unwrap();
        assert_eq!(api.site_files_missing(&shas).unwrap(), Some(vec![]));
        // The page lists it by its hash, and the server serves it for that page.
        let list = PageList {
            files: vec![ListedFile {
                id: 7,
                name: "cat.png".into(),
                mime: k.mime.into(),
                size: k.bytes.len(),
                created_at: 1,
                sha256: k.sha256.clone(),
            }],
            ..Default::default()
        };
        let html = publish::list("<p>cat</p>", &list).unwrap();
        let shared = tenkts_store::SitePublishShared {
            files: &shas,
            ..Default::default()
        };
        api.site_publish("pics", "Pics", &html, &shared).unwrap();
        let got = http()
            .get(&format!("{}/v1/site/ann/pics/files/{}", s.url, k.sha256))
            .call()
            .unwrap();
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut got.into_reader(), &mut bytes).unwrap();
        assert_eq!(bytes, k.bytes);
        assert!(
            !String::from_utf8_lossy(&bytes).contains("Lisbon"),
            "sent cleaned"
        );
        // A picture that was not sent is refused with the server's words.
        let other = vec!["f".repeat(64)];
        let refused = api
            .site_publish(
                "pics",
                "Pics",
                &html,
                &tenkts_store::SitePublishShared {
                    files: &other,
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(refused.to_string().contains("not uploaded"), "{refused}");
    })
    .await;
}

// ------------------------------------------------------------ the clarifier's proxy

/// What the pretend TypeSafe answers, and what it was sent.
#[derive(Default)]
struct Jev {
    /// The status and body of its answers; 200 and a usual answer when 0.
    status: u16,
    body: String,
    /// How long it takes to answer.
    delay_ms: u64,
    /// The authorization header and the body of each call.
    seen: Vec<(String, Value)>,
}

type JevState = Arc<std::sync::Mutex<Jev>>;

const JEV_ANSWER: &str = r#"{"answers":{"check":{"type":"noul","noul":0.9}},"usage":{"input_tokens":428,"output_tokens":3}}"#;

/// A pretend TypeSafe at `POST /v1/systemone`.
async fn fake_jev() -> (String, JevState) {
    let state: JevState = Default::default();
    let noted = state.clone();
    let answer = move |headers: HeaderMap, body: String| {
        let noted = noted.clone();
        async move {
            let (status, text, delay) = {
                let mut s = noted.lock().unwrap();
                let key = headers
                    .get("authorization")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                let body = serde_json::from_str(&body).unwrap_or(Value::Null);
                s.seen.push((key, body));
                match s.status {
                    0 => (200, JEV_ANSWER.to_string(), s.delay_ms),
                    n => (n, s.body.clone(), s.delay_ms),
                }
            };
            tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
            (
                axum::http::StatusCode::from_u16(status).unwrap(),
                [("content-type", "application/json"), ("retry-after", "7")],
                text,
            )
        }
    };
    let url = spawn(Router::new().route("/v1/systemone", post(answer))).await;
    (url, state)
}

/// A server with one Jev login, `jev`, at `endpoint`; its administrator signed in, and
/// then a user, whose session is returned.
async fn server_with_jev(endpoint: &str) -> (Server, String) {
    let server = server_allowing("*").await;
    server
        .auth
        .save_clarifier(&tenkts_server::Clarifier {
            name: "jev".into(),
            endpoint: endpoint.into(),
            api_key: "ts-server-key".into(),
            ..Default::default()
        })
        .unwrap();
    signed_in(&server.url, "boss").await;
    let ann = signed_in(&server.url, "ann").await;
    (server, ann)
}

/// POST `body` to the proxy as the app does: the status, Retry-After and the body.
async fn ask_jev(url: &str, token: &str, body: Value) -> (u16, Option<String>, Value) {
    let (url, token) = (url.to_string(), token.to_string());
    blocking(move || {
        let sent = http()
            .post(&format!("{url}/v1/clarifier/v1/systemone"))
            .set("authorization", &format!("Bearer {token}"))
            .send_json(body);
        let r = match sent {
            Ok(r) => r,
            Err(ureq::Error::Status(_, r)) => r,
            Err(e) => panic!("{e}"),
        };
        let (status, wait) = (r.status(), r.header("retry-after").map(str::to_string));
        let text = r.into_string().unwrap();
        let body = serde_json::from_str(&text).unwrap_or(Value::String(text));
        (status, wait, body)
    })
    .await
}

/// What the app asks when a login is checked, with a model the proxy replaces.
fn jev_body() -> Value {
    tinker_core::clarify::check_body("what-the-app-says")
}

/// Wait for the calls counted today to reach `want` (they are counted just after).
async fn counted_today(server: &Server, token: &str, want: u64) {
    let id = server.auth.user_for_token(token).unwrap().id;
    for _ in 0..200 {
        if server.auth.clarifier_calls_today(&id).unwrap() == want {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("{:?}", server.auth.clarifier_usage(None));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_clarifiers_key_stays_on_the_server_and_released_apps_still_work() {
    let (jev, state) = fake_jev().await;
    let (server, ann) = server_with_jev(&jev).await;

    // The app is sent here with its own session, and told where the text goes on to.
    let (url, token) = (server.url.clone(), ann.clone());
    let login: Value = blocking(move || {
        let r = http()
            .get(&format!("{url}/v1/clarifier-login"))
            .set("authorization", &format!("Bearer {token}"))
            .call()
            .unwrap();
        assert_eq!(r.header("cache-control"), Some("no-store"));
        r.into_json().unwrap()
    })
    .await;
    assert_eq!(login["endpoint"], json!("https://tenkts.test/v1/clarifier"));
    assert_eq!(login["api_key"], json!(ann));
    assert_eq!(login["model"], json!("jev-latest"));
    assert_eq!(login["upstream"], json!(jev));
    assert!(!login.to_string().contains("ts-server-key"));

    // The app's own code, unchanged, against the proxy.
    let app = tinker_core::clarify::Login {
        endpoint: format!("{}/v1/clarifier", server.url),
        api_key: ann.clone(),
        model: "jev-latest".into(),
    };
    tinker_core::clarify::check(
        &reqwest::Client::new(),
        &app,
        std::time::Duration::from_secs(5),
    )
    .await
    .unwrap();
    // The answer comes back whole; TypeSafe got the server's key and the login's
    // model, whatever the app said.
    let (status, _, answer) = ask_jev(&server.url, &ann, jev_body()).await;
    assert_eq!(status, 200);
    assert_eq!(answer, serde_json::from_str::<Value>(JEV_ANSWER).unwrap());
    {
        let seen = &state.lock().unwrap().seen;
        assert_eq!(seen.len(), 2);
        for (key, body) in seen {
            assert_eq!(key, "Bearer ts-server-key");
            assert_eq!(body["model"], "jev-latest");
            assert_eq!(body["state"]["request"], "a timer");
        }
    }

    // Counted once each, with TypeSafe's count of the tokens.
    counted_today(&server, &ann, 2).await;
    let usage = server.auth.clarifier_usage(None).unwrap();
    assert_eq!(usage.len(), 1);
    assert_eq!(
        (usage[0].email.as_str(), usage[0].login.as_str()),
        ("ann@x.com", "jev")
    );
    assert_eq!((usage[0].calls, usage[0].answered), (2, 2));
    assert_eq!(usage[0].input_tokens, 856);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_clarifier_proxy_answers_as_the_apps_breaker_expects() {
    use tenkts_server::auth::clarifier_usage::{PER_DAY_KEY, PER_MINUTE_KEY};
    use tinker_core::clarify::{failure, Failure};
    let (jev, state) = fake_jev().await;
    let (server, ann) = server_with_jev(&jev).await;
    let url = server.url.clone();
    let calls = || state.lock().unwrap().seen.len();
    let answer_with = |status: u16, body: &str| {
        let mut s = state.lock().unwrap();
        s.status = status;
        s.body = body.into();
    };
    // What the app's released code makes of an answer.
    let read = |status: u16, body: &Value| failure(status, &body.to_string());
    let change = |c: tenkts_server::ClarifierChange| {
        server.auth.update_clarifier("jev", &c).unwrap();
    };
    let switch = |on: bool| {
        change(tenkts_server::ClarifierChange {
            enabled: Some(on),
            ..Default::default()
        })
    };

    // No session.
    assert_eq!(ask_jev(&url, "wrong", jev_body()).await.0, 401);

    // A login switched off refuses the very next call, before TypeSafe.
    switch(false);
    let (status, _, body) = ask_jev(&url, &ann, jev_body()).await;
    assert_eq!(status, 403);
    assert!(body["detail"].is_string(), "{body}");
    switch(true);
    assert_eq!(ask_jev(&url, &ann, jev_body()).await.0, 200);
    assert_eq!(calls(), 1);

    // A body that is not the app's never leaves.
    let (status, _, body) = ask_jev(&url, &ann, json!({ "state": {}, "questions": {} })).await;
    assert_eq!(status, 400);
    assert!(matches!(read(status, &body), Failure::Rejected(_)));
    assert_eq!(calls(), 1);

    // What TypeSafe says of the request, or of being busy, comes through.
    answer_with(422, r#"{"detail":"bad question"}"#);
    let (status, _, body) = ask_jev(&url, &ann, jev_body()).await;
    assert_eq!((status, body), (422, json!({ "detail": "bad question" })));
    answer_with(429, r#"{"detail":"slow down"}"#);
    let (status, wait, _) = ask_jev(&url, &ann, jev_body()).await;
    assert_eq!((status, wait.as_deref()), (429, Some("7")));

    // A broken TypeSafe is a plain failure, never the person's account.
    answer_with(500, "oops");
    let (status, _, body) = ask_jev(&url, &ann, jev_body()).await;
    assert_eq!(status, 502);
    assert!(matches!(read(status, &body), Failure::Failed(_)));

    // The server's key refused: a plain failure for the app, and the login pauses.
    answer_with(401, r#"{"detail":"bad key"}"#);
    let (status, _, body) = ask_jev(&url, &ann, jev_body()).await;
    assert_eq!(status, 502);
    assert!(matches!(read(status, &body), Failure::Failed(_)));
    let before = calls();
    let (status, wait, body) = ask_jev(&url, &ann, jev_body()).await;
    assert_eq!(status, 529);
    assert!(wait.is_some());
    assert_eq!(read(status, &body), Failure::Busy);
    assert_eq!(calls(), before, "paused: TypeSafe is not asked");
    // A new key ends the pause.
    answer_with(0, "");
    change(tenkts_server::ClarifierChange {
        api_key: Some("ts-new-key".into()),
        ..Default::default()
    });
    assert_eq!(ask_jev(&url, &ann, jev_body()).await.0, 200);
    assert_eq!(
        state.lock().unwrap().seen.last().unwrap().0,
        "Bearer ts-new-key"
    );

    // Too slow.
    state.lock().unwrap().delay_ms = 4_000;
    let (status, _, body) = ask_jev(&url, &ann, jev_body()).await;
    assert_eq!(status, 504);
    assert!(matches!(read(status, &body), Failure::Failed(_)));
    state.lock().unwrap().delay_ms = 0;

    // A minute's limit.
    server
        .auth
        .set_clarifier_limit(PER_MINUTE_KEY, Some(1))
        .unwrap();
    let (status, wait, body) = ask_jev(&url, &ann, jev_body()).await;
    assert_eq!(status, 429, "{body}");
    let wait: u64 = wait.unwrap().parse().unwrap();
    assert!((1..=60).contains(&wait), "{wait}");
    assert_eq!(read(status, &body), Failure::Busy);
    server
        .auth
        .set_clarifier_limit(PER_MINUTE_KEY, Some(0))
        .unwrap();

    // A day's: every call that reached TypeSafe counts, answered or not (200, 422,
    // 429, 500, 401, 200, 504), and none it was spared.
    counted_today(&server, &ann, 7).await;
    server
        .auth
        .set_clarifier_limit(PER_DAY_KEY, Some(7))
        .unwrap();
    let (status, wait, _) = ask_jev(&url, &ann, jev_body()).await;
    assert_eq!(status, 429);
    assert!(wait.unwrap().parse::<u64>().unwrap() <= 86_400);
    server.auth.set_clarifier_limit(PER_DAY_KEY, None).unwrap();
    assert_eq!(ask_jev(&url, &ann, jev_body()).await.0, 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_an_administrator_manages_invite_codes_over_http() {
    let s = server_allowing("*").await;
    blocking(move || {
        // The first account administers; the second is an ordinary user.
        let (ann, bob) = (sign_in(&s.url, "ann").unwrap(), sign_in(&s.url, "bob").unwrap());
        let call = |t: &str, m: &str, p: &str, b: Option<Value>| group_call(&s.url, t, m, p, b);

        // Bob is refused everything, even a power user.
        for role in [tenkts_store::api::Role::User, tenkts_store::api::Role::PowerUser] {
            s.auth.set_role("bob@x.com", role).unwrap();
            assert_eq!(call(&bob, "GET", "/v1/admin/invites", None).0, 403);
            assert_eq!(call(&bob, "GET", "/v1/admin/invites/1", None).0, 403);
            assert_eq!(call(&bob, "POST", "/v1/admin/invites", Some(json!({"name": "x"}))).0, 403);
            assert_eq!(call(&bob, "POST", "/v1/admin/invites/1/revoke", None).0, 403);
            let code = json!({"code": "AAAA-BBBB-CCCC"});
            assert_eq!(call(&bob, "POST", "/v1/admin/invites/revoke-code", Some(code)).0, 403);
        }
        // Without a session: not signed in.
        assert_eq!(call("nonsense", "GET", "/v1/admin/invites", None).0, 401);

        // Ann makes a batch; its codes come back this once.
        let (st, made) = call(
            &ann,
            "POST",
            "/v1/admin/invites",
            Some(json!({"name": "Beta", "count": 3, "days": 7, "credit_usd": 12.5})),
        );
        assert_eq!(st, 200, "{made}");
        let codes: Vec<String> = made["codes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c.as_str().unwrap().to_string())
            .collect();
        assert_eq!(codes.len(), 3);
        assert_eq!(made["batch"]["credit"], "12.50");
        assert_eq!(made["batch"]["created_by"], "web:ann@x.com");
        let id = made["batch"]["id"].as_i64().unwrap();

        // Bad input is refused with the reason.
        let (st, _) = call(&ann, "POST", "/v1/admin/invites", Some(json!({"name": "B", "count": 0})));
        assert_eq!(st, 422);
        let (st, _) = call(&ann, "POST", "/v1/admin/invites", Some(json!({"name": "B", "credit_usd": -1})));
        assert_eq!(st, 422);
        let (st, _) = call(&ann, "POST", "/v1/admin/invites", Some(json!({"user": "nobody@y.org"})));
        assert_eq!(st, 404);

        // A code made over HTTP works like any other.
        let (_, cy) = s
            .auth
            .register_with_invite("cy@y.com", PASSWORD, "Cy", &codes[0])
            .unwrap();
        assert_eq!(cy.role, tenkts_store::api::Role::PowerUser);

        // The list and the batch show the use, never a code.
        let (st, list) = call(&ann, "GET", "/v1/admin/invites", None);
        assert_eq!(st, 200);
        assert_eq!(list["batches"][0]["used"], 1);
        assert_eq!(list["batches"][0]["codes"], 3);
        let (st, one) = call(&ann, "GET", &format!("/v1/admin/invites/{id}"), None);
        assert_eq!(st, 200);
        assert_eq!(one["codes"][0]["used_by"], "cy@y.com");
        assert_eq!(one["codes"][0]["ends"], codes[0].replace('-', "")[8..]);
        assert!(!one.to_string().contains(&codes[1]), "{one}");
        assert_eq!(call(&ann, "GET", "/v1/admin/invites/999", None).0, 404);

        // One code withdrawn, then the batch.
        let (st, r) = call(&ann, "POST", "/v1/admin/invites/revoke-code", Some(json!({"code": codes[1]})));
        assert_eq!(st, 200, "{r}");
        assert_eq!(r["batch"], "Beta");
        let (st, r) = call(&ann, "POST", "/v1/admin/invites/revoke-code", Some(json!({"code": codes[0]})));
        assert_eq!(st, 422, "a used code cannot be withdrawn: {r}");
        let (st, r) = call(&ann, "POST", &format!("/v1/admin/invites/{id}/revoke"), None);
        assert_eq!(st, 200);
        assert_eq!(r["unused"], 1);
        assert!(s
            .auth
            .register_with_invite("di@y.com", PASSWORD, "Di", &codes[2])
            .is_err());
        assert_eq!(call(&ann, "POST", "/v1/admin/invites/999/revoke", None).0, 404);

        // A batch for an account, named after it; the list for that account has only it.
        let (st, mine) = call(&ann, "POST", "/v1/admin/invites", Some(json!({"user": "Cy@Y.com", "count": 2})));
        assert_eq!(st, 200, "{mine}");
        assert_eq!(mine["batch"]["owner"], "cy@y.com");
        assert_eq!(mine["batch"]["credit"], "100.00");
        let (_, list) = call(&ann, "GET", "/v1/admin/invites?user=CY@y.com", None);
        assert_eq!(list["batches"].as_array().unwrap().len(), 1);

        // No longer an administrator: refused at the next request.
        s.auth.set_role("ann@x.com", tenkts_store::api::Role::PowerUser).unwrap();
        assert_eq!(call(&ann, "GET", "/v1/admin/invites", None).0, 403);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_desktop_client_manages_invite_codes_as_an_administrator_only() {
    let s = server_allowing("*").await;
    blocking(move || {
        let ann = ApiStore::open(&s.url, Some(&sign_in(&s.url, "ann").unwrap())).unwrap();
        let bob = ApiStore::open(&s.url, Some(&sign_in(&s.url, "bob").unwrap())).unwrap();
        let refused = bob.invites_list(None).unwrap_err().to_string();
        assert_eq!(refused, "Only an administrator can manage invite codes.");
        assert!(bob.invites_create(&json!({"name": "x"})).is_err());

        let made = ann
            .invites_create(&json!({"name": "Beta", "count": 2, "days": 30, "credit_usd": "5"}))
            .unwrap();
        assert_eq!(made["codes"].as_array().unwrap().len(), 2);
        assert_eq!(made["batch"]["credit"], "5.00");
        let id = made["batch"]["id"].as_i64().unwrap();
        assert_eq!(ann.invites_list(None).unwrap()["batches"][0]["id"], id);
        assert_eq!(ann.invites_list(Some(" ")).unwrap()["batches"].as_array().unwrap().len(), 1);
        assert_eq!(ann.invites_show(id).unwrap()["codes"].as_array().unwrap().len(), 2);
        assert_eq!(ann.invites_show(999).unwrap_err().to_string(), "no invite batch 999");
        let bad = ann.invites_create(&json!({"name": "B", "count": 0})).unwrap_err();
        assert_eq!(bad.to_string(), "a batch has 1 to 1000 codes");
        let code = made["codes"][0].as_str().unwrap();
        assert_eq!(ann.invites_revoke_code(code).unwrap()["batch"], "Beta");
        assert_eq!(ann.invites_revoke(id).unwrap()["unused"], 1);
    })
    .await;
}
