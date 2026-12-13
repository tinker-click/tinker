//! Credit bought in the mobile apps (`docs/MOBILE-CREDIT-DESIGN.md`), against the real
//! server over a socket, with stand-ins for the App Store Server API and Google Play's
//! Developer API: each purchase is checked with the store, credited once, and taken back
//! once when the store refunds it.

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use base64::Engine as _;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tenkts_server::{
    auth::store_billing::{Store, StoreApi, StoreSetting},
    Allow, Auth, Libraries, Profile,
};

const B64URL: base64::engine::GeneralPurpose = base64::engine::general_purpose::URL_SAFE_NO_PAD;
const BUNDLE: &str = "com.gepsoft.tinker";

/// A service account key made for these tests only (openssl genpkey, RSA 2048).
const TEST_RSA: &str = "-----BEGIN PRIVATE KEY-----
MIIEvgIBADANBgkqhkiG9w0BAQEFAASCBKgwggSkAgEAAoIBAQCilnH+3/dm5953
nYH1nMBLmSloVWzO5xhHw71JPVh5BPRNuR/amJxEIDSLgk9R32lHs81ym84oTCp6
3vsdlPRPMJphr42EfPEMt7BYiTS/Dr56Jw7mAYnjcNk34hxQmU4QQIfhU3CLq/CV
w60aKrpXjGsmT8dnRCJOMmudrd6i5MVpC+yMM8V9z1LhFqWcaTGaC6DPR9EFDzXq
z+TH8UeDNd1LYb0MhhFjnb2wdieo6cAwh+5bFFTuvTN6J837yh5ypr+PDkLPRWBD
EOamDqrNdMqrCRgNb0b4+kIaPWfKb1bbTaBw5pPKIL5LscxsBNLVovCjPwPeu0eM
8th+rOlvAgMBAAECggEAH5juWZKsMY8RYJy3M4T9qBOBhRnI9iLaSKQlRrUJ2ycX
1X0LUD/FasX5gD1YbfhlrP4oCMR32cQHo25vTg3zNuqiriZgceWYMRkHyAUOP609
Xl712cRlyFJXnLEwQIeysJzh62v8XOCS9oAbRZEVOst6zWzGu2513k2VNYUjVfOh
NFIq3Y0YpPi8VkgpGIm/c8sEcwqh3BPSMYb0nQvPvsAznHT/A3i9Omecit+aOmgA
obxzDA36CxWFwT4z98TiKJSNqpwlDjanHcNSF/TISrPHFd5H7NaAeieGwhF/9oZJ
Ghm6a8CFJvoDNp4QPtJbBYnP1hlOfL4IMZ7wKl8knQKBgQDgS9G6vlMfC82Liqzq
qGE5TyHUx0ZGDBHIcDVgzLgbMgBnLuG63tpyiRp0JDqJdoLeo30x8Ob1Rw3r93mZ
fNxElaJ3Q5YfqRexmq6e4IdwhPoz6ZJpxxCOMYmtvk66oEEhLS6FKVye3LgUExpi
VzeC1p49U5DgAE9xtWGhd2pqbQKBgQC5kbKbsfW1825xCgEF9h1WCXBmYDOxkeUX
bM/q7AeKg2YdkaOV6XT5tiAi78Dyhmn+6W27P7dTeS7D14rV21xSDOFDhJD6Ky3Y
sq+v7suhzpfCAeLH+uMSc2cdRDMOFcjLRkowmwtZv2MiOUoVX5Im8dOE2kE89lwO
7qYsVtF5ywKBgQDPH1S6NNz/M2AI9vM88mZtjJR6L9bGAok9Zdj03bc5bdAPeKx8
aySgVdk23OmtXOH3BFQtFP/CCm5hs7L3uOSS9PcFWUU9UWGO4X9VOZP4pOODorJQ
ucGg/T/dUHrVPf1GzLlDwHFGRh46c3WO0GlzigqwKQYExGSYZV2VxHdhdQKBgEyJ
6qhLK3Rjtn7LSIbD72+oLwMa1Nd9vIb/63YS6j1YWwsBIf7YLtY8J18hkmy1wgxR
DWB5NE0qo35Fbc8tThPNmi/2ArIckylY8hvXm4fepTtw+a/QLE5U6QfqNECv/YTS
NhF8MZ9P0DyycnsEU0za24plVxkk5+2Ew2dwW7AnAoGBAKVyzo5Naj9e9m1Q4iWs
j+pgoIlSe1vQNTUqSHb3xJDdaek2ikktt23ZtlaaAvDtxd80gB2IGrFh1gGRGOjS
/JLSVqHg0oWzHBvzYMCI0qplWllZUSJ+AWCTQn36ypOxfy1UOmtkkTMWAAqpgW1y
lhRDxpDKcYj47V+Vsi+5B449
-----END PRIVATE KEY-----
";

