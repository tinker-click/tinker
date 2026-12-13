// Applies the saved theme before first paint. Every theme is an override of
// the base styles in css/, loaded from themes/<id>.css; "tinker" is the default.
// Loaded as a classic script from <head>; app.js drives it through window.tkThemes.
(function () {
  "use strict";
  var THEMES = [
    { id: "tinker", name: "Tinker.click", about: "Quiet editorial paper-and-ink look from tinker.click: warm cream, near-black ink, electric blue accent, the thinking orb." },
    { id: "minimal", name: "Minimal", about: "Quiet and spacious: soft white canvas, graphite ink, clear blue, frosted panels, pill buttons." },
    { id: "enterprise", name: "Enterprise", about: "Corporate and orderly: cool grey canvas, white panels, strong blue, square corners." },
    { id: "fintech", name: "Fintech", about: "Crisp polish: pale canvas, navy ink, blurple accent, soft shadows, aurora glow." },
    { id: "editorial", name: "Editorial", about: "Editorial restraint: warm parchment, forest-green ink, serif headlines, hairline rules." },
    { id: "sumi", name: "Sumi", about: "Ink on warm paper, one vermilion sun, a blossom branch." },
    { id: "bauhaus", name: "Bauhaus", about: "Cream stock, condensed capitals, mustard and pink blocks." },
    { id: "acid", name: "Acid", about: "Grey stock, black ink, acid chartreuse, halftone print." },
    { id: "bloom", name: "Bloom", about: "Cream, deep teal and coral, rounded type, a flat flower." },
    { id: "klee", name: "Paul Klee", about: "Linen-toned watercolour patchwork: ochre, terracotta, olive and teal." },
    { id: "wave", name: "Great Wave", about: "Woodblock print: Prussian blue, foam white, a dawn-peach sky." },
    { id: "ninth", name: "Ninth Wave", about: "Storm at sunrise: molten orange sky, golden sun, deep green sea." },
    { id: "picasso", name: "Picasso", about: "Cubist planes: saturated flats, heavy green outlines, a lilac-grey ground." },
    { id: "kandinsky", name: "Kandinsky", about: "Cream paper, black ink lines, vermilion, violet and yellow shapes." },
    { id: "sage", name: "Sage.is", about: "Clean Sage.is look: white and paper, ink-black text, Sage blue accent." },
    { id: "terracota", name: "Rich Terracota", about: "Warm cream, deep cocoa ink, terracotta accent and amber sun-glow." },
  ];
  var DEFAULT = "tinker";
  var KEY = "tenkts-theme";
  var link = null;

  // Themes the model made (create_theme): saved as specs, turned into CSS here.
  var CUSTOM_KEY = "tenkts-custom-themes";
  var customs = [];
  try {
    customs = JSON.parse(localStorage.getItem(CUSTOM_KEY) || "[]");
    if (!Array.isArray(customs)) customs = [];
  } catch (_) { customs = []; }
  var styleEl = null;
  function saveCustoms() {
    try { localStorage.setItem(CUSTOM_KEY, JSON.stringify(customs)); } catch (_) { /* storage unavailable */ }
  }
  function customById(id) {
    for (var i = 0; i < customs.length; i++) if (customs[i].id === id) return customs[i];
    return null;
  }
  // Themes other people on the server made public (ids "public-…"), kept so a
  // chosen one still applies at the next start before the server answers.
  var PUBLIC_KEY = "tenkts-public-themes";
  var publics = [];
  try {
    publics = JSON.parse(localStorage.getItem(PUBLIC_KEY) || "[]");
    if (!Array.isArray(publics)) publics = [];
  } catch (_) { publics = []; }
  function publicById(id) {
    for (var i = 0; i < publics.length; i++) if (publics[i].id === id) return publics[i];
    return null;
  }
  /** A theme turned into CSS here: one of the user's own, or someone else's public one. */
  function specById(id) { return customById(id) || publicById(id); }
  /** Can this spec be turned into CSS without breaking out of its rule? */
  var HEX = /^#[0-9a-fA-F]{3,8}$/;
  var PLAIN = /^[^{}<>;@\\]*$/;
  function validSpec(c, idPattern) {
    if (!c || !idPattern.test(c.id) || typeof c.name !== "string" || !c.name || !c.light || !c.dark) return false;
    if (!Object.keys(KEYS).every(function (k) { return HEX.test(c.light[k]) && HEX.test(c.dark[k]); })) return false;
    return [c.font, c.display_font, c.mono_font].every(function (f) { return typeof f === "string" && PLAIN.test(f); }) &&
      isFinite(c.radius) && (c.logo_opacity === undefined || c.logo_opacity === null || isFinite(c.logo_opacity));
  }
  var KEYS = { bg: "--bg", surface: "--surface", surface_2: "--surface-2", fg: "--fg", muted: "--muted", border: "--border", accent: "--accent", accent_fg: "--accent-fg", danger: "--danger" };
  function palette(p) {
    return Object.keys(KEYS).map(function (k) { return KEYS[k] + ":" + p[k] + ";"; }).join("") +
      "--fire:" + p.accent + ";--fire-2:color-mix(in srgb," + p.accent + " 60%,white);";
  }
  /** The brand mark in the bottom-right corner, like the art of the built-in themes. */
  function logoCss(c, sel) {
    if (!c.logo) return "";
    var url = /^data:image\/(png|jpeg|gif|webp|svg\+xml);base64,[A-Za-z0-9+\/=]+$/.test(c.logo) ? 'url("' + c.logo + '")' : "none";
    // Roomy box with its own padding, so the mark never touches the box edge or the window edge.
    return sel + " body::after{content:'';position:fixed;right:40px;bottom:40px;box-sizing:border-box;padding:24px;" +
      "width:min(560px,46vw);height:min(340px,34vh);pointer-events:none;z-index:0;" +
      "opacity:" + (c.logo_opacity || 0.9) + ";background:" + url + " no-repeat center bottom/contain;background-origin:content-box}" +
      "@media (max-width:960px){" + sel + " body::after{right:16px;bottom:16px;width:min(300px,60vw);height:min(180px,24vh)}}";
  }
  function customCss(c) {
    var sel = 'html[data-theme="' + c.id + '"]';
    var shadows = {
      none: ["none", "none"],
      soft: ["0 4px 24px rgba(0,0,0,.08)", "0 4px 24px rgba(0,0,0,.6)"],
      strong: ["0 8px 32px rgba(0,0,0,.25)", "0 8px 32px rgba(0,0,0,.75)"],
    }[c.shadow] || ["none", "none"];
    var r = c.radius + "px";
    return sel + "{" + palette(c.light) + "--shadow:" + shadows[0] + ";--font:" + c.font + ";--serif:" + c.display_font +
      ";--mono:" + c.mono_font + ";--slot-radius:" + (c.radius + 6) + "px}" +
      "@media (prefers-color-scheme: dark){" + sel + "{" + palette(c.dark) + "--shadow:" + shadows[1] + "}}" +
      sel + " #composer," + sel + " #card," + sel + " .choice," + sel + " #browser-view{border-radius:" + r + "}" +
      sel + " #card input," + sel + " #card .prompt-edit," + sel + " #browser-url," + sel + " .lib-list li," +
      sel + " .diff," + sel + " .md pre," + sel + " .actions button{border-radius:" + Math.min(c.radius, 14) + "px}" +
      sel + " #title," + sel + " h1," + sel + " h2{font-family:var(--serif)}" +
      sel + " #send," + sel + " .actions button.primary{background:var(--accent);color:var(--accent-fg)}" +
      sel + " :focus-visible{outline:3px solid color-mix(in srgb,var(--accent) 55%,transparent);outline-offset:2px}" +
      logoCss(c, sel);
  }
  // Corner art: the picture a theme draws with body::after. /art keeps per-theme
  // changes here and writes them into one <style> whose selector (with :root)
  // outranks the theme's own rules, wherever either sheet sits in <head>.
  var ART_KEY = "tenkts-art";
  var arts = {};
  try {
    arts = JSON.parse(localStorage.getItem(ART_KEY) || "{}");
    if (!arts || typeof arts !== "object" || Array.isArray(arts)) arts = {};
  } catch (_) { arts = {}; }
  var artEl = null;
  var CORNERS = { "bottom-right": ["bottom", "right"], "bottom-left": ["bottom", "left"], "top-right": ["top", "right"], "top-left": ["top", "left"] };
  var OPPOSITE = { top: "bottom", bottom: "top", left: "right", right: "left" };
  /** Raw declarations for one rule: no braces, at-rules, tags or escapes, so they stay inside it. */
  function safeArtCss(css) { return /^[^{}<>@\\]*$/.test(css || ""); }
  function num(v, lo, hi) { v = Number(v); return isFinite(v) ? Math.min(hi, Math.max(lo, v)) : null; }
  function artCss(id, a) {
    if (!a || !/^[a-z0-9-]+$/.test(id)) return "";
    var d = "";
    if (a.hidden) d += "display:none;";
    var c = CORNERS[a.corner];
    if (c) {
      // insetX/insetY: distance from the side and from the top or bottom; older saves have one inset for both.
      var x = (num(a.insetX != null ? a.insetX : a.inset, -400, 400) || 0) + "px";
      var y = (num(a.insetY != null ? a.insetY : a.inset, -400, 400) || 0) + "px";
      d += c[0] + ":" + y + ";" + c[1] + ":" + x + ";" +OPPOSITE[c[0]] + ":auto;" + OPPOSITE[c[1]] + ":auto;" +
        "background-position:" + c[1] + " " + c[0] + ";transform-origin:" + c[1] + " " + c[0] + ";";
    }
    var scale = num(a.scale, 0.1, 3);
    if (scale !== null && scale !== 1) d += "transform:scale(" + scale + ");";
    var opacity = num(a.opacity, 0, 1);
    if (opacity !== null) d += "opacity:" + opacity + ";";
    if (a.css && safeArtCss(a.css)) d += a.css.trim().replace(/;?$/, ";");
    return d ? 'html[data-theme="' + id + '"]:root body::after{' + d + "}" : "";
  }
  function renderArt(previewId, preview) {
    var css = "";
    var ids = Object.keys(arts);
    if (previewId && ids.indexOf(previewId) < 0) ids.push(previewId);
    ids.forEach(function (id) { css += artCss(id, id === previewId ? preview : arts[id]); });
    if (!artEl) {
      artEl = document.createElement("style");
      artEl.id = "tk-art";
      document.head.appendChild(artEl);
    }
    artEl.textContent = css;
  }
  renderArt();

  function known(id) {
    return THEMES.some(function (t) { return t.id === id; }) || !!specById(id);
  }
  function recall() {
    try { return localStorage.getItem(KEY) || ""; } catch (_) { return ""; }
  }
  var listeners = [];
  function emit() {
    listeners.slice().forEach(function (fn) { try { fn(); } catch (_) { /* a listener must not break the rest */ } });
  }
  function apply(id) {
    document.documentElement.setAttribute("data-theme", id);
    var custom = specById(id);
    if (!custom && styleEl) { styleEl.remove(); styleEl = null; }
    if (custom) {
      if (link) { link.remove(); link = null; }
      if (!styleEl) {
        styleEl = document.createElement("style");
        document.head.appendChild(styleEl);
      }
      styleEl.textContent = customCss(custom);
      restyle(styleEl.sheet);
      emit();
      return;
    }
    if (!link) {
      link = document.createElement("link");
      link.rel = "stylesheet";
      document.head.appendChild(link);
    }
    // Listeners run once the new sheet is in force (the capture-phase load
    // handler below has already applied the appearance mode to it).
    link.addEventListener("load", emit, { once: true });
    link.href = "themes/" + id + ".css";
  }

  // Appearance mode: "system" follows the OS; "light"/"dark" force it by
  // rewriting every `prefers-color-scheme: dark` media rule ("all" / "not all").
  var MODES = ["system", "light", "dark"];
  var MODE_KEY = "tenkts-mode";
  var DARK_QUERY = "(prefers-color-scheme: dark)";
  var mode = "system";
  try { mode = localStorage.getItem(MODE_KEY) || "system"; } catch (_) { /* storage unavailable */ }
  if (MODES.indexOf(mode) < 0) mode = "system";

  // Reduce motion: "system" follows the OS; "on"/"off" force it the same way, by
  // rewriting every `prefers-reduced-motion: reduce` media rule (css/motion.css
  // holds the one that stops animations, transitions and background blur).
  var MOTIONS = ["system", "on", "off"];
  var MOTION_KEY = "tenkts-motion";
  var MOTION_QUERY = "(prefers-reduced-motion: reduce)";
  var motion = "system";
  try { motion = localStorage.getItem(MOTION_KEY) || "system"; } catch (_) { /* storage unavailable */ }
  if (MOTIONS.indexOf(motion) < 0) motion = "system";

  function squash(q) { return q.replace(/\s+/g, ""); }
  /** What a rewritable media rule should say now: "all", "not all", or null for the OS's own answer. */
  function forced(query) {
    if (squash(query) === squash(DARK_QUERY)) return mode === "dark" ? "all" : mode === "light" ? "not all" : null;
    return motion === "on" ? "all" : motion === "off" ? "not all" : null;
  }
  function restyle(sheet) {
    var rules;
    try { rules = sheet.cssRules; } catch (_) { return; }
    for (var i = 0; i < rules.length; i++) {
      var r = rules[i];
      if (!r.media) continue;
      if (r.__tkQuery === undefined) {
        var q = squash(r.media.mediaText);
        if (q !== squash(DARK_QUERY) && q !== squash(MOTION_QUERY)) { r.__tkQuery = null; continue; }
        r.__tkQuery = r.media.mediaText;
      }
      if (r.__tkQuery === null) continue;
      r.media.mediaText = forced(r.__tkQuery) || r.__tkQuery;
    }
  }
  function applyMode() {
    var root = document.documentElement;
    root.setAttribute("data-mode", mode);
    root.style.colorScheme = mode === "system" ? "light dark" : mode;
    for (var i = 0; i < document.styleSheets.length; i++) restyle(document.styleSheets[i]);
  }

  // Public themes come from other people: only ones that are safe to turn into CSS.
  publics = publics.filter(function (c) { return validSpec(c, /^public-[a-z0-9-]+$/); });
  var current = known(recall()) ? recall() : DEFAULT;
  /** Back to the first built-in theme (the one in use was deleted or is no longer public). */
  function fallBack() {
    current = DEFAULT;
    apply(DEFAULT);
    try { localStorage.setItem(KEY, DEFAULT); } catch (_) { /* storage unavailable */ }
  }
  /** After the list of custom or public themes changed: restyle, or fall back if the theme in use is gone. */
  function refreshCurrent() {
    if (!known(current)) return fallBack();
    if (specById(current)) apply(current);
    else emit();
  }
  apply(current);
  applyMode();
  // Sheets arriving later (the css/ files, theme files) get the mode applied on load.
  document.addEventListener("load", function (e) {
    if (e.target && e.target.sheet) restyle(e.target.sheet);
  }, true);

  // In "system" mode the OS flips the media rules by itself; tell listeners.
  var darkMq = window.matchMedia && matchMedia(DARK_QUERY);
  if (darkMq && darkMq.addEventListener) {
    darkMq.addEventListener("change", function () { if (mode === "system") emit(); });
  }
  var motionMq = window.matchMedia && matchMedia(MOTION_QUERY);

  window.tkThemes = {
    modes: function () { return MODES.slice(); },
    mode: function () { return mode; },
    /** Whether the window is currently showing its dark appearance. */
    isDark: function () {
      return mode === "dark" || (mode === "system" && !!darkMq && darkMq.matches);
    },
    /** Run fn whenever the theme or appearance changes. */
    onChange: function (fn) { listeners.push(fn); },
    offChange: function (fn) { listeners = listeners.filter(function (f) { return f !== fn; }); },
    // `silent` skips the change notification (for temporary probing).
    setMode: function (m, silent) {
      if (MODES.indexOf(m) < 0) return false;
      mode = m;
      applyMode();
      try { localStorage.setItem(MODE_KEY, m); } catch (_) { /* storage unavailable */ }
      if (!silent) emit();
      return true;
    },
    motions: function () { return MOTIONS.slice(); },
    motion: function () { return motion; },
    /** Whether animations are reduced right now (forced on, or following the OS that asks for it). */
    reducedMotion: function () {
      return motion === "on" || (motion === "system" && !!motionMq && motionMq.matches);
    },
    setMotion: function (m) {
      if (MOTIONS.indexOf(m) < 0) return false;
      motion = m;
      for (var i = 0; i < document.styleSheets.length; i++) restyle(document.styleSheets[i]);
      try { localStorage.setItem(MOTION_KEY, m); } catch (_) { /* storage unavailable */ }
      return true;
    },
    /**
     * Every theme, each with its paint swatch (built-in: themes/<id>-swatch.svg, others: kept in
     * their spec): the built-in ones, the user's own (`custom`, `public` when shared), then other
     * people's public ones (`shared`, with `owner`).
     */
    list: function () {
      function swatch(c) { return /^data:image\/svg\+xml;base64,[A-Za-z0-9+\/=]+$/.test(c.swatch || "") ? c.swatch : null; }
      return THEMES.map(function (t) { return Object.assign({ swatch: "themes/" + t.id + "-swatch.svg" }, t); })
        .concat(customs.map(function (c) {
          return { id: c.id, name: c.name, about: c.about || "Custom theme.", custom: true, public: c.public === true, swatch: swatch(c) };
        }))
        .concat(publics.map(function (c) {
          return { id: c.id, name: c.name, about: c.about || "", shared: true, owner: String(c.owner_name || ""), swatch: swatch(c) };
        }));
    },
    /** Save a theme spec from create_theme (replacing one of the same name) and switch to it. */
    addCustom: function (spec) {
      var slug = String(spec.name).toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "") || "theme";
      var c = Object.assign({}, spec, { id: "custom-" + slug });
      var old = customById(c.id);
      if (old && old.public === true) c.public = true; // made again, it stays public (as on the server)
      customs = customs.filter(function (x) { return x.id !== c.id; }).concat([c]);
      saveCustoms();
      current = c.id;
      apply(c.id);
      try { localStorage.setItem(KEY, c.id); } catch (_) { /* storage unavailable */ }
      return c.id;
    },
    /** The custom themes, for saving them elsewhere. */
    customs: function () { return customs.slice(); },
    /**
     * Take the account's custom themes (kept on the server) in place of this
     * window's copy. A spec that could break out of its CSS rule is dropped.
     */
    replaceCustoms: function (list) {
      var next = (Array.isArray(list) ? list : []).filter(function (c) { return validSpec(c, /^custom-[a-z0-9-]+$/); });
      if (JSON.stringify(next) === JSON.stringify(customs)) return;
      customs = next;
      saveCustoms();
      refreshCurrent();
    },
    /**
     * Take the themes other people made public. If the one in use is gone
     * (deleted or made private), the first built-in theme comes back.
     */
    replacePublic: function (list) {
      var next = (Array.isArray(list) ? list : []).filter(function (c) { return validSpec(c, /^public-[a-z0-9-]+$/); });
      // The list comes without logos: one already here stays until the theme's own changes.
      next.forEach(function (c) {
        var old = publics.find(function (p) { return p.id === c.id; });
        if (!c.logo && c.logo_rev && old && old.logo && old.logo_rev === c.logo_rev) c.logo = old.logo;
      });
      if (JSON.stringify(next) === JSON.stringify(publics)) return;
      publics = next;
      try { localStorage.setItem(PUBLIC_KEY, JSON.stringify(publics)); } catch (_) { /* storage unavailable */ }
      refreshCurrent();
    },
    /** The public theme in use, when it has a logo that is not here yet. */
    publicLogoWanted: function () {
      var c = publics.find(function (p) { return p.id === current; });
      return c && c.logo_rev && !c.logo ? c.id : null;
    },
    /** Keep the logo of a public theme, fetched for when it is in use. */
    setPublicLogo: function (id, logo) {
      var c = publics.find(function (p) { return p.id === id; });
      if (!c) return;
      c.logo = logo;
      try { localStorage.setItem(PUBLIC_KEY, JSON.stringify(publics)); } catch (_) { /* storage unavailable */ }
      refreshCurrent();
    },
    /** Delete a custom theme; falls back to the default theme if it was in use. */
    removeCustom: function (id) {
      if (!customById(id)) return false;
      customs = customs.filter(function (x) { return x.id !== id; });
      saveCustoms();
      if (current === id) fallBack();
      return true;
    },
    current: function () { return current; },
    /** Corner-art changes for /art: {hidden, corner, insetX, insetY, scale, opacity, css}, kept per theme. */
    art: {
      corners: function () { return Object.keys(CORNERS); },
      get: function (id) { return Object.assign({}, arts[id] || {}); },
      validCss: safeArtCss,
      /** Show `a` for theme `id` without saving; preview(null) goes back to what is saved. */
      preview: function (id, a) { a ? renderArt(id, a) : renderArt(); },
      /** Save `a` for theme `id`; an empty or missing `a` restores the theme's own art. */
      save: function (id, a) {
        if (a && Object.keys(a).length) arts[id] = a;
        else delete arts[id];
        try { localStorage.setItem(ART_KEY, JSON.stringify(arts)); } catch (_) { /* storage unavailable */ }
        renderArt();
      },
    },
    set: function (id) {
      if (!known(id)) return false;
      var changed = id !== current;
      current = id;
      if (changed) apply(id);
      try { localStorage.setItem(KEY, id); } catch (_) { /* storage unavailable */ }
      return true;
    },
  };
})();
