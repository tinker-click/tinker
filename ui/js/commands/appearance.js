// /theme and /art.

import { overlay } from "../core/dom.js";
import { errText, L } from "../core/i18n.js";
import { esc } from "../core/util.js";
import { flash } from "../stage/layout.js";
import { status } from "../core/api.js";
import { deleteCustomTheme, loadPublicThemes, setThemePublic } from "../custom-themes.js";
import { showOverlay } from "../overlays.js";

/** A theme's one-line description in the current language (custom themes keep their own). */
const themeAbout = (t) => {
  const key = `theme.${t.id}.about`;
  const text = L(key);
  return text === key ? t.about : text;
};

/** What the theme picker returns when its corner-art button is clicked. */
const OPEN_ART = Symbol("art");
const ART_ICON = `<svg data-sf="photo" viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="3" y="3" width="18" height="18" rx="2"/><circle cx="9" cy="9" r="2"/><path d="m21 15-3.1-3.1a2 2 0 0 0-2.8 0L6 21"/></svg>`;
const CHEVRON = `<svg data-sf="chevron.right" viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m9 18 6-6-6-6"/></svg>`;

/**
 * The /theme card: on the left the built-in themes and the user's own (each of those
 * can be made public, or private again, and deleted); on the right the themes other
 * people made public, fetched afresh each time. Answers the chosen id, OPEN_ART or null.
 */
function themeCard() {
  return showOverlay("picker", (card, closeCard, signal) => {
    const close = (value) => {
      window.tkThemes.offChange(redraw);
      closeCard(value);
    };
    card.classList.add("themes");
    card.innerHTML = `<div><h2></h2></div>
      <div class="theme-cols">
        <section><h3>${esc(L("theme.yours"))}</h3><ul class="list" role="listbox"></ul></section>
        <section><h3>${esc(L("theme.public_heading"))}</h3><p class="note"></p><ul class="list" role="listbox"></ul></section>
      </div>
      <div class="picker-extra"></div>
      <div class="foot">${esc(L("picker.foot"))}</div>`;
    card.querySelector("h2").textContent = L("theme.heading");
    const [mineEl, sharedEl] = card.querySelectorAll(".theme-cols .list");
    const note = card.querySelector(".theme-cols .note");
    const onServer = !!status?.auth?.required;
    let loaded = false;
    let failed = false;
    let busy = false; // a make-public request is on its way
    let shown = [];
    let sel = -1;

    const row = (t, i) => {
      const li = document.createElement("li");
      li.className = i === sel ? "sel" : "";
      li.setAttribute("role", "option");
      li.setAttribute("aria-selected", String(t.id === window.tkThemes.current()));
      li.innerHTML = `<span class="label"><span class="name"></span><span class="detail"></span></span><span class="check"></span>`;
      li.querySelector(".name").textContent = t.name;
      li.querySelector(".detail").textContent = themeAbout(t);
      if (t.owner) {
        const by = document.createElement("span");
        by.className = "detail by";
        by.textContent = L("theme.by", { name: t.owner });
        li.querySelector(".name").after(by);
      }
      li.querySelector(".check").textContent = t.id === window.tkThemes.current() ? "✓" : "";
      if (t.swatch) {
        const img = document.createElement("img");
        img.className = "swatch";
        img.alt = "";
        img.src = t.swatch;
        li.prepend(img);
      }
      if (t.custom && onServer) {
        const pub = document.createElement("button");
        pub.type = "button";
        pub.className = "publish" + (t.public ? " on" : "");
        pub.textContent = L(t.public ? "theme.unpublish" : "theme.publish");
        pub.title = L(t.public ? "theme.unpublish_hint" : "theme.publish_hint");
        pub.disabled = busy;
        pub.addEventListener("click", async (e) => {
          e.stopPropagation();
          busy = true;
          render();
          try {
            await setThemePublic(t.id, !t.public);
            flash(L(t.public ? "theme.unpublished" : "theme.published", { name: t.name }));
          } catch (err) {
            flash(errText(err), true);
          }
          busy = false;
          render();
        });
        li.append(pub);
      }
      if (t.custom) {
        const x = document.createElement("button");
        x.type = "button";
        x.className = "remove";
        x.textContent = "✕";
        x.title = L("picker.delete", { label: t.name });
        x.setAttribute("aria-label", L("picker.delete", { label: t.name }));
        x.addEventListener("click", (e) => {
          e.stopPropagation();
          deleteCustomTheme(t.id);
          render();
        });
        li.append(x);
      }
      li.addEventListener("click", () => close(t.id));
      li.addEventListener("mousemove", () => {
        if (sel !== i) {
          sel = i;
          render();
        }
      });
      return li;
    };

    function render() {
      const all = window.tkThemes.list();
      const mine = all.filter((t) => !t.shared);
      const shared = all.filter((t) => t.shared);
      shown = [...mine, ...shared];
      if (sel < 0) sel = Math.max(0, shown.findIndex((t) => t.id === window.tkThemes.current()));
      sel = Math.min(sel, shown.length - 1);
      mineEl.replaceChildren(...mine.map((t, i) => row(t, i)));
      sharedEl.replaceChildren(...shared.map((t, i) => row(t, mine.length + i)));
      note.textContent = !onServer ? L("theme.public_needs_server")
        : shared.length ? (failed ? L("theme.public_offline") : "")
        : !loaded ? L("theme.public_loading")
        : L(failed ? "theme.public_offline" : "theme.public_none");
      note.hidden = !note.textContent;
      card.querySelector("li.sel")?.scrollIntoView({ block: "nearest" });
    }

    // The art button, as the picker had it.
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "art-open";
    btn.innerHTML = `${ART_ICON}<span><strong></strong><small></small></span>${CHEVRON}`;
    btn.querySelector("strong").textContent = L("art.heading");
    btn.querySelector("small").textContent = L("cmd./art");
    btn.addEventListener("click", () => close(OPEN_ART));
    card.querySelector(".picker-extra").append(btn);

    // Lists change under the card (a public theme fetched, deleted or published): redraw.
    function redraw() { render(); }
    window.tkThemes.onChange(redraw);

    const mineCount = () => shown.filter((t) => !t.shared).length;
    card.tabIndex = -1;
    card.addEventListener("keydown", (e) => {
      if (!shown.length || e.target.closest?.("button")) return;
      const n = mineCount();
      if (e.key === "ArrowDown") sel = (sel + 1) % shown.length;
      else if (e.key === "ArrowUp") sel = (sel - 1 + shown.length) % shown.length;
      else if (e.key === "ArrowRight" && sel < n && shown.length > n) sel = n;
      else if (e.key === "ArrowLeft" && sel >= n) sel = 0;
      else return;
      e.preventDefault();
      render();
    }, { signal });
    render();
    card.focus();
    if (onServer) {
      loadPublicThemes().then((ok) => {
        loaded = true;
        failed = !ok;
        redraw();
      });
    }
    const inExtra = () => card.querySelector(".picker-extra")?.contains(document.activeElement);
    return { onEnter: () => !inExtra() && shown[sel] && close(shown[sel].id), onEscape: () => close(null) };
  });
}