async fn spawn(router: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    format!("http://{addr}")
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(f).await.unwrap()
}

struct Server {
    url: String,
    auth: Arc<Auth>,
    http: reqwest::Client,
}

async fn server() -> Server {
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
    // The first account administers; make it now, so ann and bob are ordinary users.
    let s = Server {
        url,
        auth,
        http: reqwest::Client::new(),
    };
    s.sign_in("admin").await;
    s
}

impl Server {
    /// A session for `<name>@x.com`, as if they had signed in with Google.
    async fn sign_in(&self, name: &str) -> String {
        let auth = self.auth.clone();
        let name = name.to_string();
        blocking(move || {
            auth.session_for(&Profile {
                provider: "google".into(),
                subject: format!("sub-{name}"),
                email: Some(format!("{name}@x.com")),
                email_verified: true,
                name: name.clone(),
                login: None,
            })
            .unwrap()
            .0
        })
        .await
    }

    async fn summary(&self, token: &str) -> Value {
        let r = self
            .http
            .get(format!("{}/v1/billing", self.url))
            .bearer_auth(token)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        r.json().await.unwrap()
    }

    /// Post to a route as `token`: the status, and the body as JSON (or as text in `"text"`).
    async fn post(&self, token: &str, path: &str, body: Value) -> (u16, Value) {
        let r = self
            .http
            .post(format!("{}{path}", self.url))
            .bearer_auth(token)
            .json(&body)
            .send()
            .await
            .unwrap();
        let status = r.status().as_u16();
        let text = r.text().await.unwrap();
        let v = serde_json::from_str(&text).unwrap_or_else(|_| json!({ "text": text }));
        (status, v)
    }

    async fn bought(&self, token: &str) -> i64 {
        self.summary(token).await["balance_micros"]
            .as_i64()
            .unwrap()
    }

    async fn with_auth<T: Send + 'static>(&self, f: impl FnOnce(&Auth) -> T + Send + 'static) -> T {
        let auth = self.auth.clone();
        blocking(move || f(&auth)).await
    }
}

fn jws(payload: &Value) -> String {
    format!("e30.{}.sig", B64URL.encode(payload.to_string()))
}

// ------------------------------------------------------------ a pretend Apple

#[derive(Clone, Default)]
struct FakeApple {
    /// The transactions this environment has, by id.
    known: Arc<Mutex<HashMap<String, Value>>>,
    public: Option<p256::ecdsa::VerifyingKey>,
    asked: Arc<Mutex<Vec<String>>>,
}

/// `GET /inApps/v1/transactions/{id}`: only with a bearer JWT our key signed for this app.
async fn apple_transaction(
    State(fake): State<FakeApple>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    use p256::ecdsa::{signature::Verifier, Signature};
    let bearer = headers["authorization"].to_str().unwrap();
    let jwt = bearer.strip_prefix("Bearer ").unwrap();
    let (input, sig) = jwt.rsplit_once('.').unwrap();
    let sig = Signature::from_slice(&B64URL.decode(sig).unwrap()).unwrap();
    let part = |n: usize| -> Value {
        serde_json::from_slice(&B64URL.decode(input.split('.').nth(n).unwrap()).unwrap()).unwrap()
    };
    let (header, claims) = (part(0), part(1));
    let signed = fake.public.unwrap().verify(input.as_bytes(), &sig).is_ok();
    if !signed
        || header["alg"] != "ES256"
        || header["kid"] != "KEY1"
        || claims["iss"] != "issuer-1"
        || claims["aud"] != "appstoreconnect-v1"
        || claims["bid"] != BUNDLE
        || claims["exp"].as_i64().unwrap() - claims["iat"].as_i64().unwrap() > 3600
    {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    fake.asked.lock().unwrap().push(id.clone());
    match fake.known.lock().unwrap().get(&id) {
        Some(t) => Json(json!({ "signedTransactionInfo": jws(t) })).into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({ "errorCode": 4040010, "errorMessage": "Transaction id not found." })),
        )
            .into_response(),
    }
}

