// /app-versions, /app-undo and /app-redo.

import { call, status } from "../core/api.js";
import { L } from "../core/i18n.js";
import { flash } from "../stage/layout.js";
import { ago, esc } from "../core/util.js";
import { front } from "../stage/tasks.js";
import { closeBrowser } from "../stage/browser.js";
import { showOverlay } from "../overlays.js";
import { makeFrame } from "../widgets/frames.js";
import { watchPreview } from "../widgets/bridge.js";
import { restorePlan } from "./version-lineage.js";

/** /app-versions: every saved version of the app on screen; diff them, try one, or make an older one current. */
export async function cmdAppVersions() {
  const t = front;
  if (!t.widget || !t.widgetId) return flash(L("msg.open_app_first"), true);
  let data;
  try { data = await call("app_versions", { task: t.id }); } catch (e) { return flash(e, true); }
  const bytes = (n) => (n < 1024 ? `${n} B` : `${(n / 1024).toFixed(n < 10240 ? 1 : 0)} KB`);
  const kinds = { created: L("ver.kind.created"), refined: L("ver.kind.refined"), restored: L("ver.kind.restored"), edited: L("ver.kind.edited"), migrated: L("ver.kind.migrated") };
  const restored = await showOverlay("versions", (card, close) => {
    card.classList.add("wide");
    card.innerHTML = `<div><h2></h2><p class="sub"></p></div>
      <ul class="lib-list ver-list" role="list"></ul>
      <p class="note empty" hidden></p>
      <div class="ver-diff" hidden><div class="ver-diff-head"></div><pre class="diff"></pre></div>
      <div class="ver-try" hidden>
        <div class="ver-try-head"></div>
        <div class="ver-try-body"><div class="ver-try-frame"></div><div class="ver-try-plan"></div></div>
      </div>
      <div class="actions"><button type="button" class="back" hidden>${L("ver.back")}</button><button type="button" class="make" hidden></button><button type="button" class="primary done">${L("common.done")}</button></div>`;
    card.querySelector("h2").textContent = data.title;
    const n = data.versions.length;
    card.querySelector(".sub").textContent = L("ver.sub", { count: L("count.versions", { n }) });
    if (data.origin) {
      const o = data.origin;
      const date = o.created_at ? new Date(o.created_at * 1000).toLocaleDateString(window.i18n.lang()) : "";
      const full = Math.round(o.rating);
      const rating = o.ratings
        ? `${"★".repeat(full)}${"☆".repeat(5 - full)} · ${L("count.comments", { n: o.ratings })}`
        : L("rating.none");
      const by = document.createElement("p");
      by.className = "sub ver-origin";
      by.textContent = L("ver.origin", { name: o.owner_name, date }) + (status.ratings ? ` · ${rating}` : "");
      card.querySelector("h2").after(by);
    }
    const list = card.querySelector(".ver-list");
    const empty = card.querySelector(".empty");
    const pane = card.querySelector(".ver-diff");
    const pre = card.querySelector(".diff");
    const back = card.querySelector(".back");
    const tryPane = card.querySelector(".ver-try");
    const make = card.querySelector(".make");
    const done = card.querySelector(".done");
    const current = data.versions.find((v) => v.current) || data.versions[0];
    empty.hidden = n > 0;
    empty.textContent = L("ver.empty");

    // The version being tried: its frame, and the end of the bridge's watch on it.
    let trying = null;
    const stopTrying = () => {
      trying?.unwatch();
      trying?.frame.remove();
      trying = null;
      make.hidden = true;
      make.classList.remove("primary");
      done.classList.add("primary");
    };
    const showList = () => {
      stopTrying();
      pane.hidden = true;
      tryPane.hidden = true;
      back.hidden = true;
      list.hidden = false;
    };
    const showDiff = async (v) => {
      let d;
      try { d = await call("app_version_diff", { task: t.id, version: v.id }); } catch (e) { return flash(e, true); }
      card.querySelector(".ver-diff-head").textContent = d.against
        ? L("ver.diff_head", { version: d.version, against: d.against })
        : L("ver.diff_first", { version: d.version });
      pre.replaceChildren(
        ...(d.lines.length ? d.lines : [{ tag: "~", text: L("ver.no_diff") }]).map((l) => {
          const row = document.createElement("div");
          row.className = { "+": "add", "-": "del", "~": "gap" }[l.tag] || "ctx";
          const num = document.createElement("span");
          num.className = "ln";
          num.textContent = l.tag === "~" ? "" : String(l.new ?? l.old ?? "");
          const sign = document.createElement("span");
          sign.className = "sg";
          sign.textContent = l.tag === "~" ? "" : l.tag;
          const txt = document.createElement("span");
          txt.textContent = l.text;
          row.append(num, sign, txt);
          return row;
        })
      );
      list.hidden = true;
      pane.hidden = false;
      back.hidden = false;
      back.focus();
    };
    // Try: the version runs here, beside what making it current would leave
    // out and bring back. Nothing changes until Make current.
    const showTry = async (v) => {
      let id;
      try { id = await call("app_version_preview", { task: t.id, version: v.version }); } catch (e) { return flash(e, true); }
      stopTrying();
      const when = new Date(v.created_at * 1000).toLocaleString(window.i18n.lang(), { dateStyle: "medium", timeStyle: "short" });
      card.querySelector(".ver-try-head").textContent = L("ver.try.head", { version: v.version, when });
      const health = document.createElement("p");
      health.className = "ver-try-health";
      health.textContent = L("ver.try.starting");
      const errors = [];
      const frame = makeFrame(id, L("ver.try.frame", { version: v.version }));
      const showHealth = () => {
        health.classList.toggle("bad", errors.length > 0);
        health.textContent = errors.length
          ? L("ver.try.errors", { n: errors.length, first: errors[0] })
          : L("ver.try.ok");
      };
      frame.addEventListener("load", () => {
        requestAnimationFrame(() => frame.classList.add("ready"));
        setTimeout(() => trying?.frame === frame && showHealth(), 1500);
      }, { once: true });
      const unwatch = watchPreview(frame, {
        onError: (message) => {
          errors.push(String(message).slice(0, 200));
          if (trying?.frame === frame) showHealth();
        },
      });
      trying = { frame, unwatch };
      card.querySelector(".ver-try-frame").replaceChildren(frame);
      renderPlan(card.querySelector(".ver-try-plan"), health, v);
      make.textContent = L("ver.try.make", { version: v.version });
      make.onclick = () => (stopTrying(), close(v.id));
      make.classList.add("primary");
      make.hidden = false;
      done.classList.remove("primary");
      list.hidden = true;
      pane.hidden = true;
      tryPane.hidden = false;
      back.hidden = false;
      make.focus();
    };

    // What making `v` current leaves out and brings back, from the app as it stands.
    const renderPlan = (box, health, v) => {
      const { loses, regains } = restorePlan(data.versions, current.version, v.version);
      const section = (heading, groups, cls) => {
        if (!groups.length) return [];
        const h = document.createElement("h3");
        h.textContent = heading;
        const ul = document.createElement("ul");
        ul.className = `ver-plan ${cls}`;
        const shown = groups.slice(0, 6);
        for (const g of shown) {
          const li = document.createElement("li");
          const req = document.createElement("span");
          req.className = "req";
          req.textContent = `“${g.request}”`;
          req.title = g.request;
          const meta = document.createElement("span");
          meta.className = "meta";
          meta.textContent = `v${g.version} · ${ago(g.created_at)}${g.count > 1 ? ` · ${L("ver.plan.tries", { n: g.count })}` : ""}`;
          li.append(req, meta);
          ul.append(li);
        }
        if (groups.length > shown.length) {
          const more = document.createElement("li");
          more.className = "more";
          more.textContent = L("ver.plan.more", { n: groups.length - shown.length });
          ul.append(more);
        }
        return [h, ul];
      };
      const parts = [
        health,
        ...section(L("ver.plan.loses", { version: current.version }), loses, "loses"),
        ...section(L("ver.plan.regains"), regains, "regains"),
      ];
      if (!loses.length && !regains.length) {
        const same = document.createElement("p");
        same.textContent = L("ver.plan.same");
        parts.push(same);
      }
      const safe = document.createElement("p");
      safe.className = "ver-plan-safe";
      safe.textContent = L("ver.plan.safe", { version: current.version });
      parts.push(safe);
      box.replaceChildren(...parts);
    };

    back.addEventListener("click", showList);

    list.replaceChildren(
      ...data.versions.map((v) => {
        const li = document.createElement("li");
        li.innerHTML = `<span class="body"><span class="t"></span><span class="p"></span></span>
          <button type="button" class="open diff-btn" title="${esc(L("ver.diff.title"))}">${L("ver.diff")}</button>
          <button type="button" class="open use" title="${esc(L("ver.try.title"))}">${L("ver.try")}</button>`;
        const from = v.restored_from ? ` (${L("ver.copy_of", { n: v.restored_from })})` : "";
        li.querySelector(".t").textContent = `v${v.version}${v.current ? ` · ${L("ver.current")}` : ""} · ${kinds[v.kind] || v.kind}${from}`;
        const model = v.model ? ` · ${v.model}` : "";
        const change = v.lines_added || v.lines_removed ? ` · ${L("ver.lines", { added: v.lines_added, removed: v.lines_removed })}` : "";
        const p = li.querySelector(".p");
        // A restore made no change of its own: it says where it went back to, not the old request again.
        const what = v.kind === "restored" && v.restored_from ? L("ver.went_back", { n: v.restored_from }) : `“${v.request}”`;
        p.textContent = `${what} · ${ago(v.created_at)} · ${bytes(v.html_bytes)}${change}${model}`;
        p.title = `${v.request}\n${v.title}`;
        li.querySelector(".diff-btn").addEventListener("click", () => showDiff(v));
        const use = li.querySelector(".use");
        use.hidden = v.current;
        use.addEventListener("click", () => showTry(v));
        return li;
      })
    );
    done.addEventListener("click", () => (stopTrying(), close(null)));
    return { onEscape: () => (pane.hidden && tryPane.hidden ? (stopTrying(), close(null)) : showList()) };
  });
  if (restored == null) return;
  try {
    const opened = await call("app_version_restore", { task: t.id, version: restored });
    closeBrowser(t);
    t.firstPrompt = opened.prompt || opened.title;
    t.fresh = false;
  } catch (e) { flash(e, true); }
}

async function step(delta) {
  const t = front;
  if (!t.widget || !t.widgetId) return flash(L("msg.open_app_first"), true);
  if (t.busy) return flash(L("msg.still_working"), true);
  try {
    const opened = await call("app_step", { task: t.id, delta });
    if (!opened) return flash(L(delta < 0 ? "msg.no_undo" : "msg.no_redo"), true);
    closeBrowser(t);
    t.firstPrompt = opened.prompt || opened.title;
    t.fresh = false;
  } catch (e) { flash(e, true); }
}

/** /app-undo: show the version before the one on screen. */
export const cmdAppUndo = () => step(-1);

/** /app-redo: show the version after the one on screen. */
export const cmdAppRedo = () => step(1);
