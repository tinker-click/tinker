// Publishing the app on screen as a web page at tinker.click/<handle>/<name>.

import { call } from "./core/api.js";
import { errText, L } from "./core/i18n.js";
import { flash } from "./stage/layout.js";
import { front, isEmpty } from "./stage/tasks.js";
import { picker, showOverlay } from "./overlays.js";
import { webSignIn } from "./commands/signin.js";
import { ownerPub, pageSettings, publishSpace } from "./data/desktop.js";
import { input as messageBox } from "./core/dom.js";
import { setInput } from "./core/util.js";
import { makeFrame } from "./widgets/frames.js";
import { watchPreview } from "./widgets/bridge.js";
import { visitorBridge } from "./publish-preview.js";

const needsSignIn = (e) => /Sign in to your Tinker account/.test(String(e?.message ?? e));

const SLUG = /^[A-Za-z0-9_-]{1,60}$/;

/** What the pictures of one page may add up to when the server does not say (the backend
 * checks again, on the cleaned files). */
const PICTURE_LIMIT = 5 * 1024 * 1024;

/** An access code to suggest: easy to read out in a class (no 0/O, 1/l). */
const suggestCode = () => {
  const letters = "abcdefghjkmnpqrstuvwxyz23456789";
  const bytes = crypto.getRandomValues(new Uint8Array(6));
  return [...bytes].map((b) => letters[b % letters.length]).join("");
};

const CODE = /^.{4,40}$/u;

const mb = (n) => `${(n / 1024 / 1024).toFixed(n < 1024 * 1024 * 10 ? 1 : 0)} MB`;

/** What the dialogs need to know; signs in to the web account first when that is wanted. `null` when it ends there. */
async function loadStatus(task) {
  for (;;) {
    try {
      return await call("publish_status", { task });
    } catch (e) {
      if (!needsSignIn(e)) return void flash(errText(e), true);
      // Signed out of the web account: the sign-in card, then try again.
      const res = await webSignIn(false);
      if (!res) return null;
    }
  }
}

/** Why the app on screen can't be published or unpublished now, said in the message line; false when it can. */
function cantPublish() {
  const why = !(front.widget && front.widgetId) ? "msg.open_app_first"
    : front.busy ? "msg.still_working_short"
    : front.stats ? "publish.stats_never"
    : null;
  if (why) flash(L(why), true);
  return !!why;
}

/** /app-publish-to-web: Share > Publish to the web, typed. */
export const cmdPublish = () => cantPublish() || openPublish();

/** /app-make-interactive: Share > Make this app interactive, typed. */
export const cmdMakeInteractive = () => cantPublish() || askInteractive();

/** Put the request for shared data (a tinker-shared block) in the message box, for the owner to
 *  send as it is or change first: an app without one has no answers from visitors to publish. */
function askInteractive() {
  setInput(L("publish.interactive_prompt"));
  messageBox.focus();
  flash(L("publish.interactive_flash"));
}

/** /app-unpublish: Share > Unpublish, typed. */
export const cmdUnpublish = () => cantPublish() || unpublishCurrent();

/** The App menu's Unpublish: take down the page of the app on screen (the one named after it, else one you choose). */
export async function unpublishCurrent() {
  if (isEmpty(front) || front.busy) return;
  const status = await loadStatus(front.id);
  if (!status) return;
  if (!status.pages.length) return flash(L("publish.none_published"));
  let page = status.pages.find((p) => p.slug.toLowerCase() === status.suggested.toLowerCase());
  if (!page) {
    const slug = await picker({
      heading: L("publish.pick_title"),
      sub: L("publish.pick_sub"),
      items: status.pages.map((p) => ({ value: p.slug, label: p.title || p.slug, detail: p.slug })),
    });
    page = status.pages.find((p) => p.slug === slug);
    if (!page) return;
  }
  return confirmUnpublish(page);
}

