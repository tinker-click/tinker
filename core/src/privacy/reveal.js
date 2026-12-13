// Put the real values back where an app shows a privacy placeholder ([name-1a2b3c4d]) that the model wrote
// into it: in the page's text and in the attributes people read. Only the screen changes. The app's code keeps
// the placeholders, and Tinker turns them back into the real values when the app passes them to a database
// (`params`). `window.__tkReveal` holds the placeholders of this page and their values; it is read once.
(() => {
  const map = window.__tkReveal || {};
  window.__tkReveal = undefined;
  const HAS = /\[[a-z]{2,8}-[0-9a-f]{8,16}\]/;
  const ALL = /\[[a-z]{2,8}-[0-9a-f]{8,16}\]/g;
  const ATTRS = ["title", "alt", "placeholder", "aria-label", "value", "label"];
  const SKIP = new Set(["SCRIPT", "STYLE", "NOSCRIPT", "TEMPLATE"]);
  const own = Object.prototype.hasOwnProperty;
  const swap = (s) => s.replace(ALL, (t) => (own.call(map, t) ? map[t] : t));

  const text = (n) => {
    if (!HAS.test(n.data) || (n.parentNode && SKIP.has(n.parentNode.nodeName))) return;
    const v = swap(n.data);
    if (v !== n.data) n.data = v;
  };
  const attrs = (el) => {
    for (const a of ATTRS) {
      const v = el.getAttribute(a);
      if (v && HAS.test(v)) {
        const w = swap(v);
        if (w !== v) el.setAttribute(a, w);
      }
    }
  };
  const tree = (root) => {
    if (root.nodeType === 3) return text(root);
    if (root.nodeType !== 1 || SKIP.has(root.nodeName)) return;
    attrs(root);
    const walk = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT, {
      acceptNode: (n) => (n.nodeType === 1 && SKIP.has(n.nodeName) ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT),
    });
    for (let n = walk.nextNode(); n; n = walk.nextNode()) {
      if (n.nodeType === 3) text(n);
      else attrs(n);
    }
  };

  // What the parser and the app's scripts add or change is fixed as it arrives; changes this makes have no
  // placeholders left, so they end there.
  new MutationObserver((records) => {
    for (const r of records) {
      if (r.type === "childList") r.addedNodes.forEach(tree);
      else if (r.type === "characterData") text(r.target);
      else if (r.target.nodeType === 1) attrs(r.target);
    }
  }).observe(document.documentElement, { childList: true, subtree: true, characterData: true, attributes: true, attributeFilter: ATTRS });
  document.addEventListener("DOMContentLoaded", () => tree(document.documentElement));
})();
