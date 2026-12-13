// Interface translations. A classic script (like theme.js) loaded before app.js.
//
// Each language is a folder in locales/ whose files register their strings,
// one file per area of the app. core.js names the language:
//   i18n.add("de", { name: "Deutsch" }, { "key": "text", ... });
// and the other files add to it:
//   i18n.add("de", null, { "key": "text", ... });
// English (locales/en/) is the reference: a key missing from another
// language falls back to it. A code may carry a variant (de-formal); an
// OS language like de-AT uses the base language (de). Only English is loaded
// by index.html; another language's files are fetched when it is first set,
// so a page load brings one language, not all of them. To add a language, copy
// locales/en/, translate the values, and add it to LANGUAGES below and to
// LANGUAGES in core/src/prompt.rs (the model is told which language the user reads).
//
// Strings may hold {placeholders}. With a numeric `n` parameter the key
// `<key>.one` (n is 1) or `<key>.other` is used when it exists.
(function () {
  "use strict";
  var FALLBACK = "en";
  // Every language there is, with its name in itself (for the picker before its files are loaded).
  var LANGUAGES = {
    en: "English",
    de: "Deutsch (du)",
    "de-formal": "Deutsch (Sie)",
    fr: "Français (France)",
    "fr-ca": "Français (Canada)",
    pt: "Português (Portugal)",
    "pt-informal": "Português (Portugal, tu)",
    "pt-br": "Português (Brasil)",
    nl: "Nederlands (je)",
    "nl-formal": "Nederlands (u)",
    es: "Español (tú)",
    "es-formal": "Español (usted)",
  };
  // The files of each language folder, one per area of the app.
  var AREAS = ["core", "messages", "account", "settings", "library", "publish", "data", "help", "groups"];
  var packs = {}; // code → { name, strings }
  var loading = {}; // code → promise of its files having run
  var current = FALLBACK;
  var wanted = FALLBACK; // the language last asked for, which may still be loading
  var pending = Promise.resolve();
  var listeners = [];

  // meta.plural(n) names the plural category ("one" or "other") of a language;
  // the default is English's: only 1 is singular. French counts 0 as singular.
  // Calls for the same language add up: each one merges its strings in.
  function add(code, meta, strings) {
    var p = packs[code] || (packs[code] = { name: code, plural: null, strings: {} });
    if (meta && meta.name) p.name = meta.name;
    if (meta && meta.plural) p.plural = meta.plural;
    for (var key in strings) if (Object.prototype.hasOwnProperty.call(strings, key)) p.strings[key] = strings[key];
  }

  /**
   * Fetch a language's files (once), as classic scripts in order. Resolves even when a
   * file fails, so a missing translation only means English for its keys.
   */
  function load(code) {
    if (code === FALLBACK) return Promise.resolve();
    if (!loading[code]) {
      loading[code] = Promise.all(AREAS.map(function (area) {
        return new Promise(function (done) {
          var el = document.createElement("script");
          el.src = "locales/" + code + "/" + area + ".js";
          el.async = false; // run in order, core.js (which names the language) first
          el.onload = el.onerror = function () { done(); };
          document.head.appendChild(el);
        });
      }));
    }
    return loading[code];
  }

  function pluralOf(code, n) {
    var p = packs[code];
    return p && p.plural ? p.plural(n) : n === 1 ? "one" : "other";
  }

  function lookup(code, key) {
    var p = packs[code];
    return p && Object.prototype.hasOwnProperty.call(p.strings, key) ? p.strings[key] : undefined;
  }

  // The strings name shortcuts the Windows way (Ctrl+N, Strg+N). On the Mac the
  // same shortcuts take Command (shortcuts.js accepts either), except Ctrl+Tab,
  // so show them with the Mac's symbols: ⌘N, ⌃Tab, ⇧↩.
  var MAC = /Mac/.test(navigator.userAgent);
  function keys(text) {
    if (!MAC) return text;
    return text
      .replace(/\b(?:Ctrl|Strg)\+Tab\b/g, "⌃Tab")
      .replace(/\b(?:Ctrl|Strg)\+(\w)\b/g, "⌘$1")
      .replace(/\b(?:Ctrl|Strg)\+([+=-])/g, "⌘$1")
      .replace(/(?:Shift|Umschalt|Maj|Mayús)\+(?:Enter|Eingabe|Entrée|Intro)/g, "⇧↩");
  }

  function t(key, params) {
    return keys(raw(key, params));
  }

  function raw(key, params) {
    var text;
    if (params && typeof params.n === "number") {
      var plural = key + "." + pluralOf(current, params.n);
      text = lookup(current, plural);
      if (text === undefined) text = lookup(FALLBACK, plural);
    }
    if (text === undefined) text = lookup(current, key);
    if (text === undefined) text = lookup(FALLBACK, key);
    if (text === undefined) return key;
    if (!params) return text;
    return text.replace(/\{(\w+)\}/g, function (m, name) {
      return Object.prototype.hasOwnProperty.call(params, name) ? String(params[name]) : m;
    });
  }

  /** Does this language code (en, de, de-AT, …) have a translation? Returns its supported code or "". */
  function supported(code) {
    var full = String(code || "").toLowerCase().replace("_", "-");
    var known = function (c) { return Object.prototype.hasOwnProperty.call(LANGUAGES, c); };
    if (known(full)) return full;
    var base = full.split("-")[0];
    return known(base) ? base : "";
  }

  /** The operating system's language, as the webview reports it, or English. */
  function detect() {
    var prefs = (navigator.languages && navigator.languages.length ? navigator.languages : [navigator.language]) || [];
    for (var i = 0; i < prefs.length; i++) {
      var s = supported(prefs[i]);
      if (s) return s;
    }
    return FALLBACK;
  }

  /** Translate the static markup: data-i18n, and data-i18n-title / -placeholder / -aria-label. */
  function apply(root) {
    root = root || document;
    var map = [
      ["data-i18n", null],
      ["data-i18n-title", "title"],
      ["data-i18n-placeholder", "placeholder"],
      ["data-i18n-aria-label", "aria-label"],
    ];
    map.forEach(function (m) {
      root.querySelectorAll("[" + m[0] + "]").forEach(function (el) {
        var text = t(el.getAttribute(m[0]));
        if (m[1]) el.setAttribute(m[1], text);
        else el.textContent = text;
      });
    });
  }

  function use(next) {
    if (next === current) return;
    current = next;
    document.documentElement.lang = current;
    apply();
    listeners.forEach(function (fn) { try { fn(current); } catch (_) { /* a listener must not break the rest */ } });
  }

  /**
   * Switch to a language. One not loaded yet switches once its files have run (see
   * `ready`); until then the page stays in the language it was in. Returns the code.
   */
  function set(code) {
    var next = supported(code) || FALLBACK;
    wanted = next;
    pending = load(next).then(function () { if (wanted === next) use(next); });
    return next;
  }

  // Start fetching the browser's language now, alongside the rest of the page.
  load(detect());

  window.i18n = {
    add: add,
    t: t,
    keys: keys,
    set: set,
    apply: apply,
    detect: detect,
    supported: supported,
    lang: function () { return current; },
    /** Resolves once the language last passed to set() is in force. */
    ready: function () { return pending; },
    /** Every language as { code, name } (name in the language itself), loaded or not. */
    languages: function () {
      return Object.keys(LANGUAGES).map(function (code) { return { code: code, name: LANGUAGES[code] }; });
    },
    onChange: function (fn) { listeners.push(fn); },
  };
})();
