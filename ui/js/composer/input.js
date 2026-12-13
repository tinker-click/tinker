// The message box: the slash menu, typing and sending.

import { call } from "../core/api.js";
import { form, input, slash } from "../core/dom.js";
import { L } from "../core/i18n.js";
import { autosize, setInput } from "../core/util.js";
import { front } from "../stage/tasks.js";
import { isBrowsing } from "../stage/browser.js";
import { submit } from "../agent.js";
import {
  acceptSuggestion,
  browseHistory,
  caretOnFirstLine,
  caretOnLastLine,
  closeSuggestions,
  fillSuggestion,
  renderSuggestions,
  sg,
  updateSuggestions,
} from "./suggest.js";
import { COMMANDS, isAvailable } from "../commands/registry.js";
import { displayName, plain, shownName } from "../commands/aliases.js";
import { cmdMenuFromSlash, closeCmdMenu, openCmdMenu } from "./menu.js";
import { closeCoach } from "./coach.js";

const SLASH_VISIBLE = 6;

let slashSel = 0;

let slashItems = [];

export function updateSlash() {
  const v = input.value.replace(/^\\/, "/"); // "\" works like "/"
  if (v.startsWith("/")) closeSuggestions();
  const open = v.startsWith("/") && !/\s/.test(v);
  // A bare "/" shows the same grouped menu as the button; more characters filter into the flat list.
  const bare = v === "/";
  slashItems = open && !bare ? COMMANDS.filter((c) => isAvailable(c) && [displayName(c), c.name].some((n) => plain(n).startsWith(plain(v)))) : [];
  const wasHidden = slash.hidden;
  slash.hidden = !slashItems.length;
  if (bare) openCmdMenu(true);
  else if (cmdMenuFromSlash()) closeCmdMenu();
  // The native browser view draws above the page; get it out of the menu's way.
  if (isBrowsing() && wasHidden !== slash.hidden) call("browser_visible", { visible: slash.hidden }).catch(() => {});
  if (slash.hidden) return;
  slashSel = Math.min(slashSel, slashItems.length - 1);
  const scrollTop = slash.scrollTop;
  slash.replaceChildren(
    ...slashItems.map((c, i) => {
      const li = document.createElement("li");
      li.className = i === slashSel ? "sel" : "";
      li.innerHTML = `<span class="name"></span><span class="desc"></span>`;
      li.querySelector(".name").textContent = shownName(c);
      li.querySelector(".desc").textContent = L("cmd." + c.name);
      li.addEventListener("mousedown", (e) => {
        e.preventDefault();
        if (c.takesApp) return pickAppNext(c);
        setInput(shownName(c));
        submit();
      });
      return li;
    })
  );
  // Show six commands at a time; the rest scroll, keeping the highlighted one in view.
  const rows = slash.children;
  const rowH = rows[0].offsetHeight;
  const pad = slash.offsetHeight - slash.clientHeight + 12; // borders + vertical padding
  slash.style.maxHeight = `${rowH * Math.min(SLASH_VISIBLE, rows.length) + pad}px`;
  slash.scrollTop = scrollTop;
  rows[slashSel].scrollIntoView({ block: "nearest" });
}

/** A command that names a saved app (/like-app): put it in the box with a space, and list the apps to complete. */
function pickAppNext(c) {
  setInput(`${shownName(c)} `); // which closes the slash menu
  updateSuggestions();
}

input.addEventListener("input", () => {
  slashSel = 0;
  sg.hist = -1;
  sg.recalled = false;
  closeCoach(); // typing takes over from the coach's questions
  autosize();
  updateSlash();
  updateSuggestions();
});

input.addEventListener("blur", () => setTimeout(closeSuggestions, 120));

input.addEventListener("keydown", (e) => {
  // The grouped menu is mouse-driven; a bare "/" has nothing to run.
  if (cmdMenuFromSlash() && (e.key === "Enter" || e.key === "Tab") && !e.shiftKey) return e.preventDefault();
  if (!slash.hidden) {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const n = slashItems.length;
      slashSel = (slashSel + (e.key === "ArrowDown" ? 1 : -1) + n) % n;
      return updateSlash();
    }
    if (e.key === "Tab" || (e.key === "Enter" && !e.shiftKey)) {
      e.preventDefault();
      if (slashItems[slashSel].takesApp) return pickAppNext(slashItems[slashSel]);
      setInput(shownName(slashItems[slashSel]));
      if (e.key === "Enter") submit();
      return;
    }
    if (e.key === "Escape") {
      e.preventDefault();
      return setInput("");
    }
  }
  if (sg.items.length) {
    const n = sg.items.length;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      // -1 (nothing selected) is part of the cycle, like a search box.
      const pos = sg.sel + (e.key === "ArrowDown" ? 1 : -1);
      sg.sel = pos < -1 ? n - 1 : pos >= n ? -1 : pos;
      return renderSuggestions();
    }
    if (e.key === "Tab" && !e.shiftKey) {
      e.preventDefault();
      return fillSuggestion(sg.items[Math.max(sg.sel, 0)]);
    }
    if (e.key === "Enter" && !e.shiftKey && !e.isComposing && sg.sel >= 0) {
      e.preventDefault();
      return acceptSuggestion(sg.items[sg.sel]);
    }
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation(); // don't also cancel a running request
      return closeSuggestions();
    }
  }
  if (e.key === "Escape" && closeCoach()) {
    e.preventDefault();
    e.stopPropagation(); // don't also cancel a running request
    return;
  }
  if (!e.shiftKey && !e.altKey && !e.ctrlKey && !e.metaKey) {
    // ↑ starts on an empty box only; once a prompt is recalled (and not edited) it keeps going back.
    const browsing = !input.value || sg.hist >= 0;
    if (e.key === "ArrowUp" && browsing && caretOnFirstLine() && browseHistory(1)) return e.preventDefault();
    if (e.key === "ArrowDown" && caretOnLastLine() && browseHistory(-1)) return e.preventDefault();
  }
  if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
    e.preventDefault();
    submit();
  }
});

form.addEventListener("submit", (e) => {
  e.preventDefault();
  if (front.busy && !input.value.trim()) call("cancel", { task: front.id }).catch(() => {});
  else submit();
});
