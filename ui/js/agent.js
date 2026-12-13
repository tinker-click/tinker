// Agent turns: sending a request and the events the backend streams back.

import { call, canUseModel, listen, status } from "./core/api.js";
import { browserEl, browserUrl, caption, form, input } from "./core/dom.js";
import { actLabel, L, noteText } from "./core/i18n.js";
import {
  flash,
  hideRemark,
  renderStream,
  restartRemark,
  setActive,
  setBusy,
  setCaption,
  showAnswer,
} from "./stage/layout.js";
import { retireReply, showReply } from "./stage/replies.js";
import { md, seconds, setInput } from "./core/util.js";
import { front, renderRail, renderTask, taskLabel, tasks } from "./stage/tasks.js";
import { loadWidget } from "./widgets/frames.js";
import { layoutSplit, windowsOf } from "./widgets/split.js";
import { closeSplit, closeWindow, loadWindow } from "./widgets/windows.js";
import { browserOwner, closeBrowser, openBrowser } from "./stage/browser.js";
import { showChoices } from "./stage/choices.js";
import { closeToolReview, expectToolReview, showPartReview, showToolReview } from "./commands/model-tools.js";
import { wireChatter } from "./stage/chatter.js";
import { themeBrief } from "./theme-sync.js";
import { askApproval, cancelledApprovals, confirmEmailCard, current } from "./overlays.js";
import { closeSuggestions, refreshSuggestData, rememberPrompt, sg, takeLikeApps } from "./composer/suggest.js";
import { coachGate } from "./composer/coach.js";
import { UNDO_MS, undoHtml } from "./commands/my-apps.js";
import { COMMANDS, isAvailable } from "./commands/registry.js";
import { snapshotWidget } from "./commands/app-files.js";
import { showSpeechOffer } from "./commands/speech.js";
import { autoGalleryShot } from "./share.js";
import { findCommand } from "./commands/aliases.js";
import { tourTakesRequest } from "./onboarding.js";
import { takeAttachments } from "./composer/attachments.js";

/** Send what is in the message box. `keep`: text to leave in the box while a command runs (a draft the command menu was opened over). */
/** The server's model waits for the person to confirm their address: the card with Verified! and Resend email. */
export async function confirmEmail() {
  if (await confirmEmailCard()) flash(L("confirm.done"));
}

