// The OpenUI component library of TenKts: what the model may use in
// `render_openui`, and how each component is drawn in a widget.
//
// Names, argument order and descriptions follow OpenUI's own library
// (@openuidev/react-ui) where the generated prompt relies on them (Stack,
// Button, Form, FormControl, Input, Select, Table, Col, charts), so the rules
// that `generateSystemPrompt` writes stay true. Components are drawn with the
// widget kit's `tk-*` classes and theme tokens, so every theme applies.
//
// A component's `component` is `(c) => Node | Node[] | null`, called with
// `c = {props, kids, rt, scope, id}` (see renderer.js). It only runs in a
// widget; build.mjs only reads the schemas.

import { action, createLibrary, defineComponent, markReactive } from "@openuidev/lang-core";
import { z } from "zod/v4";
import { h } from "./dom.js";
import { barChart, lineChart, pieChart } from "./charts.js";
import { markdown } from "./markdown.js";

const reactive = (schema) => {
  markReactive(schema);
  return schema;
};

const gap = z.enum(["none", "xs", "s", "m", "l", "xl", "2xl"]);
const flex = {
  direction: z.enum(["row", "column"]).optional(),
  gap: gap.optional(),
  align: z.enum(["start", "center", "end", "stretch", "baseline"]).optional(),
  justify: z.enum(["start", "center", "end", "between", "around", "evenly"]).optional(),
  wrap: z.boolean().optional(),
};
const GAPS = { none: "0", xs: "4px", s: "8px", m: "12px", l: "16px", xl: "24px", "2xl": "32px" };
const ALIGN = { start: "flex-start", center: "center", end: "flex-end", stretch: "stretch", baseline: "baseline" };
const JUSTIFY = {
  start: "flex-start",
  center: "center",
  end: "flex-end",
  between: "space-between",
  around: "space-around",
  evenly: "space-evenly",
};
const flexStyle = (p, dir = "column") => ({
  display: "flex",
  flexDirection: p.direction || dir,
  gap: GAPS[p.gap || "m"],
  alignItems: ALIGN[p.align],
  justifyContent: JUSTIFY[p.justify],
  flexWrap: p.wrap ? "wrap" : undefined,
});

const rules = z
  .object({
    required: z.boolean().optional(),
    email: z.boolean().optional(),
    url: z.boolean().optional(),
    numeric: z.boolean().optional(),
    min: z.number().optional(),
    max: z.number().optional(),
    minLength: z.number().optional(),
    maxLength: z.number().optional(),
    pattern: z.string().optional(),
  })
  .optional();

const text = (v) => (v == null ? "" : typeof v === "object" ? JSON.stringify(v) : String(v));
const list = (v) => (Array.isArray(v) ? v : v == null ? [] : [v]);

// ── Layout and text ─────────────────────────────────────────────────────────

const Stack = defineComponent({
  name: "Stack",
  props: z.object({ children: z.array(z.any()), ...flex }),
  description:
    "Layout container, a column unless direction is \"row\". The root Stack is the page, a centered column up to 720px.",
  component: ({ props, kids, scope }) => {
    const root = !scope.inStack;
    return h(
      "div",
      { class: root ? "tk-app oui-root" : "oui-stack", style: flexStyle(props) },
      kids(props.children, { inStack: true }),
    );
  },
});

const Card = defineComponent({
  name: "Card",
  props: z.object({ children: z.array(z.any()), variant: z.enum(["card", "sunk", "clear"]).optional(), ...flex }),
  description:
    'Raised panel; "sunk" is recessed, "clear" has no frame. Cards in a row share its width. The variant comes before the layout: `Card([a, b], "card", "row", "m")`, never `Card([a, b], "row")`; write `null` for the default variant.',
  component: ({ props, kids }) =>
    h(
      "div",
      { class: `tk-card oui-card ${props.variant || "card"}`, style: flexStyle(props) },
      kids(props.children, { inStack: true }),
    ),
});

const CardHeader = defineComponent({
  name: "CardHeader",
  props: z.object({ title: z.string().optional(), subtitle: z.string().optional() }),
  description: "Header with optional title and subtitle",
  component: ({ props }) =>
    h(
      "div",
      { class: "oui-header" },
      props.title ? h("h2", { class: "tk-title" }, text(props.title)) : null,
      props.subtitle ? h("div", { class: "tk-muted" }, text(props.subtitle)) : null,
    ),
});

