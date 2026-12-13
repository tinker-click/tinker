// Translations (`L`), and labels, notes and errors from the backend in the user's language.

/** Translate a key (see i18n.js and locales/); `params` fill {placeholders}, a numeric `n` picks the plural. */
export const L = (key, params) => window.i18n.t(key, params);

/** A shortcut written the Windows way ("Ctrl+S"), shown with the Mac's symbols there ("⌘S"). */
export const keys = (text) => window.i18n.keys(text);

window.i18n.set(window.i18n.detect()); // the operating system's language until the saved choice is known
window.i18n.apply(); // set() skips English, which the markup is already in, but the Mac's shortcut symbols still need filling in

/** A label the backend sent (keyed by its English text); unknown ones are shown as they are. */
export const actLabel = (label) => {
  const key = "act." + label;
  const text = L(key);
  return text === key ? label : text;
};

/** A note the backend wrote under an app (it sends English); unknown text is shown as it is. */
export const noteText = (text) =>
  String(text)
    .replace("Opened from your library. Type `/rebuild` to generate a fresh one.", () => L("note.opened_library"))
    .replace("Opened from your library.", () => L("note.opened_library_short"))
    .replace("(The response hit the output limit and was cut short.)", () => L("note.cut_short"))
    .replace(/^Version (\d+) is now the current app\.$/, (_, n) => L("note.version_current", { n }))
    .replace(/^Deleted\. Version (\d+) is now the current app\.$/, (_, n) => L("note.deleted_version", { n }))
    .replace(/^Opened `(.*)`\. It is in your library now\.$/s, (_, file) => L("note.opened_file", { file }))
    .replace("Copied from a shared app. It is in your library now.", () => L("note.copied_shared"))
    .replace(/^Restored\.$/, () => L("note.restored"))
    .replace(/^Opened “(.*)” in window (\d+)\.$/s, (_, title, index) => L("note.opened_window", { title, index }));

export const rawErr = (e) => String(e?.message ?? e);

/**
 * An error as the person should read it. The backend sends English; known
 * messages are matched here and shown in the interface language, with the
 * detail (a system message, a name, a size) kept as it came. Unknown text is
 * shown as it is.
 */