export async function cmdTheme(arg) {
  const del = /^(?:delete|remove)\s+(.+)$/i.exec((arg || "").trim());
  if (del) {
    const want = del[1].trim().toLowerCase();
    const hit = window.tkThemes.list().find((t) => t.custom && (t.id === want || t.name.toLowerCase() === want || t.id === `custom-${want}`));
    if (!hit) return flash(L("theme.none_custom"), true);
    deleteCustomTheme(hit.id);
    return flash(L("theme.deleted", { name: hit.name }));
  }
  const themes = window.tkThemes.list();
  let id = arg && themes.find((t) => t.id === arg.trim().toLowerCase())?.id;
  if (arg && !id) return flash(L("theme.unknown", { list: themes.map((t) => t.id).join(", ") }), true);
  if (!id) {
    id = await themeCard();
    if (id === OPEN_ART) return cmdArt();
  }
  if (!id) return;
  window.tkThemes.set(id);
  flash(L("theme.set", { name: themes.find((t) => t.id === id).name }));
}

/** /art: move, resize, fade or hide the current theme's corner art (body::after), with a live preview. */
export async function cmdArt() {
  const art = window.tkThemes.art;
  const id = window.tkThemes.current();
  const theme = window.tkThemes.list().find((t) => t.id === id);
  let a = art.get(id);
  const saved = JSON.stringify(a);
  await showOverlay("art", (card, close) => {
    // See-through while editing, so the art can be judged against the real screen.
    overlay.classList.add("see-through");
    const done = (v) => (overlay.classList.remove("see-through"), close(v));
    card.classList.add("art");
    const slider = (key, cls, min, max, step) => `<label class="setting-row art-slider"><span class="art-lbl"><strong>${L(key)}</strong><b class="art-val"></b></span>` +
      `<input type="range" class="${cls}" min="${min}" max="${max}" step="${step}"></label>`;
    card.innerHTML = `<div><h2>${L("art.heading")}</h2><p class="sub"></p></div>
      <p class="note art-none" hidden>${L("art.none")}</p>
      <section class="set-group art-ctl"><div class="set-box">
        <label class="toggle"><input type="checkbox" class="art-show"><span><strong>${L("art.show")}</strong></span></label>
        <label class="setting-row"><span><strong>${L("art.corner")}</strong></span><select class="art-corner">${art.corners().map((c) =>
          `<option value="${c}">${L("art.corner." + c)}</option>`).join("")}</select></label>
      </div></section>
      <section class="set-group art-ctl">
        <div class="art-head"><h3>${L("art.distance")}</h3><label class="art-sync-lbl"><input type="checkbox" class="art-sync">${L("art.inset_sync")}</label></div>
        <div class="set-box">${slider("art.inset_x", "art-inset-x", -200, 200, 1)}${slider("art.inset_y", "art-inset-y", -200, 200, 1)}</div>
      </section>
      <section class="set-group art-ctl"><div class="set-box">
        ${slider("art.size", "art-scale", 10, 300, 5)}${slider("art.opacity", "art-opacity", 0, 100, 1)}
      </div></section>
      <section class="set-group art-ctl"><h3>${L("art.css")}</h3>
        <textarea class="prompt-edit art-css" rows="2" spellcheck="false" placeholder="filter: grayscale(1);"></textarea>
      </section>
      <p class="err" hidden></p>
      <div class="actions">
        <button type="button" class="reset">${L("art.reset")}</button>
        <button type="button" class="cancel">${L("common.cancel")}</button>
        <button type="button" class="primary save">${L("common.save")}</button>
      </div>`;
    card.querySelector(".sub").textContent = theme?.name || id;
    const $c = (s) => card.querySelector(s);
    const show = $c(".art-show"), corner = $c(".art-corner"), insetX = $c(".art-inset-x"), insetY = $c(".art-inset-y"), sync = $c(".art-sync");
    const scale = $c(".art-scale"), opacity = $c(".art-opacity"), css = $c(".art-css"), err = $c(".err");
    const label = (input, text) => (input.closest("label").querySelector(".art-val").textContent = text);

    // Controls start from what is on screen: the theme's art plus any saved changes.
    const fill = () => {
      const cs = getComputedStyle(document.body, "::after");
      const has = !!a.hidden || (cs.content !== "none" && cs.content !== "normal" && cs.backgroundImage !== "none");
      $c(".art-none").hidden = has;
      for (const el of card.querySelectorAll(".art-ctl")) el.hidden = !has;
      show.checked = !a.hidden;
      corner.value = a.corner || "bottom-right";
      const [side, edge] = corner.value.split("-"); // e.g. bottom, right
      insetX.value = a.insetX ?? a.inset ?? Math.round(parseFloat(cs[edge]) || 0);
      insetY.value = a.insetY ?? a.inset ?? Math.round(parseFloat(cs[side]) || 0);
      sync.checked = insetX.value === insetY.value;
      scale.value = Math.round((a.scale ?? 1) * 100);
      opacity.value = Math.round((a.opacity ?? (parseFloat(cs.opacity) || 1)) * 100);
      css.value = a.css || "";
      label(insetX, `${insetX.value}px`);
      label(insetY, `${insetY.value}px`);
      label(scale, `${scale.value}%`);
      label(opacity, `${opacity.value}%`);
    };
    const preview = () => {
      const ok = art.validCss(css.value);
      err.textContent = ok ? "" : L("art.bad_css");
      err.hidden = ok;
      art.preview(id, ok ? a : { ...a, css: "" });
    };
    show.addEventListener("change", () => ((a.hidden = !show.checked || undefined), preview()));
    // With the two distances synced, moving either slider moves the other.
    const place = (moved) => {
      if (sync.checked && moved) (moved === insetX ? insetY : insetX).value = moved.value;
      a.corner = corner.value;
      a.insetX = +insetX.value;
      a.insetY = +insetY.value;
      a.inset = undefined;
      label(insetX, `${insetX.value}px`);
      label(insetY, `${insetY.value}px`);
      preview();
    };
    corner.addEventListener("change", () => place());
    insetX.addEventListener("input", () => place(insetX));
    insetY.addEventListener("input", () => place(insetY));
    sync.addEventListener("change", () => sync.checked && place(insetX));
    scale.addEventListener("input", () => ((a.scale = +scale.value / 100), label(scale, `${scale.value}%`), preview()));
    opacity.addEventListener("input", () => ((a.opacity = +opacity.value / 100), label(opacity, `${opacity.value}%`), preview()));
    css.addEventListener("input", () => ((a.css = css.value.trim() || undefined), preview()));

    const cancel = () => (art.preview(null), done(null));
    $c(".reset").addEventListener("click", () => {
      a = {};
      art.preview(id, a);
      err.hidden = true;
      requestAnimationFrame(fill); // read the theme's own values once they are back in force
    });
    $c(".cancel").addEventListener("click", cancel);
    $c(".save").addEventListener("click", () => {
      if (!art.validCss(css.value)) return css.focus();
      const clean = Object.fromEntries(Object.entries(a).filter(([, v]) => v !== undefined));
      art.save(id, clean);
      done(null);
      flash(L(JSON.stringify(clean) === saved ? "art.unchanged" : Object.keys(clean).length ? "art.saved" : "art.reset_done", { name: theme?.name || id }));
    });
    fill();
    return { onEscape: cancel };
  });
}