const TextContent = defineComponent({
  name: "TextContent",
  props: z.object({
    text: z.string(),
    size: z.enum(["small", "default", "large", "small-heavy", "large-heavy"]).optional(),
  }),
  description:
    "Text with markdown: **bold**, *italic*, `code`, lists, links.",
  component: ({ props }) => h("div", { class: `oui-text ${props.size || "default"}` }, markdown(text(props.text))),
});

const Stat = defineComponent({
  name: "Stat",
  props: z.object({
    label: z.string(),
    value: z.any(),
    hint: z.string().optional(),
    trend: z.enum(["up", "down", "flat"]).optional(),
  }),
  description: "A key number with its label (KPI tile). value: number or string. Optional hint line and trend arrow.",
  component: ({ props }) =>
    h(
      "div",
      { class: "tk-card oui-stat" },
      h("div", { class: "tk-hint" }, text(props.label)),
      h(
        "div",
        { class: "tk-big" },
        typeof props.value === "number" ? props.value.toLocaleString() : text(props.value),
        props.trend ? h("span", { class: `oui-trend ${props.trend}` }, { up: "▲", down: "▼", flat: "▬" }[props.trend]) : null,
      ),
      props.hint ? h("div", { class: "tk-hint" }, text(props.hint)) : null,
    ),
});

const Tag = defineComponent({
  name: "Tag",
  props: z.object({
    text: z.string(),
    variant: z.enum(["neutral", "info", "success", "warning", "danger"]).optional(),
  }),
  description: "Small status label (badge).",
  component: ({ props }) => h("span", { class: `oui-tag ${props.variant || "neutral"}` }, text(props.text)),
});

const Callout = defineComponent({
  name: "Callout",
  props: z.object({
    variant: z.enum(["info", "warning", "error", "success", "neutral"]),
    title: z.string(),
    description: z.string(),
    visible: reactive(z.boolean().optional()),
  }),
  description: "Callout banner. Optional visible is a reactive $boolean: when bound, the banner shows while it is true.",
  component: ({ props, rt }) => {
    const field = rt.field("visible", props.visible);
    if (props.visible !== undefined && field.value === false) return null;
    return h(
      "div",
      { class: `oui-callout ${props.variant}` },
      h("strong", {}, text(props.title)),
      h("div", {}, markdown(text(props.description))),
    );
  },
});

const Separator = defineComponent({
  name: "Separator",
  props: z.object({ orientation: z.enum(["horizontal", "vertical"]).optional() }),
  description: "Visual divider between content sections",
  component: ({ props }) => h("hr", { class: `oui-sep ${props.orientation || "horizontal"}` }),
});

const Image = defineComponent({
  name: "Image",
  props: z.object({ src: z.string(), alt: z.string(), width: z.number().optional() }),
  description: "A picture from a data: URL (the page has no network access, so web addresses do not load).",
  component: ({ props }) =>
    /^data:image\//.test(props.src || "")
      ? h("img", { class: "oui-img", src: props.src, alt: text(props.alt), style: { maxWidth: props.width ? `${props.width}px` : "100%" } })
      : h("div", { class: "tk-hint" }, text(props.alt)),
});

// ── Tabs and lists ──────────────────────────────────────────────────────────

const TabItem = defineComponent({
  name: "TabItem",
  props: z.object({ value: z.string(), trigger: z.string(), content: z.array(z.any()) }),
  description: "value is unique id, trigger is tab label, content is array of components",
  component: () => null,
});

const Tabs = defineComponent({
  name: "Tabs",
  props: z.object({ items: z.array(TabItem.ref) }),
  description: "Tabbed container",
  component: ({ props, kids, rt, id }) => {
    const items = list(props.items).filter((t) => t?.props?.value != null);
    if (!items.length) return null;
    const key = `tabs:${id || items.map((t) => t.props.value).join("|")}`;
    let active = rt.local.get(key);
    if (!items.some((t) => t.props.value === active)) active = items[0].props.value;
    const current = items.find((t) => t.props.value === active);
    return h(
      "div",
      { class: "oui-tabs" },
      h(
        "div",
        { class: "oui-tabbar", role: "tablist" },
        items.map((t) =>
          h(
            "button",
            {
              class: `oui-tab${t.props.value === active ? " on" : ""}`,
              role: "tab",
              onclick: () => {
                rt.local.set(key, t.props.value);
                rt.refresh();
              },
            },
            text(t.props.trigger),
          ),
        ),
      ),
      h("div", { class: "oui-stack", style: flexStyle({}) }, kids(current.props.content, { inStack: true })),
    );
  },
});