const ERROR_TEXTS = new Map(
  Object.entries({
    "Still working on the previous request. Press Esc to stop it.": "busy",
    "Still working on the previous request.": "busy_short",
    "The server sent an address that is not a web page.": "server_address",
    "No sign-in is in progress.": "no_signin",
    "A custom provider needs a name.": "provider_name",
    "Unknown provider": "provider_unknown",
    "A custom provider needs a base URL.": "provider_url",
    "Type /model-login first.": "login_first",
    "Fill in the name, address and model.": "clarifier_fields",
    "Enter the address as a web address, e.g. https://api.typesafe.ai": "clarifier_url",
    "Enter the API key.": "clarifier_key",
    "The address changed: enter the API key again.": "clarifier_key_again",
    "Enter the server address as a web address, e.g. https://tenkts.gepsoft.com": "server_url",
    "Unknown mode.": "mode_unknown",
    "Give the folder a name using letters or digits.": "folder_name",
    "That file no longer exists.": "file_gone",
    "The file's data is missing.": "file_data",
    "Give the file a name, optionally with folders, without `..`.": "file_name",
    "Set the connector up first.": "connector_first",
    "That app is no longer available. Ask for it again.": "app_unavailable",
    "That app is no longer in the library.": "app_gone",
    "This app is marked completed. Mark it editable to change it.": "app_completed",
    "That file is empty.": "file_empty",
    "Enter a keyword.": "keyword",
    "Pick an HTML file.": "pick_html",
    "Discovering apps needs a Tinker server: this library is only on this computer.": "discover_server",
    "Ratings need a Tinker server.": "ratings_server",
    "That app is no longer public.": "app_not_public",
    "That version no longer exists.": "version_gone",
    "Sharing needs a Tinker server: this library is only on this computer.": "share_server",
    "There is nothing left to restore.": "nothing_restore",
    "No provider configured. Type /model-login to choose one.": "no_provider",
    "No model selected. Type /model to pick one.": "no_model",
    "Your account has no access to the model.": "role_no_model",
    "Your account cannot create new apps. Open one from /discover to use or change it.": "role_no_create",
    "Only an administrator can change the model.": "role_model_locked",
    "You are out of Tinker credit. Ask your administrator to add more.": "out_of_credit",
    // Plan and credit (src-tauri/src/commands/billing.rs, server/src/billing_pages.rs).
    "Buy credit in the store you installed Tinker from.": "billing_store",
    "Sign in to your Tinker server first.": "billing_signin",
    "This server does not take payments.": "billing_off",
    "Confirm your email address before buying credit.": "billing_unconfirmed",
    "Guest accounts do not use the model, so they need no credit.": "billing_guest",
    "The server sets no model for your account. Ask an administrator.": "role_no_server_model",
    "Confirm your email address first: open the link we mailed you when you created your account.": "unconfirmed",
    "Your account cannot change apps.": "role_no_change",
    "Your account cannot use the Tools menu.": "role_no_tools",
    "That is not a file.": "not_file",
    "Programs and scripts are not opened from the database. Export it instead.": "no_exec",
    "Paths must be relative to the folder, without `..`.": "path_relative",
    "Invalid path.": "path_invalid",
    "That path leads outside the shared folder.": "path_outside",
    "A stored secret is damaged.": "secret_damaged",
    "The password data is missing from the database.": "password_missing",
    "Wrong password.": "wrong_password",
    "Use a password of at least 8 characters.": "password_short",
    "Enter an address or a search.": "address_empty",
    "Only http and https addresses can be opened.": "address_scheme",
    "The browser is not open.": "browser_closed",
    "Stopped after too many steps.": "too_many_steps",
    signed_out: "signed_out",
    "Only https links can be opened.": "https_only",
    "The server gives you no model login.": "no_model_login",
    "Enter the base URL first.": "base_url_first",
    "The server sets the model.": "server_sets_model",
    "Ask a question is turned off on this server.": "chat_off",
    "Sharing design systems needs a Tinker server.": "ds_share_server",
    "That design system no longer exists.": "ds_gone",
    "A layout needs at least two windows. Open another one beside the app first, for example with “clock /w”.": "layout_windows_hint",
    "A layout needs at least two windows.": "layout_windows",
    "This is not a Tinker layout file.": "layout_file",
    "The name cannot be empty.": "name_empty",
    "Give the copy a different name.": "copy_name_differs",
    "The model did not suggest a name.": "no_name_suggested",
    "That screenshot cannot be saved.": "screenshot_save",
    "Stars are 1 to 5.": "stars_range",
    "Pick some stars or write a few words first.": "feedback_empty",
    "Write the request to test.": "prompt_test_empty",
    "Ratings are turned off on this server.": "ratings_off",
    "Sign in to your Tinker account to publish an app.": "publish_signin",
    "That is not a web address.": "web_address",
    "Only web addresses can be opened in the browser.": "web_only",
    "That is not an email address.": "email_address",
    "Write your name.": "needs_name",
    "Only email addresses can be opened in the email app.": "email_only",
    "The built-in SoundFont cannot be deleted.": "sf_builtin",
    "No speech model by that name.": "speech_unknown",
    "Sharing themes needs a Tinker server.": "theme_share_server",
    "The dropped file has no name.": "drop_no_name",
    "The dropped file's contents did not arrive.": "drop_no_data",
    "This is not a zip file, or it is damaged.": "zip_bad",
    "The zip unpacks to too much.": "zip_big",
    "Only HEIC files can be converted.": "heic_only",
    "The connector changed while you were reviewing it. Review it again.": "connector_changed",
    "Save the settings first.": "save_settings_first",
    "That database no longer exists.": "db_gone",
    "Only CSV and Excel files can be linked to a database.": "db_link_kind",
    "Only CSV and Excel files can become a database.": "db_kind",
    "Only web and email addresses can be opened.": "open_kind",
    "Could not prepare the PDF.": "pdf_prepare",
    "The PDF could not be made.": "pdf_failed",
    "Making the PDF took too long.": "pdf_slow",
    "The PDF could not be written there.": "pdf_write",
    "A system prompt cannot be empty.": "prompt_empty",
    "Give the prompt a name.": "prompt_name",
    "Built-in prompts cannot be deleted.": "prompt_builtin",
    "Give the copy a name.": "copy_name",
    "A built-in design system cannot be shared. Copy it to make your own.": "ds_builtin_share",
    "Not a name a SoundFont can have.": "sf_name",
    "The MCP server is not running.": "mcp_not_running",
    "Local MCP servers are not available in the Mac App Store version of Tinker.": "mcp_local_mas",
    // Groups (server/src/auth/groups.rs, server/src/groups.rs, src-tauri/src/commands/groups.rs).
    "Give the group a name.": "group_name_missing",
    "A group's name can have at most 60 characters.": "group_name_long",
    "A group's name cannot have control characters.": "group_name_chars",
    "Only the group's owner can do that.": "group_owner_only",
    "This group is full.": "group_full",
    "Invite at most 20 people at a time.": "group_too_many_addresses",
    "You have made as many groups as one person can (50).": "group_too_many",
    "The owner cannot leave the group; delete it instead.": "group_owner_leave",
    "Write the email address of the person who made the group.": "group_owner_email",
    "You have asked to join too many groups that have not answered yet.": "group_too_many_requests",
    "This group's gallery is full (300 apps).": "group_gallery_full",
    "Only whoever shared it, or the group's owner, can take it out.": "group_unshare_owner",
    "That app is no longer in your library.": "group_app_gone",
    "Not found.": "group_gone",
    "Groups need a Tinker server: this library is only on this computer.": "groups_server",
    "Your account cannot use groups.": "role_no_groups",
  }).map(([text, key]) => [text, `err.${key}`])
);