export async function submit({ keep = "" } = {}) {
  // "\" works like "/": a leading one, or one in front of the /r, /w, /ws, /scholar, /open-ui, /like-app flags.
  const text = input.value
    .trim()
    .replace(/^\\(?=[\w-])/, "/")
    .replace(/(^|\s)\\(?=(?:r|rebuild|w|window|ws|scholar|open-ui|like-app)(?:\s|$))/gi, "$1/");
  if (!text) return;
  // A guest has no model: only their commands run from the box.
  if (!canUseModel() && !text.startsWith("/")) return flash(L("err.role_no_model"), true);
  // The coach in ask mode: a short first request waits for its questions (see composer/coach.js).
  if (!text.startsWith("/") && !(await coachGate(text))) return closeSuggestions();
  rememberPrompt(text);
  sg.hist = -1;
  sg.recalled = false;
  closeSuggestions();
  const REBUILD_FLAG = /(^|\s)\/(r|rebuild)(?=\s|$)/gi;
  const rebuild = !/^\/(r|rebuild)$/i.test(text) && REBUILD_FLAG.test(text);
  // "/w" anywhere in a prompt: open the matching saved app in the next free window.
  // "/ws" does the same without keeping any state (nothing is saved, the app on screen is untouched).
  const WINDOW_FLAG = /(^|\s)\/(w|window)(?=\s|$)/gi;
  const SHELL_FLAG = /(^|\s)\/ws(?=\s|$)/gi;
  const shell = !/^\/ws$/i.test(text) && SHELL_FLAG.test(text);
  const inWindow = shell || (!/^\/(w|window)$/i.test(text) && WINDOW_FLAG.test(text));
  // "/scholar" anywhere in a prompt: answer with the Scholar prompt, which cites its sources.
  const SCHOLAR_FLAG = /(^|\s)\/scholar(?=\s|$)/gi;
  const scholar = !/^\/scholar$/i.test(text) && SCHOLAR_FLAG.test(text);
  // "/open-ui" anywhere in a prompt: answer with the OpenUI prompt, which builds from ready-made components.
  const OPEN_UI_FLAG = /(^|\s)\/open-ui(?=\s|$)/gi;
  const office = !/^\/open-ui$/i.test(text) && OPEN_UI_FLAG.test(text);
  // "/like-app <name>" anywhere in a prompt: build it like a saved app (composer/suggest.js finds where the name ends).
  const like = takeLikeApps(text);
  const likeApps = like.names;
  // "/w below 1", "/w right of 0": where the window goes (the words split_ui uses too).
  const PLACE = /(^|\s)\/(w|window|ws)\s+(right|left|below|above)(?:\s+of)?\s+(\d+)(?=\s|$)/i;
  const placed = inWindow && PLACE.exec(text);
  let place = null;
  if (placed) {
    const beside = Number(placed[4]);
    const count = windowsOf(front).filter(Boolean).length;
    if (beside >= count) return flash(count > 1 ? L("win.no_such", { n: beside, last: count - 1 }) : L("win.only_app"), true);
    place = { beside, side: placed[3].toLowerCase() };
  }
  if (!rebuild && !inWindow && !scholar && !office && !likeApps.length && text.startsWith("/")) {
    const name = text.split(/\s+/)[0].toLowerCase();
    const cmd = findCommand(COMMANDS, name);
    setInput(keep);
    if (!cmd) return flash(L("msg.unknown_command", { name }), true);
    if (!isAvailable(cmd)) return flash(L("msg.unavailable_command", { name }), true);
    try {
      await cmd.run(text.slice(name.length).trim());
    } catch (e) {
      flash(e, true);
    }
    refreshSuggestData(); // commands may have changed the library
    return;
  }
  if (front.busy) return;
  if (tourTakesRequest()) return; // anonymous: an account comes first
  if (!canUseModel()) return flash(L("err.role_no_model"), true);
  if (!status?.ready) {
    if (status?.unconfirmed) return confirmEmail();
    if (!status?.provider) return flash(L("msg.connect_first"), true);
    if (!status.logged_in) return flash(L("msg.not_logged_in", { provider: status.provider_label }), true);
    return flash(L("msg.choose_model"), true);
  }
  // "/r" or "/rebuild" anywhere in a prompt: skip the library and generate a new app.
  let prompt = like.text;
  if (rebuild) prompt = prompt.replace(REBUILD_FLAG, " ");
  if (placed) prompt = prompt.replace(PLACE, " /w ");
  if (inWindow) prompt = prompt.replace(WINDOW_FLAG, " ").replace(SHELL_FLAG, " ");
  if (scholar) prompt = prompt.replace(SCHOLAR_FLAG, " ");
  if (office) prompt = prompt.replace(OPEN_UI_FLAG, " ");
  prompt = prompt.replace(/\s+/g, " ").trim();
  // "/like-app pomodoro" alone: the request is still to be written.
  if (likeApps.length && !like.request) return flash(L("cmd.like_app_alone"), true);
  if (!prompt) return;
  setInput("");
  front.autoFixes = 0;
  // An app opened or created goes to the selected window; with /w to the one after it, which then becomes the selected one.
  const wins = windowsOf(front);
  const selected = Math.max(0, wins.indexOf(front.selected));
  front.followWindow = inWindow ? (place ? wins.length : Math.min(selected + 1, wins.length)) : null;
  await startTurn(front, prompt, { skipCache: rebuild, inWindow, shell, place, selected, scholar, office, likeApps, ...(await takeAttachments()) });
}

export async function startTurn(t, text, { skipCache = false, inWindow = false, shell = false, stats = false, promptTest = null, place = null, selected = 0, scholar = false, office = false, documents = [], images = [], sheets = [], likeApps = [] } = {}) {
  if (t.fresh) {
    t.firstPrompt = stats ? "" : text; // a stats report can't be rebuilt from its text
    t.fresh = false;
    t.shotPending = !stats; // the picture of a new app is taken when this first turn ends
  }
  if (t === front) setActive(true);
  t.statsTurn = stats;
  t.streamed = "";
  t.turnStarted = performance.now();
  setBusy(t, true);
  retireReply(t);
  setCaption(t, { activity: L("activity.thinking") });
  rotateWaiting(t);
  const widgetErrors = t.widgetErrors.splice(0);
  try {
    // Model > Test… (`promptTest`: the system prompt to test, and whether both go at once) runs both prompts instead of a turn; its report comes back the same way.
    if (promptTest) await call("test_prompts", { task: t.id, prompt: promptTest.prompt, parallel: promptTest.parallel, text, language: window.i18n.lang() });
    else await call("send_message", { task: t.id, text, widgetErrors, skipCache, inWindow, shell, stats, scholar, office, theme: stats ? null : themeBrief(), language: window.i18n.lang(), place, window: selected, documents, images, sheets, likeApps });
  } catch (e) {
    setBusy(t, false);
    flash(e, true, t);
  }
}

const WAIT_MESSAGES = 8;
const WAIT_MS = 7000;

