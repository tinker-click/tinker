//! The vault on iOS and Android (`/security`), in the desktop's format
//! (`tinker_core::vault`): secrets are sealed with a key kept in the device's
//! keychain, or with one a password gives (Argon2id), whose salt and check value
//! the library keeps (`vault_mode`, `vault_salt`, `vault_check`), so a library
//! with a password opens with it on every device and on the desktop. The app
//! keeps the key and the library's entries; these are the steps.

use crate::{failed, CoreError};
use tinker_core::vault;

/// A fresh random key (base64), for the device's keychain.
#[uniffi::export]
pub fn vault_new_key() -> String {
    vault::key_to_text(&vault::random_key())
}

/// What a new password gives: the key, and the salt and check value the library keeps.
#[derive(uniffi::Record)]
pub struct VaultPassword {
    pub key: String,
    pub salt: String,
    pub check: String,
}

/// A new password (at least 8 characters).
#[uniffi::export]
pub fn vault_new_password(password: String) -> Result<VaultPassword, CoreError> {
    let made = vault::new_password(&password).map_err(failed)?;
    Ok(VaultPassword {
        key: vault::key_to_text(&made.key),
        salt: made.salt,
        check: made.check,
    })
}

/// The key `password` gives, checked against the library's salt and check value.
#[uniffi::export]
pub fn vault_password_key(
    salt: Option<String>,
    check: Option<String>,
    password: String,
) -> Result<String, CoreError> {
    vault::password_key(salt.as_deref(), check.as_deref(), &password)
        .map(|k| vault::key_to_text(&k))
        .map_err(failed)
}

fn key(text: &str) -> Result<vault::Key, CoreError> {
    vault::key_from_text(text).ok_or_else(|| failed("The vault's key is damaged."))
}

#[uniffi::export]
pub fn vault_seal(key_text: String, aad: String, plain: String) -> Result<String, CoreError> {
    vault::seal_with(&key(&key_text)?, &aad, &plain).map_err(failed)
}

#[uniffi::export]
pub fn vault_open(key_text: String, aad: String, sealed: String) -> Result<String, CoreError> {
    vault::open_with(&key(&key_text)?, &aad, &sealed).map_err(failed)
}

/// A secret sealed with `old` sealed again with `new` (a password set, changed or removed).
#[uniffi::export]
pub fn vault_reseal(
    old: String,
    new: String,
    aad: String,
    sealed: String,
) -> Result<String, CoreError> {
    let plain = vault::open_with(&key(&old)?, &aad, &sealed).map_err(failed)?;
    vault::seal_with(&key(&new)?, &aad, &plain).map_err(failed)
}

/// The library's entries the vault keeps.
#[derive(uniffi::Record)]
pub struct VaultMetaKeys {
    pub mode: String,
    pub salt: String,
    pub check: String,
}

#[uniffi::export]
pub fn vault_meta_keys() -> VaultMetaKeys {
    VaultMetaKeys {
        mode: vault::META_MODE.into(),
        salt: vault::META_SALT.into(),
        check: vault::META_CHECK.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_opens_what_it_sealed_and_secrets_move_between_keys() {
        let made = vault_new_password("correct horse".into()).unwrap();
        let again = vault_password_key(
            Some(made.salt.clone()),
            Some(made.check.clone()),
            "correct horse".into(),
        )
        .unwrap();
        assert_eq!(again, made.key);
        assert!(vault_password_key(Some(made.salt), Some(made.check), "wrong".into()).is_err());
        let device = vault_new_key();
        let sealed = vault_seal(device.clone(), "email/password".into(), "pw".into()).unwrap();
        let moved = vault_reseal(
            device.clone(),
            made.key.clone(),
            "email/password".into(),
            sealed,
        )
        .unwrap();
        assert_eq!(
            vault_open(made.key, "email/password".into(), moved.clone()).unwrap(),
            "pw"
        );
        assert!(vault_open(device, "email/password".into(), moved).is_err());
    }
}
