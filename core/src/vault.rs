//! The vault's cryptography, shared by the desktop (`src-tauri/src/vault.rs`,
//! which keeps the key in the OS keychain or behind a password) and the iOS and
//! Android apps (their keychain, through `ffi/src/vault.rs`). Each secret is
//! sealed with XChaCha20-Poly1305 under the secret's own context (`aad`, such as
//! `email/password`); a password gives the key with Argon2id, and the library
//! keeps only a salt and a check value, so the same library opens in every app.

use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine;
use chacha20poly1305::{
    aead::{Aead, AeadCore, KeyInit, OsRng, Payload},
    XChaCha20Poly1305, XNonce,
};
use serde::Serialize;

const PREFIX: &str = "v1:";
const NONCE_LEN: usize = 24;
pub const CHECK_PLAINTEXT: &str = "tenkts-vault-ok";
pub const CHECK_AAD: &str = "vault/check";

/// The library's meta entries: the mode, and in password mode the salt and check value.
pub const META_MODE: &str = "vault_mode";
pub const META_SALT: &str = "vault_salt";
pub const META_CHECK: &str = "vault_check";

pub type Key = [u8; 32];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Keychain,
    Password,
}

impl Mode {
    /// The mode a library's `vault_mode` entry gives.
    pub fn stored(meta: Option<&str>) -> Mode {
        match meta {
            Some("password") => Mode::Password,
            _ => Mode::Keychain,
        }
    }
}

pub fn b64() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::STANDARD
}

pub fn derive(password: &str, salt: &[u8]) -> Result<Key, String> {
    // 64 MiB, 3 passes: a fraction of a second here, costly to brute-force.
    let params = Params::new(64 * 1024, 3, 1, Some(32)).map_err(|e| e.to_string())?;
    let mut out = [0u8; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.as_bytes(), salt, &mut out)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

pub fn random_key() -> Key {
    use chacha20poly1305::aead::rand_core::RngCore;
    let mut k = [0u8; 32];
    OsRng.fill_bytes(&mut k);
    k
}

pub fn seal_with(key: &Key, aad: &str, plain: &str) -> Result<String, String> {
    let cipher = XChaCha20Poly1305::new(key.into());
    let nonce = XChaCha20Poly1305::generate_nonce(&mut OsRng);
    let ct = cipher
        .encrypt(
            &nonce,
            Payload {
                msg: plain.as_bytes(),
                aad: aad.as_bytes(),
            },
        )
        .map_err(|_| "Encryption failed.".to_string())?;
    let mut blob = nonce.to_vec();
    blob.extend(ct);
    Ok(format!("{PREFIX}{}", b64().encode(blob)))
}

pub fn open_with(key: &Key, aad: &str, sealed: &str) -> Result<String, String> {
    let blob = sealed
        .strip_prefix(PREFIX)
        .and_then(|s| b64().decode(s).ok())
        .filter(|b| b.len() > NONCE_LEN)
        .ok_or("A stored secret is damaged.")?;
    let (nonce, ct) = blob.split_at(NONCE_LEN);
    let plain = XChaCha20Poly1305::new(key.into())
        .decrypt(
            XNonce::from_slice(nonce),
            Payload {
                msg: ct,
                aad: aad.as_bytes(),
            },
        )
        .map_err(|_| {
            "A stored secret can't be decrypted with this key. Enter it again in its settings."
                .to_string()
        })?;
    String::from_utf8(plain).map_err(|_| "A stored secret is damaged.".to_string())
}

/// A key kept as text (base64), as the keychains hold it.
pub fn key_from_text(s: &str) -> Option<Key> {
    b64()
        .decode(s.trim())
        .ok()
        .and_then(|v| Key::try_from(v.as_slice()).ok())
}

pub fn key_to_text(k: &Key) -> String {
    b64().encode(k)
}

/// What a new password gives: the key, and the salt and check value the library keeps.
pub struct NewPassword {
    pub key: Key,
    pub salt: String,
    pub check: String,
}

/// A new password (at least 8 characters), with a fresh salt.
pub fn new_password(password: &str) -> Result<NewPassword, String> {
    if password.chars().count() < 8 {
        return Err("Use a password of at least 8 characters.".into());
    }
    let mut salt = [0u8; 16];
    {
        use chacha20poly1305::aead::rand_core::RngCore;
        OsRng.fill_bytes(&mut salt);
    }
    let key = derive(password, &salt)?;
    Ok(NewPassword {
        check: seal_with(&key, CHECK_AAD, CHECK_PLAINTEXT)?,
        salt: b64().encode(salt),
        key,
    })
}

/// The key a password gives, checked against the library's salt and check value.
pub fn password_key(
    salt: Option<&str>,
    check: Option<&str>,
    password: &str,
) -> Result<Key, String> {
    let missing = "The password data is missing from the database.";
    let salt = salt.and_then(|s| b64().decode(s).ok()).ok_or(missing)?;
    let check = check.ok_or(missing)?;
    let key = derive(password, &salt)?;
    match open_with(&key, CHECK_AAD, check) {
        Ok(p) if p == CHECK_PLAINTEXT => Ok(key),
        _ => Err("Wrong password.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seals_and_opens_with_matching_context() {
        let key = random_key();
        let s = seal_with(&key, "email/password", "hunter2").unwrap();
        assert!(s.starts_with(PREFIX));
        assert!(!s.contains("hunter2"));
        assert_eq!(open_with(&key, "email/password", &s).unwrap(), "hunter2");
        // Another field, another key and a damaged blob are all refused.
        assert!(open_with(&key, "email/other", &s).is_err());
        assert!(open_with(&random_key(), "email/password", &s).is_err());
        assert!(open_with(&key, "email/password", "v1:AAAA").is_err());
        // Sealing twice gives different ciphertexts (fresh nonce).
        assert_ne!(s, seal_with(&key, "email/password", "hunter2").unwrap());
    }

    #[test]
    fn a_password_gives_the_same_key_again() {
        assert!(new_password("short").is_err());
        let made = new_password("correct horse").unwrap();
        let again = password_key(Some(&made.salt), Some(&made.check), "correct horse").unwrap();
        assert_eq!(again, made.key);
        assert_eq!(
            password_key(Some(&made.salt), Some(&made.check), "wrong").unwrap_err(),
            "Wrong password."
        );
        assert!(password_key(None, Some(&made.check), "correct horse").is_err());
        assert_eq!(key_from_text(&key_to_text(&made.key)), Some(made.key));
    }
}
