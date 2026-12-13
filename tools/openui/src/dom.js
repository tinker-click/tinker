// Building elements and updating the page in place.
//
// Every change of state draws the whole tree again, then `morph` carries the
// differences over to the page, so a field being typed in keeps its focus
// and caret. Event handlers are kept on the element (`__on`) behind a single
// listener per event type, so morphing only has to swap them.

const SVG = "http://www.w3.org/2000/svg";

function dispatch(e) {
  const fn = e.currentTarget.__on?.[e.type];
  if (fn) fn(e);
}

function build(el, props, kids) {
  let selected;
  for (const [k, v] of Object.entries(props || {})) {
    if (v == null || v === false) continue;
    if (k === "value" && el.tagName === "SELECT") selected = v;
    else if (k === "style" && typeof v === "object") {
      for (const [p, val] of Object.entries(v)) if (val != null) el.style[p] = val;
    } else if (k.startsWith("on") && typeof v === "function") {
      (el.__on ||= {})[k.slice(2)] = v;
      el.addEventListener(k.slice(2), dispatch);
    } else if (k === "value" || k === "checked" || k === "selected") {
      el[k] = v;
      if (k !== "value" || el.tagName !== "TEXTAREA") el.setAttribute(k, v === true ? "" : v);
    } else el.setAttribute(k === "class" ? "class" : k, v === true ? "" : v);
  }
  for (const kid of kids.flat(Infinity)) {
    if (kid == null || kid === false || kid === "") continue;
    el.append(kid instanceof Node ? kid : document.createTextNode(String(kid)));
  }
  // A <select> can only take its value once its options exist.
  if (selected !== undefined) el.value = selected;
  return el;
}

/** An HTML element: h("button", {class, style: {}, onclick}, ...children). Strings become text, never HTML. */
export const h = (tag, props, ...kids) => build(document.createElement(tag), props, kids);

/** An SVG element, same arguments as `h`. */
export const s = (tag, props, ...kids) => build(document.createElementNS(SVG, tag), props, kids);

const same = (a, b) =>
  a.nodeType === b.nodeType &&
  a.nodeName === b.nodeName &&
  (a.nodeType !== 1 || a.getAttribute("data-key") === b.getAttribute("data-key"));

function morphAttrs(from, to) {
  for (const { name } of [...from.attributes]) if (!to.hasAttribute(name)) from.removeAttribute(name);
  for (const { name, value } of [...to.attributes]) if (from.getAttribute(name) !== value) from.setAttribute(name, value);
  // Handlers: new closures, same listeners.
  const types = new Set([...Object.keys(from.__on || {}), ...Object.keys(to.__on || {})]);
  for (const t of types) {
    if (to.__on?.[t] && !from.__on?.[t]) from.addEventListener(t, dispatch);
  }
  from.__on = to.__on;
  // Live values: keep what the person is typing.
  if (from.tagName === "INPUT" || from.tagName === "TEXTAREA") {
    // A focused field keeps what is being typed, unless it was cleared (@Reset).
    if (from.value !== to.value && (from !== document.activeElement || to.value === "")) from.value = to.value;
    if (from.checked !== to.checked) from.checked = to.checked;
  }
}

/** Make `from` look like `to`, reusing nodes where they match. */
export function morph(from, to) {
  if (from.nodeType === 3) {
    if (from.nodeValue !== to.nodeValue) from.nodeValue = to.nodeValue;
    return;
  }
  // Read before options move over from `to`.
  const wanted = from.tagName === "SELECT" ? to.value : null;
  morphAttrs(from, to);
  const old = [...from.childNodes];
  const next = [...to.childNodes];
  next.forEach((n, i) => {
    const o = old[i];
    if (o && same(o, n)) morph(o, n);
    else if (o) from.replaceChild(n, o);
    else from.append(n);
  });
  for (let i = next.length; i < old.length; i++) old[i].remove();
  // <select> picks its value after its options exist.
  if (wanted !== null) from.value = wanted;
}
