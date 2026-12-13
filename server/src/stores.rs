//! The App Store and Google Play, for credit bought in the mobile apps
//! (`docs/MOBILE-CREDIT-DESIGN.md`): the few API calls the server makes to check a
//! purchase and to hear of refunds. Neither store has a Rust SDK; this talks to their
//! REST APIs with `reqwest`, as `paddle` does. What was bought, and for whom, is kept by
//! `auth::store_billing`.

use base64::Engine as _;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
    time::Duration,
};

const B64URL: base64::engine::GeneralPurpose = base64::engine::general_purpose::URL_SAFE_NO_PAD;

/// Apple's App Store Server API, live purchases.
pub const APPLE_PRODUCTION: &str = "https://api.storekit.itunes.apple.com";
/// Apple's App Store Server API, sandbox purchases (testers, and App Review).
pub const APPLE_SANDBOX: &str = "https://api.storekit-sandbox.itunes.apple.com";
/// Google Play's Developer API.
pub const GOOGLE_API: &str = "https://androidpublisher.googleapis.com";
/// Where a Google service account trades its signed JWT for an access token.
pub const GOOGLE_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const GOOGLE_SCOPE: &str = "https://www.googleapis.com/auth/androidpublisher";

fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .build()
        .expect("the HTTP client")
}

