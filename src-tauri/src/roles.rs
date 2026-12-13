//! What each role may call from the app (see `Role` in the store). Every
//! command passes through `refused` before it runs, so a menu item or slash
//! command hidden from someone also fails when called directly. The server
//! keeps the same limits on what reaches the library.

use tenkts_store::api::Role;

/// A provider of one's own, with its model and effort: all but a guest.
const OWN_PROVIDER: &[&str] = &[
    "login",
    "logout",
    "set_model",
    "model_context_window",
    "use_official_login",
    "clarifier_login",
    "clarifier_logout",
    "set_effort",
];

/// The rest of the Model menu: system prompts, the model's tools.
const MODEL_MENU: &[&str] = &[
    "create_system_prompt",
    "copy_system_prompt",
    "rename_system_prompt",
    "delete_system_prompt",
    "set_prompt_mode",
    "set_prompt_parts",
    "set_model_tools",
    "set_model_tools_review",
    "set_prompt_parts_review",
    "test_prompts",
];

/// Administrators only, besides the Model menu.
const ADMIN: &[&str] = &[
    // App > Export gallery…
    "export_gallery_zip",
];

/// The Tools menu (but themes, art and design systems) and the debug window.
const TOOLS: &[&str] = &[
    // /debug
    "open_debug",
    "debug_backlog",
    "debug_clear",
    // /mode
    "set_multitask",
    // /soundfonts
    "soundfont_download",
    "soundfont_cancel",
    "soundfont_use",
    "soundfont_delete",
    "soundfont_add_url",
    "soundfont_add_file",
    // /speech
    "speech_download",
    "speech_offer",
    "speech_cancel",
    "speech_use",
    "speech_use_system_voices",
    "speech_delete",
    "speech_add_link",
    "speech_add_file",
    // /files
    "vfiles_browse",
    "vfiles_add",
    "vfiles_move",
    "vfiles_import_folder",
    "vfolder_create",
    "vfolder_rename",
    "vfolder_remove",
    "vfile_export_ui",
    "vfile_open_ui",
    "vfile_convert_heic",
    "vfile_remove",
    "vfile_update",
    "vfile_create_database",
    // /folders
    "add_folder",
    "remove_folder",
    "pick_folder",
    // /connectors
    "approve_connector_plugin",
    "clear_connector",
    "save_connector",
    "set_connector_enabled",
    "test_connector",
    "rescan_connectors",
    "pick_database_file",
    // /privacy-log: what was sent to the model, real values on request
    "privacy_log",
    "privacy_log_entry",
    "privacy_log_search",
    "privacy_log_clear",
    // /security
    "vault_set_password",
    "vault_remove_password",
    "vault_reset",
    // /export-all, /import-all, /import-local-db
    "export_all",
    "import_all",
    "import_local_db",
    // /purge-deleted-apps
    "deleted_apps",
    "restore_deleted_app",
    "purge_deleted_app",
    "purge_all_deleted_apps",
];

/// Building, changing and sharing apps, themes and design systems: all but a guest.
const CREATING: &[&str] = &[
    "import_app_pick",
    "import_app_save",
    "open_app",
    "save_to_cache",
    "save_app",
    "export_app",
    "export_apps_zip",
    "import_apps_zip",
    "export_pdf",
    "export_answer",
    "app_version_restore",
    "save_current_app_source",
    "app_step",
    "set_current_app_thumb",
    "duplicate_current_app",
    "set_current_app_completed",
    "delete_custom_theme",
    "set_custom_theme_public",
    "save_design_system",
    "delete_design_system",
    "set_design_system_choice",
    "set_design_system_public",
    "copy_design_system",
    "use_public_design_system",
    "publish_set_handle",
    "publish_current_app",
    "publish_picture_preview",
    "send_current_app",
    "send_email",
    "inbox_accept",
    "database_delete",
    "database_recreate",
    "database_relink",
    "delete_prompt",
    "set_default_system_prompt",
];

/// The chatbox and anything else that asks the model: all but a guest.
const MODEL: &[&str] = &[
    "send_message",
    "widget_ask",
    "coach_match",
    "coach_compose",
    "suggest_app_name",
    "explain_current_app",
    "chat_ask",
    "chat_load",
    "chat_clear",
    "chat_delete",
];

/// Why `role` may not call `command`, if it may not.
pub fn refused(role: Role, command: &str) -> Option<&'static str> {
    if !role.uses_model() && MODEL.contains(&command) {
        Some("Your account has no access to the model.")
    } else if !role.creates_apps() && CREATING.contains(&command) {
        Some("Your account cannot change apps.")
    } else if !role.uses_tools() && TOOLS.contains(&command) {
        Some("Your account cannot use the Tools menu.")
    } else if !role.picks_provider() && OWN_PROVIDER.contains(&command) {
        Some("Your account has no access to the model.")
    } else if !role.changes_model() && MODEL_MENU.contains(&command) {
        Some("Only an administrator can change the model.")
    } else if role != Role::Administrator && ADMIN.contains(&command) {
        Some("Only an administrator can do that.")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_role_reaches_its_menus_only() {
        for c in [
            "set_model_tools",
            "test_prompts",
            "set_prompt_mode",
            "export_gallery_zip",
        ] {
            assert!(refused(Role::Administrator, c).is_none());
            assert!(refused(Role::PowerUser, c).is_some());
        }
        for c in [
            "login",
            "logout",
            "set_model",
            "set_effort",
            "use_official_login",
        ] {
            assert!(refused(Role::User, c).is_none());
            assert!(refused(Role::Guest, c).is_some());
        }
        for c in [
            "open_debug",
            "save_connector",
            "privacy_log_entry",
            "export_all",
            "purge_all_deleted_apps",
        ] {
            assert!(refused(Role::PowerUser, c).is_none());
            assert!(refused(Role::User, c).is_some());
        }
        for c in [
            "send_message",
            "import_app_save",
            "save_design_system",
            "publish_current_app",
        ] {
            assert!(refused(Role::User, c).is_none());
            assert!(refused(Role::Guest, c).is_some());
        }
        // For now a verified user may do what a user may.
        for c in [
            "open_debug",
            "save_connector",
            "set_model",
            "send_message",
            "publish_current_app",
        ] {
            assert_eq!(refused(Role::VerifiedUser, c), refused(Role::User, c));
        }
        for c in [
            "list_apps",
            "list_public_apps",
            "open_public_app",
            "open_from_cache",
            "rename_current_app",
            "delete_app",
        ] {
            assert!(refused(Role::Guest, c).is_none());
        }
    }
}