const ListItem = defineComponent({
  name: "ListItem",
  props: z.object({
    title: z.string(),
    subtitle: z.string().optional(),
    actionLabel: z.string().optional(),
    action: action().optional(),
  }),
  description:
    "With action: a button labelled actionLabel, or the whole row when there is none.",
  component: () => null,
});

const ListBlock = defineComponent({
  name: "ListBlock",
  props: z.object({ items: z.array(ListItem.ref), variant: z.enum(["number", "plain"]).optional() }),
  description: 'A list of items, numbered by default (variant "plain" for none). Use @Each to build items from data.',
  component: ({ props, rt, scope }) => {
    const items = list(props.items).filter((i) => i?.props);
    if (!items.length) return h("div", { class: "tk-empty" }, "Nothing here yet.");
    return h(
      props.variant === "plain" ? "ul" : "ol",
      { class: `oui-list ${props.variant || "number"}` },
      items.map((item) => {
        const p = item.props;
        const run = p.action ? () => rt.act(p.actionLabel || p.title, scope.formName, p.action) : null;
        return h(
          "li",
          { class: run && !p.actionLabel ? "clickable" : "", onclick: run && !p.actionLabel ? run : null },
          h("div", { class: "tk-grow" }, h("div", {}, text(p.title)), p.subtitle ? h("div", { class: "tk-hint" }, text(p.subtitle)) : null),
          run && p.actionLabel ? h("button", { class: "tk-btn", onclick: run }, text(p.actionLabel)) : null,
        );
      }),
    );
  },
});

// ── Table ───────────────────────────────────────────────────────────────────

const Col = defineComponent({
  name: "Col",
  props: z.object({ label: z.string(), data: z.any(), type: z.enum(["string", "number", "action"]).optional() }),
  description:
    "One value per row: a plucked array (data.items.name), or @Each for components (Tag, Button).",
  component: () => null,
});

const Table = defineComponent({
  name: "Table",
  props: z.object({ columns: z.array(Col.ref) }),
  description: "Data table, column-oriented. Each Col holds its own data array.",
  component: ({ props, kids, rt }) => {
    const cols = list(props.columns)
      .filter((c) => c?.props)
      .map((c) => ({ label: text(c.props.label), data: list(c.props.data), type: c.props.type }));
    if (!cols.length) return null;
    const rows = Math.max(0, ...cols.map((c) => c.data.length));
    if (!rows) return h("div", { class: "tk-empty" }, rt.loading() ? "Loading…" : "No rows.");
    return h(
      "div",
      { class: "oui-table-wrap" },
      h(
        "table",
        { class: "tk-table" },
        h("thead", {}, h("tr", {}, cols.map((c) => h("th", { class: c.type === "number" ? "num" : "" }, c.label)))),
        h(
          "tbody",
          {},
          Array.from({ length: rows }, (_, r) =>
            h(
              "tr",
              {},
              cols.map((c) => {
                const v = c.data[r];
                const num = c.type === "number" || typeof v === "number";
                const cell = v && typeof v === "object" && v.type === "element" ? kids(v) : num && typeof v === "number" ? v.toLocaleString() : text(v);
                return h("td", { class: num ? "num" : "" }, cell);
              }),
            ),
          ),
        ),
      ),
    );
  },
});

// ── Charts ──────────────────────────────────────────────────────────────────

const Series = defineComponent({
  name: "Series",
  props: z.object({ category: z.string(), values: z.array(z.number()) }),
  description: "One data series: its name and one value per label",
  component: () => null,
});

const chartProps = {
  labels: z.array(z.string()),
  series: z.array(Series.ref),
  xLabel: z.string().optional(),
  yLabel: z.string().optional(),
  height: z.number().optional(),
};
const seriesOf = (props) =>
  list(props.series)
    .filter((s) => s?.props)
    .map((s) => ({ name: text(s.props.category), values: list(s.props.values).map(Number) }));

const BarChart = defineComponent({
  name: "BarChart",
  props: z.object({ ...chartProps, variant: z.enum(["grouped", "stacked"]).optional() }),
  description: "Vertical bars; use for comparing values across categories with one or more series",
  component: ({ props }) => barChart(list(props.labels).map(text), seriesOf(props), props),
});

