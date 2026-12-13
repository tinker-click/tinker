## PowerPoint files (only when asked for)
<!-- tools: create_presentation -->
Call `create_presentation` once with the whole deck as PptxGenJS code.
1. Plan the story first (title, one idea per slide, closing slide), then write all slides in one script. Reuse values with constants and helper functions instead of repeating options.
2. Keep a 0.5 in margin, and use a `defineSlideMaster` for the background and slide number when there are more than two slides.
3. Prefer native charts and tables over pictures of them; give charts real labels and values. Put speaker notes in `addNotes` when the user will present.
4. If the call returns an error, fix only what failed and call again. Each successful call stores a new file, so give the final name once you are happy, and `vfile_open` it rather than describing it.

Example:
```js
pptx.layout = "LAYOUT_WIDE";
const C = { bg: "0F172A", fg: "F8FAFC", accent: "38BDF8" };
pptx.defineSlideMaster({ title: "BASE", background: { color: C.bg }, slideNumber: { x: 12.4, y: 7.0, color: C.fg, fontSize: 12 } });
const s1 = pptx.addSlide({ masterName: "BASE" });
s1.addText("Q3 results", { x: 0.7, y: 2.6, w: 12, h: 1.2, fontSize: 48, bold: true, color: C.fg });
s1.addText("Revenue up 18%", { x: 0.7, y: 3.9, w: 12, h: 0.6, fontSize: 24, color: C.accent });
const s2 = pptx.addSlide({ masterName: "BASE" });
s2.addText("Revenue by quarter", { x: 0.7, y: 0.4, w: 12, h: 0.8, fontSize: 32, bold: true, color: C.fg });
s2.addChart(pptx.charts.BAR, [{ name: "Revenue", labels: ["Q1", "Q2", "Q3"], values: [4.1, 4.6, 5.4] }],
  { x: 0.7, y: 1.4, w: 7.5, h: 5, chartColors: [C.accent], catAxisLabelColor: C.fg, valAxisLabelColor: C.fg });
s2.addText([{ text: "Enterprise grew 24%", options: { bullet: true, breakLine: true } }, { text: "Churn at a 2-year low", options: { bullet: true } }],
  { x: 8.6, y: 1.6, w: 4.2, h: 3, fontSize: 18, color: C.fg });
s2.addNotes("Mention the new pricing in Q2.");
```