/** Ask, then take `page` ({ slug, title, url, gun }) down. Resolves true when it was unpublished. */
export async function confirmUnpublish(page) {
  const shown = page.url || page.slug;
  // A page with shared data: it can go too, or be kept 30 days.
  const hasData = !!page.gun;
  let deleteData = false;
  const ok = await showOverlay("confirm", (card, close) => {
    card.innerHTML = `<div><h2></h2><p class="sub"></p></div>
      <div class="actions"><button type="button" class="cancel">${L("common.cancel")}<kbd>${L("help.k.esc")}</kbd></button>
      <button type="button" class="primary yes">${L("publish.unpublish")}<kbd>${L("help.k.enter")}</kbd></button></div>`;
    card.querySelector("h2").textContent = L("publish.confirm_unpublish", { title: page.title || page.slug });
    card.querySelector(".sub").textContent = L("publish.confirm_unpublish_note", { url: shown });
    if (hasData) {
      const label = document.createElement("label");
      label.className = "publish-check";
      const box = document.createElement("input");
      box.type = "checkbox";
      box.addEventListener("change", () => (deleteData = box.checked));
      label.append(box, document.createTextNode(L("publish.delete_shared")));
      card.querySelector(".sub").after(label);
    }
    card.querySelector(".cancel").addEventListener("click", () => close(false));
    const yes = card.querySelector(".yes");
    yes.addEventListener("click", () => close(true));
    yes.focus();
    return { onEnter: () => close(true), onEscape: () => close(false) };
  });
  if (!ok) return false;
  try {
    await call("unpublish_page", { slug: page.slug, deleteData });
    flash(L("publish.unpublished"));
    return true;
  } catch (e) {
    flash(errText(e), true);
    return false;
  }
}

export async function openPublish() {
  if (isEmpty(front) || front.busy) return;
  const task = front.id;
  let status = await loadStatus(task);
  while (status) {
    const next = await card(task, status);
    if (next === "interactive") return askInteractive();
    if (next === "reload") status = await call("publish_status", { task }).catch((e) => (flash(errText(e), true), null));
    else status = null;
  }
}