/** Messages with a detail: [pattern, key]; the captured groups fill {a} and {b}. */
const ERROR_PATTERNS = [
  [/^Could not save settings: (.*)$/s, "could_not_save_settings"],
  [/^Could not store the key in the OS keychain: (.*)$/s, "could_not_store_key"],
  [/^Could not list models: (.*)$/s, "could_not_list_models"],
  [/^Could not connect: (.*)$/s, "could_not_connect"],
  [/^Could not restart: (.*)$/s, "could_not_restart"],
  [/^Could not save the system prompt: (.*)$/s, "could_not_save_prompt"],
  [/^Could not save: (.*)$/s, "could_not_save"],
  [/^Could not export: (.*)$/s, "could_not_export"],
  [/^Could not import: (.*)$/s, "could_not_import"],
  [/^Could not read the file: (.*)$/s, "could_not_read"],
  [/^Could not open the file: (.*)$/s, "could_not_open_file"],
  [/^Could not open the browser view: (.*)$/s, "could_not_open_browser"],
  [/^(.+) needs an API key\.$/s, "needs_key"],
  [/^Effort must be one of: (.*)$/s, "effort_values"],
  [/^Unsupported language: (.*)$/s, "language_unsupported"],
  [/^(.+) is not a folder\.$/s, "not_folder"],
  [/^(?:That file|File) is too large \((\d+) bytes\)\.$/, "too_large"],
  [/^No stored file with id (\d+)\.$/, "no_stored_file"],
  [/^The folder `(.*?)` is not available: (.*)$/s, "folder_unavailable"],
  [/^The OS keychain is not available \((.*)\)\.$/s, "keychain"],
  [/^Not a valid address: (.*)$/s, "address_invalid"],
  [/^The model declined this request( \(.*\))?\.$/s, "model_declined"],
  [/^Unknown browser action `(.*)`\.$/s, "browser_action"],
  // Answers of the Tinker server, which come wrapped ("the API server at … answered 422 …").
  [/^the API server at (\S+) answered 429\b/, "server_busy"],
  [/^the API server at (\S+) answered 50[234]\b/, "server_down"],
  [/You cannot rate your own app\./, "rate_own"],
  [/A rating is 1 to 5 stars\./, "rate_range"],
  [/Your account cannot create new apps\./, "role_no_create"],
  [/Your account cannot share apps\./, "role_no_share"],
  [/Your account cannot change apps\./, "role_no_change"],
  [/Your account cannot use the Tools menu\./, "role_no_tools"],
  [/^You already have a group called (.+)\.$/s, "group_name_taken"],
  [/Your account cannot change themes or design systems\./, "role_no_design"],
  // The invite code on the create-your-account card (server/src/auth/invites.rs).
  [/That invite code does not exist\./, "invite_unknown"],
  [/That invite code has already been used\./, "invite_used"],
  [/That invite code has expired\./, "invite_expired"],
  [/That invite code has been withdrawn\./, "invite_revoked"],
].map(([re, key]) => [re, `err.${key}`]);

export const errText = (e) => {
  const text = rawErr(e);
  const exact = ERROR_TEXTS.get(text);
  if (exact) return L(exact);
  for (const [re, key] of ERROR_PATTERNS) {
    const m = re.exec(text);
    if (m) return L(key, { a: m[1] ?? "", b: m[2] ?? "" });
  }
  return text;
};