const LineChart = defineComponent({
  name: "LineChart",
  props: z.object({ ...chartProps, variant: z.enum(["linear", "step"]).optional() }),
  description: "Lines over ordered labels (time); use for trends with one or more series",
  component: ({ props }) => lineChart(list(props.labels).map(text), seriesOf(props), props),
});

const PieChart = defineComponent({
  name: "PieChart",
  props: z.object({
    labels: z.array(z.string()),
    values: z.array(z.number()),
    variant: z.enum(["pie", "donut"]).optional(),
  }),
  description: "Circular slices; use plucked arrays: PieChart(data.categories, data.values)",
  component: ({ props }) => pieChart(list(props.labels).map(text), list(props.values).map(Number), props),
});

// ── Buttons ─────────────────────────────────────────────────────────────────

const Button = defineComponent({
  name: "Button",
  props: z.object({
    label: z.string(),
    action: action().optional(),
    variant: z.enum(["primary", "secondary", "tertiary"]).optional(),
    type: z.enum(["normal", "destructive"]).optional(),
    size: z.enum(["small", "medium", "large"]).optional(),
  }),
  description: 'Primary by default; "tertiary" has no border; type "destructive" for deleting.',
  component: ({ props, rt, scope }) => {
    const variant = props.variant || "primary";
    const cls = ["tk-btn", variant === "primary" ? "primary" : variant === "tertiary" ? "ghost" : "", props.type === "destructive" ? "danger" : "", props.size || ""];
    return h(
      "button",
      {
        class: cls.filter(Boolean).join(" "),
        disabled: rt.busy(props.action),
        onclick: () => rt.act(text(props.label), scope.formName, props.action, variant === "primary"),
      },
      text(props.label),
    );
  },
});

const Buttons = defineComponent({
  name: "Buttons",
  props: z.object({ buttons: z.array(Button.ref), direction: z.enum(["row", "column"]).optional() }),
  description: "A row of buttons (or a column).",
  component: ({ props, kids }) => h("div", { class: `oui-buttons ${props.direction || "row"}` }, kids(props.buttons)),
});

// ── Form fields ─────────────────────────────────────────────────────────────

// Shared by the fields: the bound value, its setter and any validation error.
const useField = (c, empty) => {
  const { props, rt, scope } = c;
  const f = rt.field(props.name, props.value, scope.formName);
  rt.register(scope.formName, props.name, props.rules, () => f.value);
  return { f, value: f.value ?? empty, error: rt.fieldError(scope.formName, props.name) };
};
const withError = (control, error) => (error ? [control, h("div", { class: "tk-err" }, error)] : control);

const Input = defineComponent({
  name: "Input",
  props: z.object({
    name: z.string(),
    placeholder: z.string().optional(),
    type: z.enum(["text", "email", "password", "number", "url", "date", "time"]).optional(),
    rules,
    value: reactive(z.string().optional()),
  }),
  description: "",
  component: (c) => {
    const { f, value, error } = useField(c, "");
    return withError(
      h("input", {
        class: "tk-input",
        "data-key": `in:${c.scope.formName || ""}:${c.props.name}`,
        type: c.props.type || "text",
        placeholder: text(c.props.placeholder),
        value: text(value),
        oninput: (e) => c.rt.setField(f, c.scope.formName, c.props.name, e.target.value),
      }),
      error,
    );
  },
});

const TextArea = defineComponent({
  name: "TextArea",
  props: z.object({
    name: z.string(),
    placeholder: z.string().optional(),
    rows: z.number().optional(),
    rules,
    value: reactive(z.string().optional()),
  }),
  description: "",
  component: (c) => {
    const { f, value, error } = useField(c, "");
    return withError(
      h("textarea", {
        class: "tk-input",
        "data-key": `ta:${c.scope.formName || ""}:${c.props.name}`,
        rows: c.props.rows || 4,
        placeholder: text(c.props.placeholder),
        value: text(value),
        oninput: (e) => c.rt.setField(f, c.scope.formName, c.props.name, e.target.value),
      }),
      error,
    );
  },
});

const SelectItem = defineComponent({
  name: "SelectItem",
  props: z.object({ value: z.string(), label: z.string() }),
  description: "Option for Select",
  component: () => null,
});

