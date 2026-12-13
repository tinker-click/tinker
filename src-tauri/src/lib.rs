//! TenKts: a full-screen agent that builds the interface you ask for.

mod agent;
mod app_launch;
mod app_shortcut;
mod approval;
mod browser;
mod clarifier;
mod commands;
mod config;
mod connectors;
mod databases;
mod debug;
mod desktop_widgets;
mod files;
mod folders;
mod login_item;
mod media_gate;
mod midi;
mod pdf;
mod popups;
mod privacy;
mod prompt;
mod prompts_window;
mod report;
mod roles;
mod secrets;
mod soundfonts;
mod speech;
mod state;
mod symbols;
mod tabular;
mod tools;
mod vault;
mod widgets;
mod winstate;

// The library store lives in its own crate (so the server can use it too);
// these keep the old module paths working.
pub use tenkts_store::{diff, fuzzy, model as cache, screen};
// The model clients and the app file format live in the shared engine.
use tinker_core::{appfile, layouts, llm};

use tauri::Manager;

/// Close the extra WebView2 windows before exiting. Exiting while they are alive
/// makes Chromium log "Failed to unregister class Chrome_WidgetWin_0" (error 1412).
pub fn shutdown(app: &tauri::AppHandle) {
    browser::close(app);
    popups::close_all(app);
    desktop_widgets::close_all(app);
    app_launch::forget();
    if let Some(w) = app.get_webview_window(prompts_window::LABEL) {
        let _ = w.destroy();
    }
    if let Some(w) = app.get_webview_window("main") {
        winstate::save(&w.as_ref().window());
    }
    if let Some(w) = app.get_webview_window(debug::WINDOW) {
        let _ = w.destroy();
    }
    app.exit(0);
}

/// Which store `--host-local` / `--host-api` forced for this run, if any.
/// Without either, `[storage]` in `config.toml` decides (web by default).
pub fn forced_storage_mode() -> Option<config::StorageMode> {
    static MODE: std::sync::OnceLock<Option<config::StorageMode>> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if args.iter().any(|a| a == "--host-local") {
            Some(config::StorageMode::Local)
        } else if args.iter().any(|a| a == "--host-api") {
            Some(config::StorageMode::Api)
        } else {
            None
        }
    })
}

/// `--log-requests`: save every request sent to the model as its own file
/// (see `debug::request`).
pub fn log_requests() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::args().skip(1).any(|a| a == "--log-requests"))
}

