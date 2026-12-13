// /speech: the models apps listen with (Whisper, speech to text) and speak with (Kokoro and Piper,
// text to speech), in a column each (src-tauri/src/speech.rs). Nothing ships with the app: download one from
// a list (an interrupted download resumes), or add one of your own from a link or a file; choose which one
// apps use, delete it. Models stay on this computer, and so does everything people say.

import { call, listen } from "../core/api.js";
import { errText, L, rawErr } from "../core/i18n.js";
import { esc } from "../core/util.js";
import { flash } from "../stage/layout.js";
import { showOverlay } from "../overlays.js";

/** Downloads over this size ask first. */
const LARGE = 100 * 1048576;

const size = (n) =>
  n < 1024 ? `${n} B` : n < 1048576 ? `${(n / 1024).toFixed(0)} KB` : n < 1073741824 ? `${(n / 1048576).toFixed(0)} MB` : `${(n / 1073741824).toFixed(1)} GB`;

/** The backend's messages (speech.rs) that have words of their own here. */
const ERRORS = new Map([
  ["The downloaded file is not the one expected; it may have changed at its source.", "sp.err_changed"],
  ["This speech model is already downloading.", "sp.err_busy"],
  ["Download this speech model first.", "sp.err_not_downloaded"],
  ["This speech model is downloading: cancel it first.", "sp.err_cancel_first"],
  ["This file is not a Whisper model (a whisper.cpp .bin file).", "sp.err_not_whisper"],
  ["This file is not a Piper voice: use a voice's .onnx file (with its .onnx.json) or a sherpa-onnx vits-piper-….tar.bz2 archive.", "sp.err_not_voice"],
  ["The voice's .onnx.json file must be next to its .onnx file.", "sp.err_no_voice_config"],
  ["This speech model is larger than 4 GB.", "sp.err_too_large"],
]);
const CANCELLED = "Download cancelled.";
const spErr = (e) => {
  const text = rawErr(e);
  if (ERRORS.has(text)) return L(ERRORS.get(text));
  if (text.startsWith("Not a valid address: ")) return L("sp.err_bad_link");
  const m = /^Could not download the speech model: (.*)$/s.exec(text);
  return m ? L("sp.err_download", { a: m[1] }) : errText(e);
};

/** How the model offered to an app that started listening is coming along (commands/speech.rs). */
export function showSpeechOffer({ name, done, total, error }) {
  if (error) return flash(spErr(error), true);
  if (done >= total) return flash(L("sp.downloaded", { name }));
  flash(L("sp.downloading", { name, pct: Math.round((done / total) * 100) }));
}

