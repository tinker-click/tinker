// The window inside the main one (prompts-window.html, prompts_window.rs): the prompts that made the
// app on screen, to copy or put back in the message box. The main page (commands/prompts-show.js)
// sends everything it shows, the words and the theme too.

const { invoke } = window.__TAURI__.core;
const { listen, emitTo } = window.__TAURI__.event;

const $ = (s) => document.querySelector(s);
const panel = $("#panel");
let labels = {};
let reduced = false;

function row({ p, follow }) {
  const li = document.createElement("li");
  if (follow) li.className = "follow";
  const text = document.createElement("span");
  text.className = "p";
  text.textContent = p;
  const copy = document.createElement("button");
  copy.type = "button";
  copy.textContent = labels.copy;
  copy.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(p);
      copy.textContent = labels.copied;
    } catch {
      copy.textContent = labels.copy_failed;
    }
    setTimeout(() => (copy.textContent = labels.copy), 1500);
  });
  const use = document.createElement("button");
  use.type = "button";
  use.textContent = labels.use;
  use.addEventListener("click", async () => {
    await emitTo("main", "prompts://use", p).catch(console.error);
    leave();
  });
  li.append(text, copy, use);
  return li;
}

function credit(text) {
  const li = document.createElement("li");
  li.className = "credit";
  li.textContent = text;
  return li;
}

function show(content) {
  labels = content.labels;
  reduced = content.reduced;
  document.body.classList.toggle("reduced", reduced);
  const root = document.documentElement;
  for (const [name, value] of Object.entries(content.theme.tokens)) root.style.setProperty(name, value);
  root.style.colorScheme = content.theme.dark ? "dark" : "light";
  $("h2").textContent = content.title;
  document.title = content.title;
  $(".sub").textContent = content.sub;
  $("ul").replaceChildren(...content.items.map((item) => (item.credit ? credit(item.credit) : row(item))));
  $(".done").textContent = labels.close;
}

let leaving = false;
/** Slide back out of the right edge, then close. The timer: a minimized window ends no transition. */
function leave() {
  if (leaving) return;
  leaving = true;
  const done = () => invoke("prompts_window_close").catch(console.error);
  if (reduced) return done();
  panel.addEventListener("transitionend", (e) => e.target === panel && done());
  setTimeout(done, 400);
  panel.classList.remove("in");
}

$(".done").addEventListener("click", leave);
document.addEventListener("keydown", (e) => e.key === "Escape" && leave());
listen("prompts://content", (e) => show(e.payload));
listen("prompts://close", leave);

const { content, transparent } = await invoke("prompts_window_load");
document.body.classList.toggle("opaque", !transparent);
show(content);
await invoke("prompts_window_show");
// Two frames: the first paints it past the edge, so the second has somewhere to slide from.
requestAnimationFrame(() => requestAnimationFrame(() => {
  panel.classList.add("in");
  $(".done").focus();
}));