/// The payload of a JWS (`header.payload.signature`), unchecked. Used only for what came
/// straight from the store over TLS, in answer to a request signed with our key, or
/// (a notification) to learn which transaction to ask the store about.
pub fn jws_payload(jws: &str) -> Option<Value> {
    let part = jws.split('.').nth(1)?;
    let bytes = B64URL.decode(part.trim_end_matches('=')).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Percent-encode one part of a path or a query value.
fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// What a store said about a purchase.
#[derive(Debug)]
pub enum Lookup {
    /// The purchase, and the environment it was found in.
    Found(Value, &'static str),
    /// The store does not know it: a made-up id or token.
    Unknown,
}

// ------------------------------------------------------------ Apple

/// The App Store Server API, signed in with an In-App Purchase key from App Store Connect.
pub struct Apple {
    issuer_id: String,
    key_id: String,
    bundle_id: String,
    key: p256::ecdsa::SigningKey,
    /// Try production first and the sandbox on a 404 (`production`), or only the sandbox.
    production: bool,
    production_base: String,
    sandbox_base: String,
    http: reqwest::Client,
}

/// Read a `.p8` key (`\n` written out as two characters works too).
pub fn apple_key(pem: &str) -> Result<p256::ecdsa::SigningKey, String> {
    use p256::pkcs8::DecodePrivateKey;
    p256::ecdsa::SigningKey::from_pkcs8_pem(&pem.trim().replace("\\n", "\n"))
        .map_err(|e| format!("not an In-App Purchase key (.p8): {e}"))
}

impl Apple {
    /// `production_base` / `sandbox_base`: empty for Apple's own addresses.
    pub fn new(
        issuer_id: &str,
        key_id: &str,
        pem: &str,
        bundle_id: &str,
        production: bool,
        production_base: &str,
        sandbox_base: &str,
    ) -> Result<Self, String> {
        let base = |b: &str, default: &str| {
            if b.is_empty() { default } else { b }
                .trim_end_matches('/')
                .to_string()
        };
        Ok(Self {
            issuer_id: issuer_id.into(),
            key_id: key_id.into(),
            bundle_id: bundle_id.into(),
            key: apple_key(pem)?,
            production,
            production_base: base(production_base, APPLE_PRODUCTION),
            sandbox_base: base(sandbox_base, APPLE_SANDBOX),
            http: http(),
        })
    }

    /// The bearer token for one request: an ES256 JWT, good for five minutes.
    fn token(&self) -> String {
        use p256::ecdsa::{signature::Signer, Signature};
        let header = json!({ "alg": "ES256", "kid": self.key_id, "typ": "JWT" });
        let now = unix_now();
        let claims = json!({
            "iss": self.issuer_id,
            "iat": now,
            "exp": now + 300,
            "aud": "appstoreconnect-v1",
            "bid": self.bundle_id,
        });
        let input = format!(
            "{}.{}",
            B64URL.encode(header.to_string()),
            B64URL.encode(claims.to_string())
        );
        let sig: Signature = self.key.sign(input.as_bytes());
        format!("{input}.{}", B64URL.encode(sig.to_bytes()))
    }

    /// A transaction as Apple has it (`GET /inApps/v1/transactions/{id}`): the payload of
    /// its `signedTransactionInfo`. Production is asked first and the sandbox on a 404,
    /// which is how App Review's purchases come in. `Err` when Apple cannot be reached
    /// or refuses our key.
    pub async fn transaction(&self, id: &str) -> Result<Lookup, String> {
        let mut places = Vec::new();
        if self.production {
            places.push((&self.production_base, "production"));
        }
        places.push((&self.sandbox_base, "sandbox"));
        for (base, environment) in places {
            let url = format!("{base}/inApps/v1/transactions/{}", enc(id));
            let reply = self
                .http
                .get(&url)
                .bearer_auth(self.token())
                .send()
                .await
                .map_err(|e| format!("the App Store did not answer: {e}"))?;
            let status = reply.status().as_u16();
            let body: Value = reply.json().await.unwrap_or(Value::Null);
            match status {
                200 => {
                    let info = body["signedTransactionInfo"].as_str().unwrap_or("");
                    let payload = jws_payload(info)
                        .ok_or("the App Store sent a transaction that cannot be read")?;
                    return Ok(Lookup::Found(payload, environment));
                }
                // 404: not in this environment. 400: not a transaction id at all.
                404 | 400 => continue,
                _ => {
                    return Err(format!(
                        "the App Store answered {status}: {}",
                        body["errorMessage"].as_str().unwrap_or("")
                    ))
                }
            }
        }
        Ok(Lookup::Unknown)
    }
}

// ------------------------------------------------------------ Google

/// A service account's JSON key, as Google Cloud gives it.
pub struct ServiceAccount {
    pub client_email: String,
    key: ring::signature::RsaKeyPair,
    /// The account's own `token_uri`; the default when it has none.
    pub token_uri: String,
}

impl ServiceAccount {
    pub fn parse(json_key: &str) -> Result<Self, String> {
        let v: Value = serde_json::from_str(json_key.trim())
            .map_err(|e| format!("not a service account's JSON key: {e}"))?;
        let email = v["client_email"].as_str().unwrap_or("");
        let pem = v["private_key"].as_str().unwrap_or("");
        if email.is_empty() || pem.is_empty() {
            return Err("a service account's JSON key has client_email and private_key".into());
        }
        let der: String = pem
            .replace("\\n", "\n")
            .lines()
            .filter(|l| !l.starts_with("-----"))
            .map(str::trim)
            .collect();
        let der = base64::engine::general_purpose::STANDARD
            .decode(der)
            .map_err(|_| "the service account's private_key is not PEM")?;
        let key = ring::signature::RsaKeyPair::from_pkcs8(&der)
            .map_err(|e| format!("the service account's private_key is not an RSA key: {e}"))?;
        Ok(Self {
            client_email: email.into(),
            key,
            token_uri: v["token_uri"]
                .as_str()
                .filter(|u| !u.is_empty())
                .unwrap_or(GOOGLE_TOKEN_URL)
                .into(),
        })
    }

    /// The JWT traded for an access token: RS256, for the Play Developer API, an hour.
    fn assertion(&self, audience: &str) -> Result<String, String> {
        let header = json!({ "alg": "RS256", "typ": "JWT" });
        let now = unix_now();
        let claims = json!({
            "iss": self.client_email,
            "scope": GOOGLE_SCOPE,
            "aud": audience,
            "iat": now,
            "exp": now + 3600,
        });
        let input = format!(
            "{}.{}",
            B64URL.encode(header.to_string()),
            B64URL.encode(claims.to_string())
        );
        let mut sig = vec![0u8; self.key.public().modulus_len()];
        self.key
            .sign(
                &ring::signature::RSA_PKCS1_SHA256,
                &ring::rand::SystemRandom::new(),
                input.as_bytes(),
                &mut sig,
            )
            .map_err(|_| "cannot sign with the service account's key")?;
        Ok(format!("{input}.{}", B64URL.encode(sig)))
    }
}

/// Access tokens by account and token address, until shortly before they expire, so
/// a purchase does not wait for a new one each time.
fn tokens() -> &'static Mutex<HashMap<String, (String, i64)>> {
    static TOKENS: OnceLock<Mutex<HashMap<String, (String, i64)>>> = OnceLock::new();
    TOKENS.get_or_init(Mutex::default)
}

/// Google Play's Developer API for one app, signed in as a service account.
pub struct Google {
    package: String,
    account: ServiceAccount,
    api_base: String,
    token_url: String,
    http: reqwest::Client,
}

/// A void Google lists (`voidedpurchases`): a refund, a chargeback or a cancellation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Voided {
    pub purchase_token: String,
    pub order_id: String,
}

impl Google {
    /// `api_base` / `token_url`: empty for Google's own (the account's `token_uri`).
    pub fn new(
        package: &str,
        service_account: &str,
        api_base: &str,
        token_url: &str,
    ) -> Result<Self, String> {
        let account = ServiceAccount::parse(service_account)?;
        let token_url = if token_url.is_empty() {
            account.token_uri.clone()
        } else {
            token_url.to_string()
        };
        Ok(Self {
            package: package.into(),
            account,
            api_base: if api_base.is_empty() {
                GOOGLE_API
            } else {
                api_base
            }
            .trim_end_matches('/')
            .to_string(),
            token_url,
            http: http(),
        })
    }