async fn fake_apple(fake: FakeApple) -> String {
    spawn(
        Router::new()
            .route("/inApps/v1/transactions/{id}", get(apple_transaction))
            .with_state(fake),
    )
    .await
}

fn apple_txn(id: &str, product: &str, account: &str) -> Value {
    json!({
        "transactionId": id,
        "originalTransactionId": id,
        "bundleId": BUNDLE,
        "productId": product,
        "type": "Consumable",
        "appAccountToken": account,
        "price": 11990,
        "currency": "USD",
        "environment": "Sandbox",
    })
}

/// A server selling `tinker.credit.10` through the App Store, set to production, whose
/// purchases are all in Apple's sandbox (as App Review's are): production answers 404.
async fn apple_server() -> (Server, FakeApple, FakeApple) {
    use p256::pkcs8::{EncodePrivateKey, LineEnding};
    let signing = p256::ecdsa::SigningKey::from_bytes(&[9u8; 32].into()).unwrap();
    let pem = signing.to_pkcs8_pem(LineEnding::LF).unwrap().to_string();
    let sandbox = FakeApple {
        public: Some(*signing.verifying_key()),
        ..Default::default()
    };
    let production = FakeApple {
        public: Some(*signing.verifying_key()),
        ..Default::default()
    };
    let (sandbox_url, production_url) = (
        fake_apple(sandbox.clone()).await,
        fake_apple(production.clone()).await,
    );
    let s = server().await;
    s.with_auth(move |auth| {
        for (setting, value) in [
            (StoreSetting::AppleIssuerId, "issuer-1"),
            (StoreSetting::AppleKeyId, "KEY1"),
            (StoreSetting::ApplePrivateKey, pem.as_str()),
            (StoreSetting::AppleBundleId, BUNDLE),
            (StoreSetting::AppleEnvironment, "production"),
        ] {
            auth.set_store_setting(setting, value).unwrap();
        }
        auth.set_store_api_base(StoreApi::AppleProduction, &production_url)
            .unwrap();
        auth.set_store_api_base(StoreApi::AppleSandbox, &sandbox_url)
            .unwrap();
        auth.set_store_pack(Store::Apple, "tinker.credit.10", "$10", 10_000_000)
            .unwrap();
    })
    .await;
    (s, sandbox, production)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_billing_summary_says_which_stores_sell_and_gives_the_account_token() {
    let s = server().await;
    let ann = s.sign_in("ann").await;
    let v = s.summary(&ann).await;
    assert_eq!(
        v["stores"],
        json!({ "apple": { "ready": false, "packs": [] }, "google": { "ready": false, "packs": [] } })
    );
    let token = v["store_account"].as_str().unwrap().to_string();
    assert!(uuid::Uuid::parse_str(&token).is_ok(), "{token}");
    assert_eq!(token, token.to_lowercase());
    assert_eq!(
        s.summary(&ann).await["store_account"],
        json!(token),
        "one per account"
    );
    let bob = s.sign_in("bob").await;
    assert_ne!(s.summary(&bob).await["store_account"], json!(token));

    // A pack alone is not enough: the store must be set up too, and the other way round.
    s.with_auth(|auth| {
        auth.set_store_pack(Store::Google, "tinker.credit.20", "$20", 20_000_000)
            .unwrap();
        auth.set_store_pack(Store::Google, "tinker.credit.10", "$10", 10_000_000)
            .unwrap();
    })
    .await;
    let v = s.summary(&ann).await;
    assert_eq!(v["stores"]["google"]["ready"], json!(false));
    assert_eq!(
        v["stores"]["google"]["packs"],
        json!([
            { "product_id": "tinker.credit.20", "name": "$20", "credit": "$20.00" },
            { "product_id": "tinker.credit.10", "name": "$10", "credit": "$10.00" },
        ]),
        "in the order they were put on sale"
    );

    // Nothing set up: the purchase routes say so, and the app leaves the purchase for later.
    let (status, _) = s
        .post(&ann, "/v1/billing/apple", json!({ "transaction_id": "1" }))
        .await;
    assert_eq!(status, 503);
    let (status, _) = s
        .post(
            &ann,
            "/v1/billing/google",
            json!({ "product_id": "tinker.credit.10", "purchase_token": "t" }),
        )
        .await;
    assert_eq!(status, 503);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_app_store_purchase_is_credited_once_and_taken_back_once_when_refunded() {
    let (s, sandbox, production) = apple_server().await;
    let ann = s.sign_in("ann").await;
    let bob = s.sign_in("bob").await;
    let v = s.summary(&ann).await;
    assert_eq!(
        v["stores"]["apple"],
        json!({ "ready": true, "packs": [{ "product_id": "tinker.credit.10", "name": "$10", "credit": "$10.00" }] })
    );
    let ann_account = v["store_account"].as_str().unwrap().to_string();
    let before = v["balance_micros"].as_i64().unwrap();
    {
        let mut known = sandbox.known.lock().unwrap();
        known.insert(
            "1001".into(),
            apple_txn("1001", "tinker.credit.10", &ann_account),
        );
        // Bought in the app signed in as someone else.
        known.insert(
            "1002".into(),
            apple_txn(
                "1002",
                "tinker.credit.10",
                "00000000-0000-4000-8000-000000000000",
            ),
        );
        let mut refunded = apple_txn("1003", "tinker.credit.10", &ann_account);
        refunded["revocationDate"] = json!(1_700_000_000_000i64);
        known.insert("1003".into(), refunded);
        known.insert(
            "1004".into(),
            apple_txn("1004", "tinker.credit.999", &ann_account),
        );
        let mut other_app = apple_txn("1005", "tinker.credit.10", &ann_account);
        other_app["bundleId"] = json!("com.someone.else");
        known.insert("1005".into(), other_app);
    }

    let (status, v) = s
        .post(
            &ann,
            "/v1/billing/apple",
            json!({ "transaction_id": "1001" }),
        )
        .await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["added"], json!("$10.00"));
    assert_eq!(v["balance_micros"].as_i64().unwrap(), before + 10_000_000);
    assert_eq!(
        v["stores"]["apple"]["ready"],
        json!(true),
        "the whole summary"
    );
    assert_eq!(
        *production.asked.lock().unwrap(),
        ["1001"],
        "production first, then the sandbox"
    );

    // The app sends it again (it crashed before finish()): nothing more.
    let (status, v) = s
        .post(
            &ann,
            "/v1/billing/apple",
            json!({ "transaction_id": "1001" }),
        )
        .await;
    assert_eq!((status, v["added"].clone()), (200, json!("$0.00")));
    assert_eq!(s.bought(&ann).await, before + 10_000_000);

    // Someone else sends ann's transaction id.
    let (status, v) = s
        .post(
            &bob,
            "/v1/billing/apple",
            json!({ "transaction_id": "1001" }),
        )
        .await;
    assert_eq!(status, 409, "{v}");
    for (id, why) in [
        ("1002", "not made for this Tinker account"),
        ("1003", "refunded"),
        ("1004", "does not sell"),
        ("1005", "another app"),
        ("9999", "does not know"),
    ] {
        let (status, v) = s
            .post(&ann, "/v1/billing/apple", json!({ "transaction_id": id }))
            .await;
        assert_eq!(status, 402, "{id}: {v}");
        assert!(v["text"].as_str().unwrap().contains(why), "{id}: {v}");
    }
    assert_eq!(s.bought(&ann).await, before + 10_000_000);
    let p = s
        .with_auth(|auth| auth.purchases(Some("ann@x.com")).unwrap())
        .await;
    assert_eq!(p.len(), 1);
    assert_eq!(
        (
            p[0].transaction_id.as_str(),
            p[0].kind.as_str(),
            p[0].item.as_str()
        ),
        ("apple:1001", "store", "tinker.credit.10")
    );
    assert_eq!(
        (p[0].amount.as_str(), p[0].currency.as_str()),
        ("11990", "USD")
    );

    // A refund notice is believed only when Apple itself shows the transaction revoked.
    let notice = |kind: &str, id: &str| {
        json!({ "signedPayload": jws(&json!({
            "notificationType": kind,
            "data": { "bundleId": BUNDLE, "signedTransactionInfo": jws(&json!({ "transactionId": id })) },
        })) })
    };
    let (status, _) = s
        .post("", "/v1/apple/notifications", notice("REFUND", "1001"))
        .await;
    assert_eq!(status, 200);
    assert_eq!(
        s.bought(&ann).await,
        before + 10_000_000,
        "not revoked at Apple"
    );
    sandbox.known.lock().unwrap().get_mut("1001").unwrap()["revocationDate"] =
        json!(1_800_000_000_000i64);
    for _ in 0..2 {
        let (status, _) = s
            .post("", "/v1/apple/notifications", notice("REFUND", "1001"))
            .await;
        assert_eq!(status, 200);
        assert_eq!(s.bought(&ann).await, before, "taken back once");
    }
    let p = s
        .with_auth(|auth| auth.purchases(Some("ann@x.com")).unwrap())
        .await;
    assert_eq!(p[0].status, "refunded");
    // Whatever comes, Apple gets 200 and does not send it again.
    for body in [
        notice("REFUND_REVERSED", "1001"),
        notice("CONSUMPTION_REQUEST", "1001"),
        json!({ "nonsense": true }),
    ] {
        let (status, _) = s.post("", "/v1/apple/notifications", body).await;
        assert_eq!(status, 200);
    }
    assert_eq!(s.bought(&ann).await, before);
}

// ------------------------------------------------------------ a pretend Google

#[derive(Clone, Default)]
struct FakeGoogle {
    /// Purchases by token.
    purchases: Arc<Mutex<HashMap<String, Value>>>,
    voided: Arc<Mutex<Vec<Value>>>,
    consumed: Arc<Mutex<Vec<String>>>,
    tokens_given: Arc<Mutex<usize>>,
}

const ACCESS: &str = "Bearer ya29.test-access";

async fn google_token(State(fake): State<FakeGoogle>, body: String) -> Response {
    use ring::signature::KeyPair;
    let form: HashMap<String, String> = body
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .map(|(k, v)| (k.to_string(), v.replace("%3A", ":")))
        .collect();
    let jwt = &form["assertion"];
    let (input, sig) = jwt.rsplit_once('.').unwrap();
    let der: String = TEST_RSA
        .lines()
        .filter(|l| !l.starts_with("-----"))
        .collect();
    let der = base64::engine::general_purpose::STANDARD
        .decode(der)
        .unwrap();
    let key = ring::signature::RsaKeyPair::from_pkcs8(&der).unwrap();
    let public = ring::signature::UnparsedPublicKey::new(
        &ring::signature::RSA_PKCS1_2048_8192_SHA256,
        key.public_key().as_ref().to_vec(),
    );
    let claims: Value =
        serde_json::from_slice(&B64URL.decode(input.split('.').nth(1).unwrap()).unwrap()).unwrap();
    if form["grant_type"] != "urn:ietf:params:oauth:grant-type:jwt-bearer"
        || public
            .verify(input.as_bytes(), &B64URL.decode(sig).unwrap())
            .is_err()
        || claims["iss"] != "play@tinker-test.iam.gserviceaccount.com"
        || claims["scope"] != "https://www.googleapis.com/auth/androidpublisher"
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "invalid_grant" })),
        )
            .into_response();
    }
    *fake.tokens_given.lock().unwrap() += 1;
    Json(json!({ "access_token": "ya29.test-access", "expires_in": 3599, "token_type": "Bearer" }))
        .into_response()
}