/** While the model is still thinking, swap the caption every few seconds for a line that says things are moving along. */
function rotateWaiting(t) {
  stopWaiting(t);
  let i = 0;
  t.waitTimer = setInterval(() => {
    if (!t.busy || !tasks.has(t.id)) return stopWaiting(t);
    t.cap.activity = L(`activity.wait.${(i++ % WAIT_MESSAGES) + 1}`);
    if (t === front) caption.querySelector(".activity").textContent = t.cap.activity;
  }, WAIT_MS);
}

function stopWaiting(t) {
  clearInterval(t.waitTimer);
  t.waitTimer = null;
}

function finishTurn(t) {
  t.statsTurn = false;
  stopWaiting(t);
  hideRemark(t);
  if (t.choiceId) {
    t.choiceId = null;
    t.frameWrap.hidden = false;
    showAnswer(t, "");
  }
  setBusy(t, false);
  t.streamed = "";
  if (t === front) input.focus();
  if (t.turnStarted) showTurnTime(t, performance.now() - t.turnStarted);
  t.turnStarted = 0;
}

/** A turn ended: a system notification, which the backend shows only when the user is in another app. */
function notifyTurnEnd(t, key) {
  const title = taskLabel(t);
  call("notify_turn_end", { title: title.length > 60 ? title.slice(0, 59) + "…" : title, body: L(key) }).catch(console.error);
}

const TURN_TIME_MS = 4000;

/** For a moment after a turn, how long it took, above the message box. */
function showTurnTime(t, ms) {
  if (t !== front) return;
  let pill = document.getElementById("turn-time");
  if (!pill) {
    pill = document.createElement("div");
    pill.id = "turn-time";
    pill.setAttribute("aria-live", "polite");
    form.parentElement.appendChild(pill);
  }
  pill.textContent = seconds(ms);
  pill.classList.add("on");
  clearTimeout(pill.timer);
  pill.timer = setTimeout(() => pill.classList.remove("on"), TURN_TIME_MS);
}

/** Send a preview frame the OpenUI program so far, once its renderer is listening. */
function sendPreview(f) {
  if (f.__loaded && f.__code != null) f.contentWindow?.postMessage({ __tenkts: "openui-stream", code: f.__code }, "*");
}

/** The turn ended with a preview the finished app never replaced (the call failed or was stopped): show what was there before. */
function dropPreview(t) {
  if (t.widget?.__stream && t.beforePreview) loadWidget(t, t.beforePreview.id, t.beforePreview.title);
  t.beforePreview = null;
}