pub fn run() {
    // An exported app's shortcut, with Tinker already running: that Tinker shows it.
    if app_launch::requested().is_some_and(app_launch::hand_off) {
        return;
    }
    // As the error reports and feedback say it (report.rs): the server notes it per session.
    tenkts_store::api::set_client(
        env!("CARGO_PKG_VERSION"),
        &format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
    );
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init());
    // The App Store build updates through the store and starts at login through
    // SMAppService (login_item.rs): the sandbox allows neither plugin.
    #[cfg(not(feature = "appstore"))]
    let builder = builder
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![desktop_widgets::AUTOSTART_ARG]),
        ))
        .plugin(tauri_plugin_updater::Builder::new().build());
    builder
        .setup(|app| {
            debug::init(app.handle().clone());
            tinker_core::trace::set_tracer(Box::new(debug::CoreTracer));
            privacy::log_clarifier(app.handle().clone());
            connectors::reload_plugins();
            // Errors go to the library's server, unless turned off; a local library reports none.
            report::set_enabled(config::Config::load().error_reports);
            if let Some(url) = state::error_report_url() {
                report::init(&url);
            }
            let state = match state::AppState::new() {
                Ok(state) => state,
                Err(e) => {
                    report::report_and_wait("startup", &format!("{e:#}"), "", "");
                    return Err(e.into());
                }
            };
            report::set_api(state.api.clone());
            app.manage(state);
            app.manage(desktop_widgets::DesktopWidgets::default());
            app.manage(prompts_window::PromptsWindow::default());
            app.manage(midi::Midi::default());
            popups::create_main(app)?;
            desktop_widgets::restore(app.handle());
            desktop_widgets::tray(app.handle())?;
            app_launch::listen(app.handle());
            desktop_widgets::show_main_at_start(app.handle());
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "main" {
                match event {
                    tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_) => {
                        winstate::track(window);
                        prompts_window::follow(window.app_handle());
                    }
                    tauri::WindowEvent::CloseRequested { api, .. } => {
                        if desktop_widgets::hide_main_instead_of_closing(window) {
                            api.prevent_close();
                            prompts_window::destroy(window.app_handle());
                        } else {
                            winstate::save(window)
                        }
                    }
                    _ => {}
                }
            }
            if window.label().starts_with(desktop_widgets::PREFIX) {
                match event {
                    tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_) => {
                        desktop_widgets::track(window)
                    }
                    tauri::WindowEvent::CloseRequested { .. } => {
                        desktop_widgets::remove(window.app_handle(), window.label())
                    }
                    tauri::WindowEvent::Destroyed => {
                        use tauri::Manager;
                        window
                            .app_handle()
                            .state::<midi::Midi>()
                            .release(&format!("dw:{}", window.label()));
                    }
                    _ => {}
                }
            }
            if window.label() == prompts_window::LABEL
                && matches!(event, tauri::WindowEvent::Destroyed)
            {
                prompts_window::closed(window.app_handle());
            }
            // The debug window must not keep the app alive after the main one closes.
            if window.label() == "main" && matches!(event, tauri::WindowEvent::Destroyed) {
                shutdown(window.app_handle());
            }
        })
        // Camera and microphone are asked in TenKts's own dialog (see `SysOp::Media`)
        // before a widget reaches the browser API. The app page, which hosts the
        // widgets, grants a request only just after that dialog allowed it
        // (`media_gate`), and refuses the rest. Other pages (the browser view) keep
        // the default behavior.
        .on_permission_request(|webview, kind| {
            use tauri::webview::{PermissionKind, PermissionResponse};
            match kind {
                PermissionKind::Microphone | PermissionKind::Camera
                    if webview.label() == "main" =>
                {
                    if media_gate::take(kind == PermissionKind::Camera) {
                        PermissionResponse::Allow
                    } else {
                        PermissionResponse::Deny
                    }
                }
                _ => PermissionResponse::Default,
            }
        })
        .register_asynchronous_uri_scheme_protocol("widget", widgets::protocol)
        .invoke_handler(guarded(tauri::generate_handler![
            commands::get_session_token,
            commands::get_status,
            commands::check_confirmation,
            commands::resend_confirmation,
            commands::auth::auth_begin,
            commands::auth::auth_cancel,
            commands::auth::auth_password,
            commands::auth::forgot_password,
            commands::auth::auth_poll,
            commands::auth::clarifier_login,
            commands::auth::clarifier_logout,
            commands::auth::list_models,
            commands::auth::login,
            commands::auth::logout,
            commands::auth::probe_models,
            commands::auth::set_effort,
            commands::auth::set_model,
            commands::auth::model_context_window,
            commands::auth::sign_out,
            commands::auth::signin_providers,
            commands::auth::use_official_login,
            commands::settings::clear_library,
            commands::settings::count_files,
            commands::settings::clear_files,
            commands::settings::get_settings,
            commands::settings::revoke_host,
            commands::settings::set_auto_fix,
            commands::settings::set_coach,
            commands::settings::set_coach_ask,
            commands::settings::set_coach_clarifier,
            commands::settings::set_stub_app_images,
            commands::settings::set_inbox_check_minutes,
            commands::settings::set_web_image_kb,
            commands::settings::set_error_reports,
            commands::settings::set_language,
            commands::settings::set_multitask,
            commands::settings::list_system_prompts,
            commands::settings::set_default_system_prompt,
            commands::settings::create_system_prompt,
            commands::settings::copy_system_prompt,
            commands::settings::rename_system_prompt,
            commands::settings::delete_system_prompt,
            commands::settings::set_prompt_mode,
            commands::settings::get_prompt_parts,
            commands::settings::set_prompt_parts,
            commands::settings::get_model_tools,
            commands::prompt_test::test_prompts,
            commands::settings::set_model_tools,
            commands::settings::set_model_tools_review,
            commands::settings::set_prompt_parts_review,
            commands::settings::set_window_columns,
            commands::themes::get_custom_themes,
            commands::themes::delete_custom_theme,
            commands::themes::set_custom_theme_public,
            commands::themes::public_themes,
            commands::themes::public_theme,
            commands::design_systems::get_design_systems,
            commands::design_systems::save_design_system,
            commands::design_systems::delete_design_system,
            commands::design_systems::get_design_system_choice,
            commands::design_systems::set_design_system_choice,
            commands::design_systems::set_design_system_public,
            commands::design_systems::copy_design_system,
            commands::design_systems::public_design_systems,
            commands::design_systems::public_design_system,
            commands::design_systems::use_public_design_system,
            commands::desktop_widgets::desktop_widget_add,
            commands::desktop_widgets::app_shortcut_create,
            commands::desktop_widgets::desktop_widget_shared_done,
            commands::desktop_widgets::desktop_widget_call,
            commands::desktop_widgets::desktop_widget_hello,
            commands::desktop_widgets::desktop_widget_load,
            commands::desktop_widgets::desktop_widget_open_in_app,
            commands::desktop_widgets::desktop_widget_pin,
            commands::desktop_widgets::desktop_widget_remove,
            commands::desktop_widgets::desktop_widget_show_main,
            commands::desktop_widgets::desktop_widget_theme,
            commands::desktop_widgets::get_run_at_startup,
            commands::desktop_widgets::set_run_at_startup,
            commands::desktop_widgets::set_tray_labels,
            commands::soundfonts::soundfonts_list,
            commands::soundfonts::soundfont_download,
            commands::soundfonts::soundfont_cancel,
            commands::soundfonts::soundfont_use,
            commands::soundfonts::soundfont_delete,
            commands::soundfonts::soundfont_add_url,
            commands::soundfonts::soundfont_add_file,
            commands::soundfonts::soundfont_current,
            commands::speech::speech_list,
            commands::speech::speech_download,
            commands::speech::speech_cancel,
            commands::speech::speech_use,
            commands::speech::speech_delete,
            commands::speech::speech_status,
            commands::speech::speech_offer,
            commands::speech::speech_transcribe,
            commands::speech::speech_use_system_voices,
            commands::speech::speech_add_link,
            commands::speech::speech_add_file,
            commands::speech::voices_status,
            commands::speech::voices_say,
            commands::turns::cancel,
            commands::turns::close_task,
            commands::turns::new_conversation,
            commands::turns::resolve_approval,
            commands::turns::resolve_choice,
            commands::turns::resolve_tool_review,
            commands::turns::resolve_part_review,
            commands::turns::send_message,
            commands::turns::widget_ask,
            commands::chat::chat_ask,
            commands::chat::chat_load,
            commands::chat::chat_clear,
            commands::chat::chat_delete,
            commands::turns::widget_call,
            commands::turns::midi_call,
            commands::turns::midi_release,
            commands::report_error,
            commands::send_feedback,
            commands::billing::billing_status,
            commands::billing::open_billing,
            commands::account::account_usage,
            commands::account::export_my_data,
            commands::account::delete_account,
            commands::account::get_avatar,
            commands::account::set_avatar,
            commands::update::can_install_update,
            commands::update::check_update,
            commands::update::install_update,
            commands::app_window::debug_backlog,
            commands::app_window::debug_clear,
            commands::app_window::debug_peek,
            commands::app_window::notify_turn_end,
            commands::app_window::open_debug,
            commands::app_window::open_link,
            commands::app_window::open_menu,
            commands::app_window::prompts_window_close,
            commands::app_window::prompts_window_dismiss,
            commands::app_window::prompts_window_load,
            commands::app_window::prompts_window_open,
            commands::app_window::prompts_window_show,
            commands::app_window::quit,
            commands::app_window::set_app_mode,
            commands::app_window::toggle_fullscreen,
            commands::folders::add_folder,
            commands::folders::get_folders,
            commands::folders::pick_database_file,
            commands::folders::pick_folder,
            commands::folders::remove_folder,
            commands::vfiles::database_delete,
            commands::vfiles::database_recreate,
            commands::vfiles::database_relink,
            commands::vfiles::databases_list,
            commands::vfiles::vfile_convert_heic,
            commands::vfiles::vfile_create_database,
            commands::vfiles::vfile_export_ui,
            commands::vfiles::vfile_open_ui,
            commands::vfiles::vfile_remove,
            commands::vfiles::vfile_update,
            commands::vfiles::vfiles_add,
            commands::vfiles::vfile_drop,
            commands::vfiles::vfile_drop_zip,
            commands::vfiles::extract_text,
            commands::vfiles::vfile_text,
            commands::vfiles::vfile_picture,
            commands::vfiles::vfiles_list,
            commands::vfiles::vfiles_browse,
            commands::vfiles::vfiles_move,
            commands::vfiles::vfiles_import_folder,
            commands::vfiles::vfolder_create,
            commands::vfiles::vfolder_rename,
            commands::vfiles::vfolder_remove,
            commands::vault::vault_remove_password,
            commands::vault::vault_reset,
            commands::vault::vault_set_password,
            commands::vault::vault_status,
            commands::privacy::privacy_log,
            commands::privacy::privacy_log_entry,
            commands::privacy::privacy_log_search,
            commands::privacy::privacy_log_clear,
            commands::vault::vault_unlock,
            commands::connectors::approve_connector_plugin,
            commands::connectors::clear_connector,
            commands::connectors::connectors_folder,
            commands::connectors::get_connector_problems,
            commands::connectors::get_connectors,
            commands::connectors::rescan_connectors,
            commands::connectors::save_connector,
            commands::connectors::set_connector_enabled,
            commands::connectors::test_connector,
            symbols::sf_symbol,
            commands::browser::browser_bounds,
            commands::browser::browser_close,
            commands::browser::browser_nav,
            commands::browser::browser_open,
            commands::browser::browser_visible,
            commands::library::app_thumbs,
            commands::library::delete_app,
            commands::library::delete_current_app,
            commands::library::deleted_apps,
            commands::library::get_suggest_data,
            commands::coach::coach_match,
            commands::coach::coach_compose,
            commands::library::get_prompt_threads,
            commands::library::delete_prompt,
            commands::library::list_apps,
            commands::library::list_app_briefs,
            commands::library::list_apps_page,
            commands::library::app_thumb_revs,
            commands::library::list_categories,
            commands::library::set_app_category,
            commands::library::set_current_app_category,
            commands::library::app_citations,
            commands::library::open_from_cache,
            commands::library::task_app,
            commands::library::purge_all_deleted_apps,
            commands::library::purge_deleted_app,
            commands::library::restore_deleted_app,
            commands::library::save_to_cache,
            commands::library::set_current_app_thumb,
            commands::library::rename_current_app,
            commands::library::set_current_app_completed,
            commands::library::current_app_completed,
            commands::library::duplicate_current_app,
            commands::library::suggest_app_name,
            commands::library::current_app_source,
            commands::library::save_current_app_source,
            commands::library::explain_current_app,
            commands::library::undo_delete_app,
            commands::app_files::export_all,
            commands::app_files::export_answer,
            commands::app_files::export_pdf,
            commands::app_files::snapshot_taken,
            commands::app_files::export_app,
            commands::app_files::export_apps_zip,
            commands::app_files::import_apps_zip,
            commands::public::export_gallery_zip,
            commands::app_files::import_all,
            commands::app_files::import_app_pick,
            commands::app_files::import_app_save,
            commands::app_files::import_local_db,
            commands::app_files::open_app,
            commands::app_files::save_app,
            commands::public::current_app_public,
            commands::public::current_app_description,
            commands::public::current_app_rating,
            commands::public::list_app_ratings,
            commands::public::list_public_apps,
            commands::public::web_auth_password,
            commands::public::open_public_app,
            commands::public::public_app_thumb,
            commands::public::rate_public_app,
            commands::samples::open_sample,
            commands::samples::tutorial_app,
            commands::public::set_current_app_public,
            commands::publish::publish_status,
            commands::publish::publish_set_handle,
            commands::publish::publish_current_app,
            commands::publish::publish_picture_preview,
            commands::publish::publish_preview,
            commands::publish::unpublish_page,
            commands::publish::shared_call,
            commands::publish::shared_call_app,
            commands::gun::gun_identity,
            commands::gun::gun_identity_save,
            commands::gun::gun_lookup,
            commands::gun::gun_keep,
            commands::gun::gun_current_app,
            commands::inbox::send_current_app,
            commands::inbox::send_email,
            commands::inbox::inbox_list,
            commands::inbox::inbox_thumb,
            commands::inbox::inbox_accept,
            commands::inbox::inbox_decline,
            commands::inbox::notify_inbox,
            commands::groups::group_call,
            commands::groups::group_share_current_app,
            commands::groups::group_app_open,
            commands::publish::published_pages,
            commands::publish::current_app_pages,
            commands::publish::open_in_system_browser,
            commands::publish::open_email,
            commands::versions::app_version_diff,
            commands::versions::app_version_preview,
            commands::versions::app_version_restore,
            commands::versions::app_step,
            commands::versions::app_versions,
            commands::layouts::add_window,
            commands::layouts::cancel_split,
            commands::layouts::close_in_window,
            commands::layouts::close_window,
            commands::layouts::layout_delete,
            commands::layouts::layout_export,
            commands::layouts::layout_import,
            commands::layouts::layout_list,
            commands::layouts::layout_open,
            commands::layouts::layout_open_design,
            commands::layouts::layout_restore,
            commands::layouts::layout_save,
            commands::layouts::layout_save_design,
            commands::layouts::layout_unsaved_tiles,
            commands::layouts::move_window,
            commands::layouts::swap_windows,
            commands::layouts::take_app,
            commands::layouts::set_aside_app,
            commands::layouts::resize_split,
        ]))
        .build(tauri::generate_context!())
        .expect("error while running TenKts")
        .run(|_app, _event| {
            // The Dock icon brings back the main window hidden while widgets run.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = _event {
                desktop_widgets::show_main(_app);
            }
        });
}

/// `handler`, refusing first the commands the signed-in person's role does not
/// allow (`roles::refused`).
fn guarded<R: tauri::Runtime>(
    handler: impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static,
) -> impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static {
    move |invoke| {
        let why = invoke
            .message
            .webview_ref()
            .try_state::<state::AppState>()
            .and_then(|s| s.signed_in_role())
            .and_then(|role| roles::refused(role, invoke.message.command()));
        match why {
            Some(why) => {
                invoke.resolver.reject(why);
                true
            }
            None => handler(invoke),
        }
    }
}
