// Synonyms for slash commands: a user-chosen name that replaces the original in lists (the original still works).

import { L } from "../core/i18n.js";

const KEY = "tk.cmdAliases";

/** @returns {Record<string,string>} command name -> its synonym */
export function loadAliases() {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) || "{}");
    return v && typeof v === "object" ? v : {};
  } catch {
    return {};
  }
}

export function saveAliases(map) {
  try {
    localStorage.setItem(KEY, JSON.stringify(map));
  } catch {
    /* storage unavailable: synonyms last until reload */
  }
}

/** The command's name in the language of the interface (English has none, so its names stand). */
const localName = (c) => {
  const key = "cmdname." + c.name;
  const text = L(key);
  return text === key ? "" : text;
};

/** The name shown for a command: its synonym when it has one, else its name in the interface language. */
export const displayName = (c) => loadAliases()[c.name] || localName(c) || c.name;

/** displayName as the menus show it: Portuguese keyboards make "\" easier to reach than "/" (both are accepted). */
export const shownName = (c) => {
  const name = displayName(c);
  return window.i18n.lang().startsWith("pt") ? name.replace(/^\//, "\\") : name;
};

/** A name without accents or case, so "/definicoes" still finds "/definições" (German umlauts spell out: ö = oe). */
export const plain = (s) =>
  String(s)
    .toLowerCase()
    .replace(/ä/g, "ae").replace(/ö/g, "oe").replace(/ü/g, "ue").replace(/ß/g, "ss")
    .normalize("NFD")
    .replace(/[\u0300-\u036f]/g, "");

/** The command a typed name refers to, by original name, name in the interface language, or synonym. */
export function findCommand(commands, name) {
  const aliases = loadAliases();
  return commands.find((c) => c.name === name || plain(localName(c)) === plain(name) || plain(aliases[c.name] || "") === plain(name));
}