fn signed_in(headers: &HeaderMap) -> bool {
    headers.get("authorization").and_then(|v| v.to_str().ok()) == Some(ACCESS)
}

async fn google_purchase(
    State(fake): State<FakeGoogle>,
    Path((package, product, token)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> Response {
    if !signed_in(&headers) || package != BUNDLE {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    match fake.purchases.lock().unwrap().get(&token) {
        Some(p) if p["productId"] == product => Json(p.clone()).into_response(),
        _ => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": { "message": "The purchase token is invalid." } })),
        )
            .into_response(),
    }
}

async fn google_consume(
    State(fake): State<FakeGoogle>,
    Path((package, _product, token)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> Response {
    let Some(token) = token.strip_suffix(":consume") else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !signed_in(&headers) || package != BUNDLE {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    fake.consumed.lock().unwrap().push(token.to_string());
    if let Some(p) = fake.purchases.lock().unwrap().get_mut(token) {
        p["consumptionState"] = json!(1);
    }
    StatusCode::NO_CONTENT.into_response()
}

async fn google_voided(
    State(fake): State<FakeGoogle>,
    Path(package): Path<String>,
    headers: HeaderMap,
) -> Response {
    if !signed_in(&headers) || package != BUNDLE {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    Json(json!({ "voidedPurchases": *fake.voided.lock().unwrap() })).into_response()
}

async fn fake_google(fake: FakeGoogle) -> String {
    let tokens =
        "/androidpublisher/v3/applications/{package}/purchases/products/{product}/tokens/{token}";
    spawn(
        Router::new()
            .route("/token", post(google_token))
            .route(tokens, get(google_purchase).post(google_consume))
            .route(
                "/androidpublisher/v3/applications/{package}/purchases/voidedpurchases",
                get(google_voided),
            )
            .with_state(fake),
    )
    .await
}

fn google_purchase_of(order: &str, product: &str, account: &str, state: i64) -> Value {
    json!({
        "kind": "androidpublisher#productPurchase",
        "purchaseTimeMillis": "1763900000000",
        "purchaseState": state,
        "consumptionState": 0,
        "orderId": order,
        "purchaseType": 0,
        "acknowledgementState": 0,
        "productId": product,
        "obfuscatedExternalAccountId": account,
        "regionCode": "US",
    })
}

const NOTIFY: &str = "notify-secret-0123456789";

#[tokio::test(flavor = "multi_thread")]
async fn a_google_play_purchase_is_credited_consumed_and_voided_once() {
    let fake = FakeGoogle::default();
    let google = fake_google(fake.clone()).await;
    let s = server().await;
    let service_account = json!({
        "type": "service_account",
        "project_id": "tinker-test",
        "private_key_id": "k1",
        "private_key": TEST_RSA,
        "client_email": "play@tinker-test.iam.gserviceaccount.com",
        "token_uri": "https://oauth2.googleapis.com/token",
    })
    .to_string();
    let g = google.clone();
    s.with_auth(move |auth| {
        auth.set_store_setting(StoreSetting::GooglePackageName, BUNDLE)
            .unwrap();
        auth.set_store_setting(StoreSetting::GoogleServiceAccount, &service_account)
            .unwrap();
        auth.set_store_setting(StoreSetting::GoogleNotifySecret, NOTIFY)
            .unwrap();
        auth.set_store_api_base(StoreApi::Google, &g).unwrap();
        auth.set_store_api_base(StoreApi::GoogleToken, &format!("{g}/token"))
            .unwrap();
        auth.set_store_pack(Store::Google, "tinker.credit.10", "$10", 10_000_000)
            .unwrap();
        // The service account is shown by its address, never its key.
        let shown = auth.store_settings_shown(Store::Google).unwrap();
        assert_eq!(
            shown[1].value,
            "(set: play@tinker-test.iam.gserviceaccount.com)"
        );
    })
    .await;
    let ann = s.sign_in("ann").await;
    let bob = s.sign_in("bob").await;
    let v = s.summary(&ann).await;
    assert_eq!(v["stores"]["google"]["ready"], json!(true));
    assert_eq!(v["stores"]["apple"]["ready"], json!(false));
    let ann_account = v["store_account"].as_str().unwrap().to_string();
    let before = v["balance_micros"].as_i64().unwrap();
    {
        let mut p = fake.purchases.lock().unwrap();
        p.insert(
            "tok-pending".into(),
            google_purchase_of("GPA.1-pending", "tinker.credit.10", &ann_account, 2),
        );
        p.insert(
            "tok-1".into(),
            google_purchase_of("GPA.1", "tinker.credit.10", &ann_account, 0),
        );
        p.insert(
            "tok-elsewhere".into(),
            google_purchase_of("GPA.2", "tinker.credit.10", "someone-else", 0),
        );
        // A purchase Google sends no order id for: kept by its token's SHA-256.
        p.insert(
            "tok-no-order".into(),
            google_purchase_of("", "tinker.credit.10", &ann_account, 0),
        );
    }
    let buy = |token: &str| json!({ "product_id": "tinker.credit.10", "purchase_token": token });

    let (status, v) = s.post(&ann, "/v1/billing/google", buy("tok-pending")).await;
    assert_eq!((status, v), (202, json!({ "pending": true })));
    assert!(
        fake.consumed.lock().unwrap().is_empty(),
        "a pending one is not consumed"
    );

    let (status, v) = s.post(&ann, "/v1/billing/google", buy("tok-1")).await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["added"], json!("$10.00"));
    assert_eq!(v["balance_micros"].as_i64().unwrap(), before + 10_000_000);
    assert_eq!(*fake.consumed.lock().unwrap(), ["tok-1"]);

    // Sent again after consuming failed (here, Google forgot it was consumed): consumed again.
    fake.purchases.lock().unwrap().get_mut("tok-1").unwrap()["consumptionState"] = json!(0);
    let (status, v) = s.post(&ann, "/v1/billing/google", buy("tok-1")).await;
    assert_eq!((status, v["added"].clone()), (200, json!("$0.00")));
    assert_eq!(*fake.consumed.lock().unwrap(), ["tok-1", "tok-1"]);

    let (status, _) = s.post(&bob, "/v1/billing/google", buy("tok-1")).await;
    assert_eq!(status, 409);
    let (status, v) = s
        .post(&ann, "/v1/billing/google", buy("tok-elsewhere"))
        .await;
    assert_eq!(status, 402, "{v}");
    let (status, _) = s.post(&ann, "/v1/billing/google", buy("tok-made-up")).await;
    assert_eq!(status, 402);
    assert_eq!(
        fake.consumed.lock().unwrap().len(),
        2,
        "only what was credited is consumed"
    );
    let (status, v) = s
        .post(&ann, "/v1/billing/google", buy("tok-no-order"))
        .await;
    assert_eq!((status, v["added"].clone()), (200, json!("$10.00")));
    assert_eq!(s.bought(&ann).await, before + 20_000_000);
    assert_eq!(
        *fake.tokens_given.lock().unwrap(),
        1,
        "the access token is kept"
    );
    let ids: Vec<String> = s
        .with_auth(|auth| auth.purchases(Some("ann@x.com")).unwrap())
        .await
        .into_iter()
        .map(|p| p.transaction_id)
        .collect();
    assert!(ids.contains(&"google:GPA.1".to_string()), "{ids:?}");
    assert!(
        ids.iter()
            .any(|id| id.starts_with("google:") && id.len() == "google:".len() + 64),
        "{ids:?}"
    );

    // Refunds: Google lists the voids; a push only wakes the sweep, and needs the secret.
    fake.voided.lock().unwrap().extend([
        json!({ "purchaseToken": "tok-1", "orderId": "GPA.1", "voidedTimeMillis": "1763990000000",
                "voidedSource": 0, "voidedReason": 1, "kind": "androidpublisher#voidedPurchase" }),
        json!({ "purchaseToken": "tok-no-order", "voidedTimeMillis": "1763990000000" }),
        json!({ "purchaseToken": "tok-not-ours", "orderId": "GPA.99" }),
    ]);
    let push = json!({
        "message": {
            "data": base64::engine::general_purpose::STANDARD.encode(json!({
                "version": "1.0",
                "packageName": BUNDLE,
                "voidedPurchaseNotification": { "purchaseToken": "tok-1", "orderId": "GPA.1", "productType": 2, "refundType": 1 },
            }).to_string()),
            "messageId": "1",
        },
        "subscription": "projects/tinker-test/subscriptions/play",
    });
    let (status, _) = s
        .post(
            "",
            "/v1/google/notifications?k=wrong-secret-0123456",
            push.clone(),
        )
        .await;
    assert_eq!(status, 403);
    assert_eq!(s.bought(&ann).await, before + 20_000_000);
    for _ in 0..2 {
        let (status, _) = s
            .post(
                "",
                &format!("/v1/google/notifications?k={NOTIFY}"),
                push.clone(),
            )
            .await;
        assert_eq!(status, 200);
        assert_eq!(s.bought(&ann).await, before, "both taken back, once");
    }
    // The hourly sweep finds nothing more to take back.
    assert_eq!(
        tenkts_server::google_sweep(s.auth.clone()).await.unwrap(),
        0
    );
    assert_eq!(s.bought(&ann).await, before);
    let statuses: Vec<String> = s
        .with_auth(|auth| auth.purchases(Some("ann@x.com")).unwrap())
        .await
        .into_iter()
        .map(|p| p.status)
        .collect();
    assert_eq!(statuses, ["refunded", "refunded"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_guest_cannot_buy_credit_in_the_apps() {
    let (s, _sandbox, _) = apple_server().await;
    let guest = s.sign_in("gus").await;
    s.with_auth(|auth| {
        auth.set_role("gus@x.com", tenkts_store::api::Role::Guest)
            .unwrap()
    })
    .await;
    let v = s.summary(&guest).await;
    assert_eq!(v["stores"]["apple"]["ready"], json!(false));
    let (status, v) = s
        .post(
            &guest,
            "/v1/billing/apple",
            json!({ "transaction_id": "1" }),
        )
        .await;
    assert_eq!(status, 403, "{v}");
}
