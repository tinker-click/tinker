// Custom themes kept with the account (src-tauri/src/commands/themes.rs), so every
// device signed in to it gets the same ones, and the ones other people made public.
// ui/theme.js keeps a copy of both for a quick start.

import { call, status } from "./core/api.js";
import { errText } from "./core/i18n.js";
import { flash } from "./stage/layout.js";

let synced = null;

/** Take the account's themes, once per sign-in (the status is refreshed often). */
export async function syncCustomThemes() {
  if (status?.auth?.required && !status.auth.signed_in) return;
  const who = status?.auth?.user?.email || "";
  if (who === synced) return;
  try {
    window.tkThemes.replaceCustoms(await call("get_custom_themes", { local: window.tkThemes.customs() }));
    synced = who;
  } catch (_) { /* offline or locked: keep this window's copy and try on the next refresh */ }
  await loadPublicThemes();
}

/** Fetch the themes other people made public; false when the server could not be asked. */
export async function loadPublicThemes() {
  try {
    window.tkThemes.replacePublic(await call("public_themes"));
    fetchLogoInUse();
    return true;
  } catch (_) {
    return false; /* offline: keep the last list */
  }
}

/** The list has no logos, which are large: only the one of the public theme in use is fetched. */
const logosOnTheWay = new Set();

async function fetchLogoInUse() {
  const id = window.tkThemes.publicLogoWanted();
  if (!id || logosOnTheWay.has(id)) return;
  logosOnTheWay.add(id);
  try {
    const theme = await call("public_theme", { id });
    if (theme?.logo) window.tkThemes.setPublicLogo(id, theme.logo);
  } catch (_) {
    /* offline: the theme shows without it until the next time */
  } finally {
    logosOnTheWay.delete(id);
  }
}

window.tkThemes.onChange(fetchLogoInUse);

/** Make one of the user's themes public, or private again. */
export async function setThemePublic(id, isPublic) {
  window.tkThemes.replaceCustoms(await call("set_custom_theme_public", { id, public: isPublic }));
}

/** Delete a custom theme here and from the account. */
export function deleteCustomTheme(id) {
  if (!window.tkThemes.removeCustom(id)) return false;
  call("delete_custom_theme", { id })
    .then((list) => window.tkThemes.replaceCustoms(list))
    .catch((e) => flash(errText(e), true));
  return true;
}
