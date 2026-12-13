// Lets the host page run in a plain browser, against `tenkts-server` instead of Tauri
// (`server/src/web/`). A classic script, loaded before `app.js`, because `js/core/api.js`,
// `js/core/widget-src.js`, `js/menu.js`, `js/commands/prompts-show.js` and
// `js/stage/tasks.js` all read `window.__TAURI__` while their modules evaluate.
//
// Inside the desktop app `window.__TAURI__` is already there and this file does nothing,
// so `ui/index.html` is the same page on both.
//
// Only the demo's commands are answered (see `web/mod.rs`); the rest reject with
// `not_on_web`, which the UI shows as an ordinary failure. The ones that ask the desktop
// for something a browser has itself, or has no use for, are answered here.
(function () {
  "use strict";
  if (window.__TAURI__) return;

  const HOST = "/v1/host/";

  /** The session token, fetched by `get_session_token` as the desktop does. */
  let token = "";

  /**
   * The host generated apps are served under, as the server named it on the first call
   * (`TENKTS_WEB_APP_HOST`). Empty means `widget.<this page's host>`.
   */
  let appHost = "";

  // ---------------------------------------------------------------- commands answered here

  /** Nothing to do in a browser; the UI only checks that the call did not throw. */
  const nothing = () => null;

  // `js/core/api.js` replaces `window.confirm` with the dialog command below before
  // anything calls it, so keep the real one to answer that command with.
  const nativeConfirm = window.confirm.bind(window);

  const here = {
    // The tray, the updater and the desktop widgets have no browser counterpart.
    set_tray_labels: nothing,
    desktop_widget_theme: nothing,
    desktop_widget_add: () => {
      throw "not_on_web";
    },
    // Nothing to update: the page is served by the server it talks to.
    check_update: () => null,
    can_install_update: () => false,
    // `notify_turn_end` and `notify_inbox` are falsy here, so the UI flashes in the page
    // instead (`js/inbox-watch.js`).
    notify_turn_end: () => false,
    notify_inbox: () => false,
    // No keychain and no startup password: the vault is never locked.
    vault_status: () => ({ locked: false, mode: "keychain" }),
    // The debug window, the prompts window and the native menu are not in the demo.
    open_debug: nothing,
    open_menu: nothing,
    set_app_mode: nothing,
    prompts_window_open: nothing,
    prompts_window_close: nothing,
    prompts_window_dismiss: nothing,
    quit: nothing,
    report_error: (args) => {
      console.warn("tinker:", args && args.message, args && args.context);
      return null;
    },
    toggle_fullscreen: async () => {
      if (document.fullscreenElement) {
        await document.exitFullscreen();
        return false;
      }
      await document.documentElement.requestFullscreen();
      return true;
    },
    open_link: (args) => {
      window.open(args.url, "_blank", "noopener");
      return null;
    },
    open_email: (args) => {
      window.open(args.url, "_blank", "noopener");
      return null;
    },
    // The UI's `confirm()`: "Ok" means yes, anything else no.
    "plugin:dialog|message": (args) => {
      if (args.buttons !== "OkCancel") {
        window.alert(args.message);
        return "Ok";
      }
      return nativeConfirm(args.message) ? "Ok" : "Cancel";
    },
  };
  here.open_in_system_browser = here.open_link;

  // ---------------------------------------------------------------- invoke

  /**
   * `POST /v1/host/<cmd>` with the arguments as the body. Rejects with the server's
   * message as a string, which is what `rawErr()` in `js/core/api.js` reads.
   */
  async function invoke(cmd, args, options) {
    const own = here[cmd];
    if (own) return own(args || {});
    const headers = (options && options.headers) || {};
    const bytes = args instanceof Uint8Array || args instanceof ArrayBuffer;
    const res = await fetch(HOST + encodeURIComponent(cmd), {
      method: "POST",
      headers: bytes
        ? { "content-type": "application/octet-stream", ...headers }
        : { "content-type": "application/json", ...headers },
      body: bytes ? args : JSON.stringify(args || {}),
    });
    const text = await res.text();
    let body = null;
    try {
      body = text ? JSON.parse(text) : null;
    } catch {
      body = text;
    }
    if (!res.ok) throw typeof body === "string" ? body : (body && body.error) || res.statusText;
    if (cmd === "get_session_token" && typeof body === "string") {
      token = body;
      appHost = res.headers.get("x-tinker-app-host") || "";
    }
    return body;
  }

  /**
   * Where a generated app's page is served from: its own `<id>.widget.<host>` origin, as
   * the desktop serves `widget://<id>.localhost/<id>`. The string holds neither
   * `"://widget.localhost/"` nor `"widget://localhost/"`, so the two replacements in
   * `js/core/widget-src.js` leave it alone.
   */
  function convertFileSrc(id, scheme) {
    if (scheme !== "widget") return id;
    const { protocol, hostname, port } = window.location;
    const at = port ? `:${port}` : "";
    return `${protocol}//${id}.${appHost || `widget.${hostname}`}${at}/${id}`;
  }

  // ---------------------------------------------------------------- events

  /** Handlers by event name (`agent://render`, `approval://request`, …). */
  const handlers = new Map();
  let stream = null;

  /** One `EventSource` for every event the backend emits; `{event, payload}` per message. */
  function connect() {
    if (stream) return;
    stream = new EventSource(HOST + "events");
    stream.onmessage = (e) => {
      let msg;
      try {
        msg = JSON.parse(e.data);
      } catch {
        return;
      }
      for (const fn of handlers.get(msg.event) || []) {
        try {
          fn({ event: msg.event, payload: msg.payload });
        } catch (err) {
          console.warn("tinker: handler for", msg.event, err);
        }
      }
    };
    // The browser reconnects by itself; say so once rather than on every retry.
    stream.onerror = () => console.warn("tinker: the event stream dropped; reconnecting");
  }

  async function listen(name, fn) {
    connect();
    const list = handlers.get(name) || [];
    list.push(fn);
    handlers.set(name, list);
    return () => {
      const at = (handlers.get(name) || []).indexOf(fn);
      if (at >= 0) handlers.get(name).splice(at, 1);
    };
  }

  // ---------------------------------------------------------------- the native menu bar

  // `js/menu.js` builds the menu and hands it to the window. There is no menu bar in a
  // browser, so the items are collected and dropped; the slash commands do the same work.
  class Stub {
    static async new(options) {
      return new Stub(options);
    }
    constructor(options) {
      // Keep what the caller set (`id`, `text`, …) but never let an option shadow a
      // method: a submenu is made with `items`, which would hide `items()` below.
      for (const [key, value] of Object.entries(options || {})) {
        if (!(key in Stub.prototype)) this[key] = value;
      }
    }
    async append() {}
    // `js/menu.js` rebuilds the Recent and Themes submenus from what is in them.
    async items() {
      return [];
    }
    async remove() {}
    async setAsAppMenu() {}
    async setAsWindowMenu() {}
    async setEnabled() {}
    async setChecked() {}
    async setText() {}
    async popup() {}
  }

  window.__TAURI__ = {
    core: { invoke, convertFileSrc },
    event: { listen, emitTo: async () => {} },
    menu: {
      Menu: Stub,
      Submenu: Stub,
      MenuItem: Stub,
      CheckMenuItem: Stub,
      PredefinedMenuItem: Stub,
    },
    window: {
      getCurrentWindow: () => ({
        setTitle: async (t) => {
          document.title = t;
        },
      }),
    },
  };
})();
