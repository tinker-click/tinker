//! Security (vault).

use super::CmdResult;
use crate::state::AppState;
use tauri::State;

/// Works while the app is locked: the page asks first thing at startup.
#[tauri::command]
pub fn vault_status(
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<crate::vault::VaultStatus> {
    state.check_token(&token)?;
    Ok(state.vault.status(&state.cache))
}

/// Works while the app is locked. A short pause after a wrong password makes
/// guessing slow even without Argon2.
#[tauri::command]
pub async fn vault_unlock(
    state: State<'_, AppState>,
    token: String,
    password: String,
) -> CmdResult<crate::vault::VaultStatus> {
    state.check_token(&token)?;
    if let Err(e) = state.vault.unlock(&state.cache, &password) {
        tokio::time::sleep(std::time::Duration::from_millis(700)).await;
        return Err(e);
    }
    Ok(state.vault.status(&state.cache))
}

/// Forgot the password: erase the saved connectors and the password, keep
/// the library. Works while locked, because that is when it is needed.
#[tauri::command]
pub fn vault_reset(
    state: State<'_, AppState>,
    token: String,
) -> CmdResult<crate::vault::VaultStatus> {
    state.check_token(&token)?;
    state.vault.reset(&state.cache);
    state.connector_settings.forget();
    Ok(state.vault.status(&state.cache))
}

/// Set or change the startup password. `current` is needed when one is set.
#[tauri::command]
pub async fn vault_set_password(
    state: State<'_, AppState>,
    token: String,
    current: String,
    password: String,
) -> CmdResult<crate::vault::VaultStatus> {
    state.check(&token)?;
    let set = state.vault.set_password(&state.cache, &current, &password);
    state.connector_settings.forget(); // secrets are sealed anew
    set?;
    Ok(state.vault.status(&state.cache))
}

/// Drop the startup password; secrets go back to being sealed with a key in
/// the OS keychain.
#[tauri::command]
pub async fn vault_remove_password(
    state: State<'_, AppState>,
    token: String,
    current: String,
) -> CmdResult<crate::vault::VaultStatus> {
    state.check(&token)?;
    let removed = state.vault.remove_password(&state.cache, &current);
    state.connector_settings.forget(); // secrets are sealed anew
    removed?;
    Ok(state.vault.status(&state.cache))
}
