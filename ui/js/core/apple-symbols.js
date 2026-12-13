// Apple's own icons on macOS. An icon marked `data-sf="square.and.arrow.up"` (an `<svg>`, or a
// `<span>` around a text glyph) shows the SF Symbol of that name, which the Mac draws when asked
// (src-tauri/src/symbols.rs) and the page paints in the icon's colour through a mask (base.css,
// `.sf`). On Windows, Linux and the web, and for a symbol this macOS does not have, the icon
// keeps its own drawing. Icons added later are found as they appear.
//
// Which symbol: the one Apple's Human Interface Guidelines name for the action (Share, Close,
// More, ...), else the one the iOS app uses for the same thing.

const mac = !!window.__TAURI_INTERNALS__ && navigator.userAgent.includes("Mac");
const urls = new Map(); // name -> Promise<data URL | null>

function symbol(name) {
  if (!urls.has(name)) urls.set(name, window.__TAURI__.core.invoke("sf_symbol", { name }).catch(() => null));
  return urls.get(name);
}

async function apply(el) {
  const name = el.dataset.sf;
  if (!name || el.dataset.sfShown === name) return;
  el.dataset.sfShown = name;
  const url = await symbol(name);
  if (!url || el.dataset.sf !== name) return;
  el.style.setProperty("--sf", `url("${url}")`);
  el.classList.add("sf");
}

function scan(node) {
  if (node.nodeType !== 1) return;
  if (node.matches("[data-sf]")) apply(node);
  node.querySelectorAll("[data-sf]").forEach(apply);
}

if (mac) {
  scan(document.documentElement);
  new MutationObserver((changes) => {
    for (const c of changes) {
      if (c.type === "attributes") apply(c.target);
      else c.addedNodes.forEach(scan);
    }
  }).observe(document.documentElement, { subtree: true, childList: true, attributes: true, attributeFilter: ["data-sf"] });
}