    async fn access_token(&self) -> Result<String, String> {
        let cache_key = format!("{}\n{}", self.account.client_email, self.token_url);
        if let Some((token, until)) = tokens().lock().unwrap().get(&cache_key) {
            if *until > unix_now() {
                return Ok(token.clone());
            }
        }
        let body = format!(
            "grant_type={}&assertion={}",
            enc("urn:ietf:params:oauth:grant-type:jwt-bearer"),
            enc(&self.account.assertion(&self.token_url)?)
        );
        let reply = self
            .http
            .post(&self.token_url)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(body)
            .send()
            .await
            .map_err(|e| format!("Google's sign-in did not answer: {e}"))?;
        let status = reply.status().as_u16();
        let v: Value = reply.json().await.unwrap_or(Value::Null);
        let Some(token) = v["access_token"].as_str().filter(|t| !t.is_empty()) else {
            return Err(format!(
                "Google refused the service account ({status}): {}",
                v["error_description"]
                    .as_str()
                    .or(v["error"].as_str())
                    .unwrap_or("")
            ));
        };
        // A minute early, so a token never runs out on the way.
        let until = unix_now() + v["expires_in"].as_i64().unwrap_or(3600) - 60;
        tokens()
            .lock()
            .unwrap()
            .insert(cache_key, (token.to_string(), until));
        Ok(token.to_string())
    }

    fn purchase_url(&self, product: &str, token: &str) -> String {
        format!(
            "{}/androidpublisher/v3/applications/{}/purchases/products/{}/tokens/{}",
            self.api_base,
            enc(&self.package),
            enc(product),
            enc(token)
        )
    }

    async fn call(&self, method: reqwest::Method, url: &str) -> Result<(u16, Value), String> {
        let token = self.access_token().await?;
        let reply = self
            .http
            .request(method, url)
            .bearer_auth(token)
            .header("content-length", "0")
            .send()
            .await
            .map_err(|e| format!("Google Play did not answer: {e}"))?;
        let status = reply.status().as_u16();
        Ok((status, reply.json().await.unwrap_or(Value::Null)))
    }

    /// A one-time purchase (`purchases.products.get`). `purchaseType` 0 is a license
    /// tester's purchase.
    pub async fn purchase(&self, product: &str, token: &str) -> Result<Lookup, String> {
        let (status, v) = self
            .call(reqwest::Method::GET, &self.purchase_url(product, token))
            .await?;
        match status {
            200 => {
                let environment = if v["purchaseType"].as_i64() == Some(0) {
                    "test"
                } else {
                    "production"
                };
                Ok(Lookup::Found(v, environment))
            }
            400 | 404 | 410 => Ok(Lookup::Unknown),
            _ => Err(format!(
                "Google Play answered {status}: {}",
                v["error"]["message"].as_str().unwrap_or("")
            )),
        }
    }

    /// Consume a purchase, which also acknowledges it: without that Google refunds it
    /// after three days, and the pack cannot be bought again.
    pub async fn consume(&self, product: &str, token: &str) -> Result<(), String> {
        let url = format!("{}:consume", self.purchase_url(product, token));
        let (status, v) = self.call(reqwest::Method::POST, &url).await?;
        if (200..300).contains(&status) {
            Ok(())
        } else {
            Err(format!(
                "Google Play did not consume the purchase ({status}): {}",
                v["error"]["message"].as_str().unwrap_or("")
            ))
        }
    }

    /// The one-time purchases voided since `since` (unix seconds; Google keeps 30 days).
    pub async fn voided_since(&self, since: i64) -> Result<Vec<Voided>, String> {
        let mut out = Vec::new();
        let mut page = String::new();
        loop {
            let mut url = format!(
                "{}/androidpublisher/v3/applications/{}/purchases/voidedpurchases?startTime={}&maxResults=1000",
                self.api_base,
                enc(&self.package),
                since * 1000
            );
            if !page.is_empty() {
                url += &format!("&token={}", enc(&page));
            }
            let (status, v) = self.call(reqwest::Method::GET, &url).await?;
            if status != 200 {
                return Err(format!(
                    "Google Play did not list the voided purchases ({status}): {}",
                    v["error"]["message"].as_str().unwrap_or("")
                ));
            }
            for one in v["voidedPurchases"].as_array().into_iter().flatten() {
                out.push(Voided {
                    purchase_token: one["purchaseToken"].as_str().unwrap_or("").into(),
                    order_id: one["orderId"].as_str().unwrap_or("").into(),
                });
            }
            match v["tokenPagination"]["nextPageToken"].as_str() {
                Some(next) if !next.is_empty() && next != page => page = next.into(),
                _ => break,
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_jws_payload_is_read_without_its_signature() {
        let jws = format!(
            "e30.{}.sig",
            B64URL.encode(json!({ "transactionId": "1" }).to_string())
        );
        assert_eq!(jws_payload(&jws).unwrap()["transactionId"], "1");
        assert!(jws_payload("nonsense").is_none());
    }

    #[test]
    fn path_parts_are_escaped() {
        assert_eq!(enc("a b/c"), "a%20b%2Fc");
        assert_eq!(enc("tinker.credit_10"), "tinker.credit_10");
    }
}
