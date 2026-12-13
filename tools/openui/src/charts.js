// Bar, line and pie charts drawn as inline SVG in theme colors. The series
// colors are `--oui-c1` … `--oui-c6` (renderer.css), derived from the accent.

import { h, s } from "./dom.js";

const W = 640;
const PAD = { top: 12, right: 12, bottom: 36, left: 48 };
const color = (i) => `var(--oui-c${(i % 6) + 1})`;

const nice = (max) => {
  if (max <= 0) return 1;
  const step = 10 ** Math.floor(Math.log10(max));
  for (const m of [1, 2, 2.5, 5, 10]) if (m * step >= max) return m * step;
  return 10 * step;
};
const fmt = (n) => (Math.abs(n) >= 1000 ? n.toLocaleString(undefined, { maximumFractionDigits: 0 }) : String(+n.toFixed(2)));

function legend(series) {
  if (series.length < 2) return null;
  return h(
    "div",
    { class: "oui-legend" },
    series.map((sr, i) => h("span", {}, h("i", { style: { background: color(i) } }), sr.name)),
  );
}

function frame(height, max, labels, xLabel, yLabel, body) {
  const ih = height - PAD.top - PAD.bottom;
  const ticks = [0, 0.25, 0.5, 0.75, 1];
  return s(
    "svg",
    { viewBox: `0 0 ${W} ${height}`, class: "oui-chart", role: "img" },
    ticks.map((t) => {
      const y = PAD.top + ih * (1 - t);
      return s(
        "g",
        {},
        s("line", { x1: PAD.left, x2: W - PAD.right, y1: y, y2: y, class: "grid" }),
        s("text", { x: PAD.left - 6, y: y + 4, "text-anchor": "end", class: "tick" }, fmt(max * t)),
      );
    }),
    body,
    labels.map((l, i) => {
      const iw = W - PAD.left - PAD.right;
      const x = PAD.left + (iw / labels.length) * (i + 0.5);
      const every = Math.ceil(labels.length / 12);
      return i % every ? null : s("text", { x, y: height - PAD.bottom + 16, "text-anchor": "middle", class: "tick" }, l.length > 12 ? `${l.slice(0, 11)}…` : l);
    }),
    xLabel ? s("text", { x: W / 2, y: height - 4, "text-anchor": "middle", class: "axis" }, xLabel) : null,
    yLabel ? s("text", { x: 12, y: PAD.top + ih / 2, transform: `rotate(-90 12 ${PAD.top + ih / 2})`, "text-anchor": "middle", class: "axis" }, yLabel) : null,
  );
}

export function barChart(labels, series, opts) {
  if (!labels.length || !series.length) return null;
  const height = opts.height || 260;
  const stacked = opts.variant === "stacked";
  const totals = labels.map((_, i) => series.reduce((a, sr) => a + Math.max(0, sr.values[i] || 0), 0));
  const max = nice(stacked ? Math.max(...totals) : Math.max(...series.flatMap((sr) => sr.values.map((v) => v || 0))));
  const ih = height - PAD.top - PAD.bottom;
  const band = (W - PAD.left - PAD.right) / labels.length;
  const bars = [];
  labels.forEach((label, i) => {
    let base = 0;
    series.forEach((sr, k) => {
      const v = Math.max(0, sr.values[i] || 0);
      const bh = (v / max) * ih;
      const bw = stacked ? band * 0.6 : (band * 0.7) / series.length;
      const x = PAD.left + band * i + (stacked ? band * 0.2 : band * 0.15 + bw * k);
      const y = PAD.top + ih - bh - (stacked ? (base / max) * ih : 0);
      base += v;
      bars.push(s("rect", { x, y, width: Math.max(1, bw - 2), height: bh, rx: 2, fill: color(k) }, s("title", {}, `${label} · ${sr.name}: ${fmt(v)}`)));
    });
  });
  return h("div", { class: "oui-chart-wrap" }, frame(height, max, labels, opts.xLabel, opts.yLabel, bars), legend(series));
}

export function lineChart(labels, series, opts) {
  if (!labels.length || !series.length) return null;
  const height = opts.height || 260;
  const max = nice(Math.max(...series.flatMap((sr) => sr.values.map((v) => v || 0))));
  const ih = height - PAD.top - PAD.bottom;
  const band = (W - PAD.left - PAD.right) / labels.length;
  const pt = (v, i) => [PAD.left + band * (i + 0.5), PAD.top + ih - ((v || 0) / max) * ih];
  const lines = series.map((sr, k) => {
    const pts = sr.values.map(pt);
    const d = pts
      .map(([x, y], i) => {
        if (!i) return `M${x},${y}`;
        return opts.variant === "step" ? `H${x}V${y}` : `L${x},${y}`;
      })
      .join("");
    return s(
      "g",
      {},
      s("path", { d, fill: "none", stroke: color(k), "stroke-width": 2.5, "stroke-linejoin": "round" }),
      pts.length <= 40 ? pts.map(([x, y], i) => s("circle", { cx: x, cy: y, r: 3, fill: color(k) }, s("title", {}, `${labels[i]} · ${sr.name}: ${fmt(sr.values[i] || 0)}`))) : null,
    );
  });
  return h("div", { class: "oui-chart-wrap" }, frame(height, max, labels, opts.xLabel, opts.yLabel, lines), legend(series));
}

export function pieChart(labels, values, opts) {
  const total = values.reduce((a, v) => a + Math.max(0, v || 0), 0);
  if (!labels.length || !total) return null;
  const r = 90;
  const inner = opts.variant === "donut" ? 54 : 0;
  let angle = -Math.PI / 2;
  const at = (a, rad) => [100 + rad * Math.cos(a), 100 + rad * Math.sin(a)];
  const slices = values.map((v, i) => {
    const sweep = (Math.max(0, v || 0) / total) * Math.PI * 2;
    const [x1, y1] = at(angle, r);
    const [x2, y2] = at(angle + sweep, r);
    const [x3, y3] = at(angle + sweep, inner);
    const [x4, y4] = at(angle, inner);
    const big = sweep > Math.PI ? 1 : 0;
    const d =
      sweep >= Math.PI * 2 - 1e-6
        ? `M${100 - r},100a${r},${r} 0 1,0 ${2 * r},0a${r},${r} 0 1,0 ${-2 * r},0`
        : `M${x1},${y1}A${r},${r} 0 ${big} 1 ${x2},${y2}L${x3},${y3}${inner ? `A${inner},${inner} 0 ${big} 0 ${x4},${y4}` : ""}Z`;
    angle += sweep;
    return s("path", { d, fill: color(i), class: "slice" }, s("title", {}, `${labels[i]}: ${fmt(v || 0)} (${Math.round(((v || 0) / total) * 100)}%)`));
  });
  return h(
    "div",
    { class: "oui-pie" },
    s("svg", { viewBox: "0 0 200 200", class: "oui-chart pie", role: "img" }, slices),
    h(
      "div",
      { class: "oui-legend column" },
      labels.map((l, i) => h("span", {}, h("i", { style: { background: color(i) } }), `${l} · ${Math.round(((values[i] || 0) / total) * 100)}%`)),
    ),
  );
}