export function wireAgentEvents() {
  wireChatter();
  // Every task event names its task; events for closed tasks are dropped.
  // A task's events run in order.
  const on = (name, fn) =>
    listen(name, (e) => {
      const t = tasks.get(e.payload?.task);
      if (t) t.queue = t.queue.then(() => tasks.has(t.id) && fn(t, e.payload)).catch(console.error);
    });
  on("agent://activity", (t, p) => {
    if (!t.busy) return;
    if (p.label === "Thinking…") rotateWaiting(t);
    else stopWaiting(t);
    t.newSegment = true; // text after a tool call or a new step replaces what came before it
    const label = actLabel(p.label);
    t.cap.activity = label;
    if (t === front) caption.querySelector(".activity").textContent = label;
  });
  on("agent://delta", (t, p) => {
    if (!t.busy) return;
    if (t.newSegment) {
      t.streamed = "";
      restartRemark(t);
    }
    t.newSegment = false;
    t.streamed += p.text;
    renderStream(t);
  });
  on("agent://split", (t, p) => {
    if (p.columns) t.columns = p.columns;
    if (p.close === "all") return closeSplit(t);
    if ("tree" in p) {
      t.tree = p.tree;
      t.pending = p.pending ?? null;
    }
    if (p.close != null) return closeWindow(t, p.close);
    if (p.id) return loadWindow(t, p.index ?? 1, p.id, p.title);
    layoutSplit(t);
  });
  // An OpenUI app is drawn while the model writes it (`Preview` in turn.rs):
  // the first piece opens a preview frame, later ones send it the program so
  // far, and the finished app's agent://render replaces it.
  on("agent://openui", (t, p) => {
    if (p.id) {
      if (t.widget && !t.widget.__stream) t.beforePreview = { id: t.widgetId, title: t.widgetTitle };
      closeBrowser(t);
      if (t === front) setActive(true);
      t.streamed = "";
      t.cap.html = "";
      if (t === front) caption.querySelector(".text").textContent = "";
      loadWidget(t, p.id, p.title);
      const f = t.widget;
      f.__stream = true;
      f.addEventListener("load", () => ((f.__loaded = true), sendPreview(f)), { once: true });
    }
    if (!t.widget?.__stream) return;
    t.widget.__code = p.code;
    sendPreview(t.widget);
  });
  on("agent://render", async (t, p) => {
    // An app dragged into window 0: no turn, so no busy look, and the other windows stay.
    if (p.moved) {
      if (t.fresh) (t.fresh = false), (t.firstPrompt = p.title);
      t.stats = false;
      loadWidget(t, p.id, p.title);
      if (t === front) setActive(true);
      return;
    }
    t.beforePreview = null;
    closeBrowser(t);
    if (p.cached && !p.keep) closeSplit(t); // a saved app comes with its own windows, unless it opened beside the ones on screen
    if (t === front) setActive(true);
    t.streamed = "";
    t.cap.html = "";
    if (t === front) caption.querySelector(".text").textContent = "";
    t.stats = !!t.statsTurn; // the /stats report is never saved, so it can't be published
    loadWidget(t, p.id, p.title);
  });
  on("agent://done", (t, p) => {
    dropPreview(t);
    finishTurn(t);
    t.followWindow = null;
    refreshSuggestData();
    if (t.shotPending && t.widget && !p.cached) autoGalleryShot(t);
    t.shotPending = false;
    const text = noteText(p.text || "");
    if (t.widget) {
      // After /app-delete showed the previous version, the note carries the Undo button.
      const undo = p.cached && t.undo ? undoHtml(t.undo) : "";
      if (p.cached) t.undo = null;
      if (p.cached) {
        setCaption(t, { html: (text ? `<div class="md">${md(text)}</div>` : "") + undo });
        // The "Opened from your library" note is only a hint: let it fade after 3s.
        if (text || undo) t.flashTimer = setTimeout(() => !t.busy && setCaption(t), undo ? UNDO_MS : 3000);
      } else {
        // The model's reply floats over the app instead of pushing it up (stage/replies.js).
        setCaption(t);
        showReply(t, text);
      }
    } else {
      setCaption(t);
      showAnswer(t, text);
    }
    if (t === front) renderRail();
    notifyTurnEnd(t, "notify.done");
  });
  on("agent://error", (t, p) => {
    closeToolReview(t);
    dropPreview(t);
    finishTurn(t);
    flash(p.message, true, t);
    notifyTurnEnd(t, "notify.error");
  });
  on("agent://cancelled", (t) => {
    closeToolReview(t);
    dropPreview(t);
    finishTurn(t);
    flash(L("stopped"), false, t);
  });
  on("agent://choose", (t, p) => showChoices(t, p));
  // The /model-tools review: the tools picked for this request, to change before the model is asked.
  on("agent://tools-review", (t, p) => {
    expectToolReview(p);
    showToolReview(t, p);
  });
  // The /prompt-select-system review: the parts of the prompt picked for this request, to change first.
  on("agent://parts-review", (t, p) => {
    expectToolReview(p);
    showPartReview(t, p);
  });
  // A mid-conversation message turned out to be a new request.
  on("agent://fresh", (t, p) => {
    if (!p.keep) closeSplit(t); // with `keep` the other windows stay: only window 0 changes
    t.firstPrompt = p.prompt;
    t.fresh = false;
    renderTask(t);
  });
  // A theme the model designed with create_theme: saved and applied at once.
  on("agent://theme", (t, p) => {
    window.tkThemes.addCustom(p);
    flash(L("msg.theme_applied", { name: p.name }));
  });
  // A design system the model wrote with create_design_system: kept in the library.
  on("agent://design-system", (t, p) => flash(L("msg.design_system_saved", { name: p.name })));
  // The model's export_pdf and export_png: the app on screen as it looks now.
  on("agent://snapshot", async (t, p) => {
    const html = await snapshotWidget(t).catch(() => null);
    const { width = 0, height = 0 } = t.widget?.getBoundingClientRect() ?? {};
    await call("snapshot_taken", { id: p.id, html, title: t.widgetTitle || "", width, height });
  });
  on("browser://open", (t, p) => openBrowser(t, p.url));
  listen("browser://state", (e) => {
    const t = browserOwner;
    if (!t || !t.browserUrl) return;
    t.browserUrl = e.payload.url;
    if (t === front) {
      if (document.activeElement !== browserUrl) browserUrl.value = e.payload.url;
      browserEl.classList.toggle("loading", !!e.payload.loading);
    }
    renderTask(t);
  });
  listen("browser://title", (e) => {
    if (browserOwner === front) browserUrl.title = e.payload.title || "";
  });
  listen("speech://offer", (e) => showSpeechOffer(e.payload));
  listen("approval://request", (e) => askApproval(e.payload));
  listen("approval://clear", (e) => {
    for (const id of e.payload?.ids || []) cancelledApprovals.add(id);
    if (current?.kind === "approval" && cancelledApprovals.has(current.id)) current.close(null);
  });
}