const Select = defineComponent({
  name: "Select",
  props: z.object({
    name: z.string(),
    items: z.array(SelectItem.ref),
    placeholder: z.string().optional(),
    rules,
    value: reactive(z.string().optional()),
  }),
  description: "",
  component: (c) => {
    const { f, value, error } = useField(c, "");
    const items = list(c.props.items).filter((i) => i?.props?.value != null);
    return withError(
      h(
        "select",
        {
          class: "tk-input",
          value: text(value),
          onchange: (e) => c.rt.setField(f, c.scope.formName, c.props.name, e.target.value),
        },
        h("option", { value: "", disabled: true, hidden: !!value }, text(c.props.placeholder || "Choose…")),
        items.map((i) => h("option", { value: text(i.props.value), selected: text(i.props.value) === text(value) }, text(i.props.label))),
      ),
      error,
    );
  },
});

const Checkbox = defineComponent({
  name: "Checkbox",
  props: z.object({ name: z.string(), label: z.string(), value: reactive(z.boolean().optional()) }),
  description: "One checkbox with its label. Bind a $boolean to read or set it.",
  component: (c) => {
    const f = c.rt.field(c.props.name, c.props.value, c.scope.formName);
    return h(
      "label",
      { class: "oui-check" },
      h("input", {
        type: "checkbox",
        checked: !!f.value,
        onchange: (e) => c.rt.setField(f, c.scope.formName, c.props.name, e.target.checked),
      }),
      h("span", {}, text(c.props.label)),
    );
  },
});

const Slider = defineComponent({
  name: "Slider",
  props: z.object({
    name: z.string(),
    min: z.number(),
    max: z.number(),
    step: z.number().optional(),
    label: z.string().optional(),
    value: reactive(z.number().optional()),
  }),
  description: "Numeric slider. Bind a $number to read or set it.",
  component: (c) => {
    const p = c.props;
    const f = c.rt.field(p.name, p.value, c.scope.formName);
    const v = f.value ?? p.min;
    return h(
      "div",
      { class: "oui-slider" },
      p.label ? h("span", { class: "tk-hint" }, text(p.label)) : null,
      h("input", {
        type: "range",
        "data-key": `sl:${c.scope.formName || ""}:${p.name}`,
        min: p.min,
        max: p.max,
        step: p.step || 1,
        value: v,
        oninput: (e) => c.rt.setField(f, c.scope.formName, p.name, Number(e.target.value)),
      }),
      h("span", { class: "tk-mono" }, text(v)),
    );
  },
});

const fieldInput = z.union([Input.ref, TextArea.ref, Select.ref, Checkbox.ref, Slider.ref]);

const FormControl = defineComponent({
  name: "FormControl",
  props: z.object({ label: z.string(), input: fieldInput, hint: z.string().optional() }),
  description: "Field with label, input component, and optional hint text",
  component: ({ props, kids }) =>
    h(
      "div",
      { class: "tk-field" },
      h("label", {}, text(props.label)),
      kids(props.input),
      props.hint ? h("div", { class: "tk-hint" }, text(props.hint)) : null,
    ),
});

const Form = defineComponent({
  name: "Form",
  props: z.object({ name: z.string(), buttons: Buttons.ref, fields: z.array(FormControl.ref).default([]) }),
  description: "Form container with fields and explicit action buttons",
  component: ({ props, kids }) =>
    h(
      "form",
      { class: "oui-form", onsubmit: (e) => e.preventDefault() },
      kids(props.fields, { formName: props.name }),
      kids(props.buttons, { formName: props.name }),
    ),
});

export const library = createLibrary({
  root: "Stack",
  components: [
    Stack,
    Card,
    CardHeader,
    TextContent,
    Stat,
    Tag,
    Callout,
    Separator,
    Image,
    Tabs,
    TabItem,
    ListBlock,
    ListItem,
    Table,
    Col,
    BarChart,
    LineChart,
    PieChart,
    Series,
    Button,
    Buttons,
    Form,
    FormControl,
    Input,
    TextArea,
    Select,
    SelectItem,
    Checkbox,
    Slider,
  ],
  componentGroups: [
    { name: "Layout", components: ["Stack", "Card", "CardHeader", "Tabs", "TabItem", "Separator"] },
    { name: "Content", components: ["TextContent", "Stat", "Tag", "Callout", "Image", "ListBlock", "ListItem", "Table", "Col"] },
    { name: "Charts", components: ["BarChart", "LineChart", "PieChart", "Series"] },
    {
      name: "Input",
      components: ["Button", "Buttons", "Form", "FormControl", "Input", "TextArea", "Select", "SelectItem", "Checkbox", "Slider"],
      notes: ["Put Input, TextArea, Select, Checkbox and Slider inside FormControl for a label."],
    },
  ],
});