export async function cmdSpeech() {
  let view;
  /** Progress of the downloads under way, by id: {done, total}. */
  const progress = new Map();
  let rerender = () => {};
  let refresh = () => {};
  const unlisten = await Promise.all([
    listen("speech://progress", (e) => {
      const { id, done, total } = e.payload || {};
      progress.set(id, { done, total });
      rerender(id);
    }),
    // The last word on a download, which this card may not have started, and may come after its answer.
    listen("speech://finished", async (e) => {
      progress.delete(e.payload?.id);
      view = await call("speech_list").catch(() => view);
      refresh();
    }),
  ]).then((offs) => () => offs.forEach((off) => off()));
  try {
    view = await call("speech_list");
  } catch (e) {
    unlisten();
    return flash(errText(e), true);
  }
  for (const id of view.downloading) if (!progress.has(id)) progress.set(id, { done: 0, total: null });

  await showOverlay("speech", (card, close) => {
    card.classList.add("soundfonts", "speech");
    /** Under each column: add a model of that kind from a link, or from a file on this computer. */
    const addForm = (kind, placeholder) => `<form class="sf-add" data-kind="${kind}">
        <input class="text" name="url" type="url" placeholder="${esc(L(placeholder))}" spellcheck="false" autocomplete="off" aria-label="${esc(L(placeholder))}">
        <button type="submit">${esc(L("sp.add_url"))}</button>
        <button type="button" data-file>${esc(L("sp.add_file"))}</button>
      </form>`;
    card.innerHTML = `<div><h2>${esc(L("sp.heading"))}</h2></div>
      <div class="sp-cols">
        <section><h3>${esc(L("sp.listening"))}</h3><p class="sub">${esc(L("sp.sub"))}</p>
          <ul class="list sf-list sp-listen" aria-label="${esc(L("sp.listening"))}"></ul>
          ${addForm("listen", "sp.listen_url_placeholder")}</section>
        <section><h3>${esc(L("sp.speaking"))}</h3><p class="sub">${esc(L("sp.speak_sub"))}</p>
          <ul class="list sf-list sp-speak" aria-label="${esc(L("sp.speaking"))}"></ul>
          ${addForm("speak", "sp.speak_url_placeholder")}</section>
      </div>
      <p class="err" hidden></p>
      <p class="sp-disk"></p>
      <p class="note">${esc(L("sp.note"))}</p>
      <div class="actions"><button type="button" class="cancel">${esc(L("common.close"))}</button></div>`;
    const $c = (s) => card.querySelector(s);
    const listEl = $c(".sp-listen"), speakEl = $c(".sp-speak"), err = $c(".err");
    const allModels = () => [...view.models, ...view.voices];
    const isVoice = (m) => view.voices.some((v) => v.id === m.id);
    const fail = (msg) => ((err.textContent = msg), (err.hidden = !msg));

    /** The models are described in the interface's language, the Piper voices all alike; one the person added, by where it came from. */
    const about = (m) => {
      if (m.added) {
        if (!m.url) return L("sp.added_file");
        try {
          return L("sp.added_from", { host: new URL(m.url).host });
        } catch {
          return "";
        }
      }
      const key = m.id.startsWith("piper-") ? "sp.about.piper" : `sp.about.${m.id}`;
      const text = L(key);
      return text === key ? m.about || "" : text;
    };
    /** A Piper voice has one language ("pt-BR"), named by the browser in the interface's language. */
    const languageName = (code) => {
      try {
        return new Intl.DisplayNames([window.i18n.lang()], { type: "language" }).of(code);
      } catch {
        return code;
      }
    };
    const speaks = (m) =>
      !m.languages
        ? ""
        : m.languages.includes("-")
          ? languageName(m.languages)
          : L(m.languages === "en" ? "sp.english_only" : m.languages === "en,zh" ? "sp.english_chinese" : "sp.multilingual");
    const meta = (m) => [m.size ? size(m.size) : "", speaks(m), m.license].filter(Boolean).join(" · ");
    const pct = (p) => (p?.total ? Math.min(100, Math.round((p.done / p.total) * 100)) : null);
    const bar = (id) => {
      const p = progress.get(id), n = pct(p);
      return `<span class="sf-progress" role="progressbar" aria-valuemin="0" aria-valuemax="100"${n == null ? "" : ` aria-valuenow="${n}"`}>
        <span class="sf-bar"><span style="width:${n ?? 0}%"></span></span>
        <span class="sf-pct">${n == null ? esc(size(p?.done || 0)) : `${n}%`}</span></span>
        <button type="button" data-do="cancel"${n === 100 ? " disabled" : ""}>${esc(L("common.cancel"))}</button>`;
    };
    const buttons = (m) => {
      if (progress.has(m.id)) return bar(m.id);
      const out = [];
      if (m.current) out.push(`<span class="sf-badge">${esc(L("sp.in_use"))}</span>`);
      else if (m.installed) out.push(`<button type="button" class="primary" data-do="use">${esc(L("sp.use"))}</button>`);
      if (!m.installed && m.url) {
        const label =
          m.partial && m.size
            ? L("sp.resume", { pct: Math.min(99, Math.round((m.partial / m.size) * 100)) })
            : m.size
              ? L("sp.download_size", { size: size(m.size) })
              : L("sp.download");
        out.push(`<button type="button" data-do="download">${esc(label)}</button>`);
      }
      if (m.added) out.push(`<button type="button" class="sf-danger" data-do="delete">${esc(L("sp.remove"))}</button>`);
      else if (m.installed || m.partial) out.push(`<button type="button" class="sf-danger" data-do="delete">${esc(L("common.delete"))}</button>`);
      return out.join("");
    };
    const row = (m) => {
      const li = document.createElement("li");
      li.dataset.id = m.id;
      li.className = m.current ? "current" : "";
      li.innerHTML = `<span class="label"><span class="name"></span><span class="detail about"></span><span class="detail meta"></span></span>
        <span class="row-actions">${buttons(m)}</span>`;
      li.querySelector(".name").textContent = m.name;
      li.querySelector(".about").textContent = about(m);
      li.querySelector(".meta").textContent = meta(m);
      return li;
    };
    /** The row that goes back to the system's voices; it is in use when no voice model is. */
    const systemRow = () => {
      const li = document.createElement("li");
      const inUse = !view.voices.some((v) => v.current);
      li.className = inUse ? "current" : "";
      li.innerHTML = `<span class="label"><span class="name"></span><span class="detail about"></span></span>
        <span class="row-actions">${inUse ? `<span class="sf-badge">${esc(L("sp.in_use"))}</span>` : `<button type="button" class="primary" data-system>${esc(L("sp.use"))}</button>`}</span>`;
      li.querySelector(".name").textContent = L("sp.system");
      li.querySelector(".about").textContent = L("sp.system_about");
      return li;
    };
    const render = () => {
      listEl.replaceChildren(...view.models.map(row));
      speakEl.replaceChildren(systemRow(), ...view.voices.map(row));
      $c(".sp-disk").textContent = view.disk_used ? L("sp.disk", { size: size(view.disk_used) }) : L("sp.disk_none");
    };
    rerender = (id) => {
      const li = card.querySelector(`li[data-id="${CSS.escape(id)}"]`);
      const m = allModels().find((x) => x.id === id);
      if (li && m) li.querySelector(".row-actions").innerHTML = buttons(m);
    };
    refresh = () => {
      if (card.isConnected) render();
    };

    const download = async (m) => {
      if (m.size && m.size - m.partial > LARGE && !(await confirm(L("sp.large_confirm", { name: m.name, size: size(m.size) })))) return;
      fail("");
      progress.set(m.id, { done: m.partial, total: m.size || null });
      rerender(m.id);
      try {
        view = await call("speech_download", { id: m.id });
        flash(L("sp.downloaded", { name: m.name }));
      } catch (e) {
        if (rawErr(e) !== CANCELLED) {
          fail(spErr(e));
          flash(L("sp.download_failed", { name: m.name }), true);
        }
        // what was downloaded is kept: the button now offers to resume
        view = await call("speech_list").catch(() => view);
      } finally {
        progress.delete(m.id);
      }
      if (card.isConnected) render();
    };
    const act = async (m, what) => {
      fail("");
      try {
        if (what === "download") return download(m);
        if (what === "cancel") return call("speech_cancel", { id: m.id });
        if (what === "use") {
          view = await call("speech_use", { id: m.id });
          flash(L(isVoice(m) ? "sp.now_speaking" : "sp.now_using", { name: m.name }));
        }
        if (what === "delete") {
          if (!(await confirm(L(m.added ? "sp.remove_confirm" : "sp.delete_confirm", { name: m.name })))) return;
          view = await call("speech_delete", { id: m.id });
        }
      } catch (e) {
        return fail(spErr(e));
      }
      render();
    };
    $c(".sp-cols").addEventListener("click", async (e) => {
      if (e.target.closest("button[data-system]")) {
        fail("");
        try {
          view = await call("speech_use_system_voices");
          render();
        } catch (err) {
          fail(spErr(err));
        }
        return;
      }
      const btn = e.target.closest("button[data-do]");
      const m = btn && allModels().find((x) => x.id === btn.closest("li").dataset.id);
      if (m) act(m, btn.dataset.do);
    });

    const busy = (form, on) => form.querySelectorAll("button, input").forEach((el) => (el.disabled = on));
    const byId = (id) => allModels().find((x) => x.id === id);
    for (const form of card.querySelectorAll(".sf-add")) {
      const kind = form.dataset.kind;
      // A link's model is downloaded at once; a file's is checked and in place when the call answers.
      form.addEventListener("submit", async (e) => {
        e.preventDefault();
        const url = form.elements.url.value.trim();
        if (!url) return form.elements.url.focus();
        fail("");
        let id;
        try {
          [view, id] = await call("speech_add_link", { kind, url });
        } catch (err) {
          return fail(spErr(err));
        }
        form.elements.url.value = "";
        render();
        const m = byId(id);
        if (m && !m.installed && !progress.has(m.id)) download(m);
      });
      form.querySelector("[data-file]").addEventListener("click", async () => {
        fail("");
        busy(form, true);
        try {
          const next = await call("speech_add_file", { kind });
          if (!next) return;
          let id;
          [view, id] = next;
          render();
          flash(L("sp.added", { name: byId(id)?.name || "" }));
        } catch (err) {
          fail(spErr(err));
        } finally {
          busy(form, false);
        }
      });
    }

    const done = () => close(null);
    $c(".cancel").addEventListener("click", done);
    render();
    return { onEscape: done };
  });
  unlisten();
}