/** One screen of the dialog; resolves "reload" when the state on the server changed and the screen should be redrawn. */
function card(task, status) {
  return showOverlay("publish", (card, close) => {
    card.classList.add("wide-form", "publish");
    const h = (tag, cls, text) => {
      const el = document.createElement(tag);
      if (cls) el.className = cls;
      if (text != null) el.textContent = text;
      return el;
    };
    const actions = (...btns) => {
      const row = h("div", "actions");
      row.append(...btns);
      return row;
    };
    const button = (label, cls, fn) => {
      const b = h("button", cls, label);
      b.type = "button";
      b.addEventListener("click", fn);
      return b;
    };
    const msg = h("p", "publish-error");
    msg.setAttribute("role", "alert");
    msg.hidden = true;
    const fail = (e) => {
      msg.textContent = errText(e);
      msg.hidden = false;
    };

    const handlers = { onEscape: () => close(null) };
    (status.handle ? publishScreen : handleScreen)();
    return handlers;

    // ---- first time: choose the name your pages live under
    function handleScreen() {
      const head = h("div");
      head.append(h("h2", "", L("publish.handle_title")), h("p", "sub", L("publish.handle_note")));
      const input = h("input", "publish-input");
      input.type = "text";
      input.maxLength = 30;
      input.placeholder = L("publish.handle_placeholder");
      input.value = status.handle_suggestion || "";
      input.autocomplete = "off";
      input.spellcheck = false;
      const preview = h("p", "publish-url");
      const paint = () => (preview.textContent = `${status.site.replace(/^https?:\/\//, "")}/${input.value.trim().toLowerCase() || "…"}/`);
      input.addEventListener("input", paint);
      paint();
      const save = async () => {
        msg.hidden = true;
        try {
          await call("publish_set_handle", { handle: input.value });
          close("reload");
        } catch (e) {
          fail(e);
        }
      };
      card.replaceChildren(head, input, preview, msg, actions(button(L("common.cancel"), "cancel", () => close(null)), button(L("publish.handle_save"), "primary yes", save)));
      input.focus();
      input.select(); // typing replaces the suggestion
      handlers.onEnter = save;
    }

    // ---- the page name, and Publish
    function publishScreen() {
      const base = `${status.site.replace(/^https?:\/\//, "")}/${status.handle}/`;
      const head = h("div");
      head.append(h("h2", "", L("publish.title", { title: status.title })), h("p", "sub", L("publish.note")));
      const titleLabel = h("label", "publish-label", L("publish.page_title"));
      const titleInput = h("input", "publish-input");
      titleInput.type = "text";
      titleInput.maxLength = 120;
      titleInput.value = status.title;
      titleInput.placeholder = status.title;
      titleInput.autocomplete = "off";
      titleLabel.append(titleInput);
      const row = h("div", "publish-row");
      const prefix = h("span", "publish-prefix", base);
      const input = h("input", "publish-input");
      input.type = "text";
      input.maxLength = 60;
      input.value = status.suggested;
      input.autocomplete = "off";
      input.spellcheck = false;
      input.setAttribute("aria-label", L("publish.name"));
      row.append(prefix, input);
      const state = h("p", "publish-state");

      // The pictures the app's code names travel inside the page, so they are all included;
      // untick one to leave it out. They become public, which the note says.
      // Each picture by its key: a stored one, one from a shared folder or one from the web.
      // A server that keeps pictures takes more of them (`status.limit`).
      const limit = status.limit || PICTURE_LIMIT;
      const chosen = new Set(status.pictures.filter((p) => p.checked).map((p) => p.key));
      const pictureSize = () => status.pictures.filter((p) => chosen.has(p.key)).reduce((n, p) => n + (p.size || 0), 0);
      let pictureBox = null;
      const pictureTotal = h("p", "publish-state");
      if (status.pictures.length) {
        pictureBox = h("fieldset", "publish-pictures");
        pictureBox.append(h("legend", "", L("publish.pictures")), h("p", "publish-hint", L(status.choose ? "publish.pictures_choose" : "publish.pictures_note")));
        const list = h("div", "publish-picture-list");
        for (const p of status.pictures) {
          const row = h("label", "publish-picture" + (p.checked ? "" : " off"));
          const thumb = h("span", "publish-thumb");
          const img = h("img");
          img.alt = "";
          img.hidden = true;
          thumb.append(img);
          const text = h("span", "publish-picture-text");
          // A picture from the web has no size until it is fetched (for its thumbnail).
          const size = h("span", "publish-picture-size", p.size == null ? L("publish.picture_web") : mb(p.size));
          text.append(h("span", "publish-picture-name", p.name), size);
          text.title = p.name;
          const box = h("input");
          box.type = "checkbox";
          box.checked = p.checked;
          box.setAttribute("aria-label", p.name);
          box.addEventListener("change", () => {
            box.checked ? chosen.add(p.key) : chosen.delete(p.key);
            row.classList.toggle("off", !box.checked);
            paint();
          });
          row.append(thumb, text, box);
          list.append(row);
          // The thumbnail arrives after the card is up; a picture that will not show just has none.
          call("publish_picture_preview", { key: p.key }).then(
            (src) => {
              img.src = src;
              img.hidden = false;
              if (p.size == null) {
                const b64 = src.slice(src.indexOf(",") + 1);
                p.size = Math.floor((b64.length * 3) / 4) - (b64.endsWith("==") ? 2 : b64.endsWith("=") ? 1 : 0);
                size.textContent = mb(p.size);
                paint();
              }
            },
            () => {}
          );
        }
        pictureBox.append(list, pictureTotal);
      }
      // Pictures the app showed from shared folders or the web: a page cannot carry them yet.
      if (status.left_out) {
        if (!pictureBox) {
          pictureBox = h("fieldset", "publish-pictures");
          pictureBox.append(h("legend", "", L("publish.pictures")));
        }
        pictureBox.append(h("p", "publish-hint publish-left-out", L("publish.pictures_left_out", { n: status.left_out })));
      }
      // An app that takes answers from its visitors (its tinker-shared block): what each
      // collection lets them do, whether they may send any now, and an optional access code.
      const shared = status.shared;
      let sharedBox = null;
      let openBox = null;
      let codeInput = null;
      const codeError = h("p", "publish-error");
      if (shared) {
        sharedBox = h("fieldset", "publish-pictures publish-shared");
        sharedBox.append(h("legend", "", L("publish.shared")));
        if (shared.error) {
          sharedBox.append(h("p", "publish-error", L("publish.shared_error", { error: shared.error })));
        } else {
          sharedBox.append(h("p", "publish-hint", L("publish.shared_note")));
          const list = h("ul", "publish-shared-list");
          for (const [name, c] of Object.entries(shared.collections)) {
            const kind =
              c.write === "members" || c.read === "members"
                ? "members"
                : c.write === "owner"
                  ? c.read === "public" ? "owner" : "owner_private"
                  : c.read === "public" ? "public" : "private";
            // The sentence comes whole from the locale; only the name in it stands out.
            const [before, after] = L("publish.shared_" + kind, { name: "\0", n: c.perVisitor }).split("\0");
            const item = h("li");
            item.append(before, h("strong", "", name), after);
            list.append(item);
          }
          const openLabel = h("label", "publish-toggle");
          openBox = h("input", "switch");
          openBox.type = "checkbox";
          openBox.setAttribute("role", "switch");
          openBox.checked = true;
          openLabel.append(h("span", "", L("publish.shared_open")), openBox);
          const codeLabel = h("label", "publish-label", L("publish.shared_code"));
          codeLabel.htmlFor = "publish-code";
          const codeRow = h("div", "publish-row");
          codeInput = h("input", "publish-input");
          codeInput.id = "publish-code";
          codeInput.type = "text";
          codeInput.maxLength = 40;
          codeInput.autocomplete = "off";
          codeInput.spellcheck = false;
          codeInput.addEventListener("input", () => paint());
          const suggest = button(L("publish.shared_suggest"), "publish-suggest", () => ((codeInput.value = suggestCode()), paint()));
          codeRow.append(codeInput, suggest);
          const codeBox = h("div", "publish-code");
          codeBox.append(codeLabel, codeRow, h("p", "publish-hint", L("publish.shared_code_note")), codeError);
          // The rules are the app's: changing them is a request like any other.
          sharedBox.append(list, h("p", "publish-hint", L("publish.shared_rules_note")), openLabel, codeBox);
        }
      } else {
        // No shared data: the page can't take answers until the app asks for some.
        sharedBox = h("fieldset", "publish-pictures publish-shared");
        sharedBox.append(
          h("legend", "", L("publish.shared")),
          h("p", "publish-hint", L("publish.interactive_hint")),
          button(L("publish.interactive_button"), "publish-suggest", () => close("interactive"))
        );
      }
      // The settings of the page with the name typed, from its space: kept when publishing it
      // again. They arrive after the card is up; what the owner typed meanwhile wins.
      let settingsFor = null;
      let touched = false;
      if (codeInput) {
        codeInput.addEventListener("input", () => (touched = true));
        openBox.addEventListener("change", () => (touched = true));
      }
      const loadSettings = () => {
        const there = exists();
        const key = there ? there.slug.toLowerCase() : "";
        if (!codeInput || settingsFor === key) return;
        settingsFor = key;
        touched = false;
        codeInput.value = "";
        openBox.checked = true;
        if (!there?.gun) return;
        pageSettings(there.gun)
          .then((got) => {
            if (!got || settingsFor !== key || touched || !card.isConnected) return;
            codeInput.value = got.code || "";
            openBox.checked = got.open !== false;
            paint();
          })
          .catch(() => {}); // offline: the owner types them again
      };
      const unpublish = button(L("publish.unpublish"), "danger", async () => {
        msg.hidden = true;
        const there = exists();
        // Shared data: ask whether it goes too.
        if (there?.gun) {
          if (await confirmUnpublish(there)) close(null);
          return;
        }
        try {
          await call("unpublish_page", { slug: input.value.trim() });
          flash(L("publish.unpublished"));
          close(null);
        } catch (e) {
          fail(e);
        }
      });
      const yes = button(L("publish.publish"), "primary yes", () => go());
      const exists = () => status.pages.find((p) => p.slug.toLowerCase() === input.value.trim().toLowerCase());

      const paint = () => {
        const name = input.value.trim();
        const there = exists();
        const over = pictureSize() > limit;
        loadSettings();
        const code = codeInput ? codeInput.value.trim() : "";
        const badCode = !!code && !CODE.test(code);
        codeError.textContent = badCode ? L("publish.shared_bad_code") : "";
        yes.disabled = !SLUG.test(name) || over || badCode || !!shared?.error;
        pictureTotal.textContent = !chosen.size
          ? ""
          : over
            ? L("publish.pictures_over", { size: mb(pictureSize()), limit: mb(limit) })
            : L("publish.pictures_total", { n: chosen.size, size: mb(pictureSize()) });
        pictureTotal.classList.toggle("publish-error", over);
        yes.textContent = L(there ? "publish.update" : "publish.publish");
        unpublish.hidden = !there;
        state.textContent = !name || SLUG.test(name) ? (there ? L("publish.replaces") : "") : L("publish.bad_name");
      };
      input.addEventListener("input", paint);
      const go = async () => {
        const name = input.value.trim();
        if (!SLUG.test(name) || yes.disabled) return;
        yes.disabled = true;
        msg.hidden = true;
        try {
          const pictures = [...chosen];
          const settings = codeInput ? { code: codeInput.value.trim(), open: openBox.checked } : {};
          // Shared data on GUN: the server pins the space under the owner's key, then the
          // page's rules, access code and whether it takes answers go into the space from here
          // (docs/GUN-SHARED-DATA-DESIGN.md).
          const collections = status.gun && status.shared?.collections;
          const gunOwner = collections ? await ownerPub() : null;
          const page = await call("publish_current_app", { task, slug: name, title: titleInput.value, pictures, gunOwner });
          if (page.gun && page.app)
            await publishSpace({ uid: page.app, collections, open: settings.open !== false, code: settings.code ?? "" });
          done(page, settings.code);
        } catch (e) {
          fail(e);
          paint();
        }
      };
      // Preview as a visitor: the page as Publish would send it, with the pictures ticked now,
      // answered the way the site answers it. What the app asks for and the page cannot give
      // is listed as it happens; Back returns to the dialog as it was.
      const showPreview = async () => {
        msg.hidden = true;
        let page;
        try {
          page = await call("publish_preview", { task, pictures: [...chosen], kept: !!status.kept });
        } catch (e) {
          return fail(e);
        }
        const shares = !!shared?.collections;
        const top = h("div");
        top.append(h("h2", "", L("publish.preview_title")), h("p", "sub", L("publish.preview_note")));
        const report = h("div", "publish-preview-report");
        report.setAttribute("aria-live", "polite");
        const errors = [];
        let visitor = null;
        const paintReport = () => {
          const missed = visitor ? visitor.missed() : {};
          const kinds = Object.keys(missed);
          const nodes = [];
          if (!kinds.length && !errors.length) nodes.push(h("p", "publish-hint", L("publish.preview_ok")));
          if (kinds.length) {
            nodes.push(h("p", "publish-hint", L("publish.preview_missing")));
            const ul = h("ul", "publish-shared-list");
            for (const k of kinds) {
              const li = h("li");
              li.append(h("strong", "", L(`publish.miss.${k}`)), document.createTextNode(` · ${L("publish.preview_times", { n: missed[k] })}`));
              ul.append(li);
            }
            nodes.push(ul);
          }
          if (errors.length) nodes.push(h("p", "publish-error", L("publish.preview_errors", { n: errors.length, first: errors[0] })));
          if (shares) nodes.push(h("p", "publish-hint", L("publish.preview_shared")));
          report.replaceChildren(...nodes);
        };
        visitor = visitorBridge(page, shares, paintReport);
        const frame = makeFrame(page.id, L("publish.preview_frame"));
        frame.addEventListener("load", () => requestAnimationFrame(() => frame.classList.add("ready")), { once: true });
        const unwatch = watchPreview(frame, {
          bridge: visitor.bridge,
          onError: (message) => {
            errors.push(String(message).slice(0, 200));
            paintReport();
          },
        });
        const box = h("div", "publish-preview-frame");
        box.append(frame);
        const back = () => {
          unwatch();
          card.classList.remove("wide");
          handlers.onEscape = () => close(null);
          handlers.onEnter = go;
          card.replaceChildren(...parts);
          paint();
          previewButton.focus();
        };
        const backButton = button(L("publish.preview_back"), "primary", back);
        paintReport();
        card.classList.add("wide");
        card.replaceChildren(top, box, report, actions(backButton));
        handlers.onEscape = back;
        handlers.onEnter = null;
        backButton.focus();
      };
      const previewButton = button(L("publish.preview"), "publish-preview-button", showPreview);
      const parts = [head, titleLabel, row, state];
      if (pictureBox) parts.push(pictureBox);
      if (sharedBox) parts.push(sharedBox);
      parts.push(msg, actions(previewButton, button(L("common.cancel"), "cancel", () => close(null)), unpublish, yes));
      card.replaceChildren(...parts);
      paint();
      input.focus();
      input.select();
      handlers.onEnter = go;
    }

    // ---- published: the address
    function done(page, code) {
      const head = h("div");
      head.append(h("h2", "", L("publish.done")), h("p", "sub", L("publish.done_note")));
      if (code) head.append(h("p", "sub", L("publish.done_code", { code })));
      const link = h("input", "publish-input");
      link.type = "text";
      link.readOnly = true;
      link.value = page.url;
      const copy = button(L("publish.copy"), "primary yes", async () => {
        try {
          await navigator.clipboard.writeText(page.url);
          flash(L("publish.copied"));
        } catch {
          link.select();
        }
      });
      const open = button(L("published.browser"), "", () =>
        call("open_in_system_browser", { url: page.url }).catch((e) => flash(errText(e), true)),
      );
      open.title = L("published.browser.title");
      card.replaceChildren(head, link, actions(button(L("common.close"), "cancel", () => close(null)), open, copy));
      link.select();
      copy.focus();
      handlers.onEnter = () => copy.click();
    }
  });
}
