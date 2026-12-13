// Writes demo/index.html: an OpenUI app as a widget page (the widget runtime's
// CSS and kit, the built renderer), with a stand-in `window.tinker` that keeps
// storage in localStorage. For trying the renderer in a browser without the
// app: node build.mjs && node demo.mjs [program.oui], then serve demo/.

import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const src = join(here, "..", "..", "src-tauri", "src");
const read = (f) => readFileSync(join(src, f), "utf8");

const program =
  process.argv[2] ? readFileSync(process.argv[2], "utf8")
  : `root = Stack([header, kpis, tabs])
$category = "food"
$amount = ""
$note = ""
$selected = ""
header = CardHeader("Expenses", "This month")
expenses = Query("items_list", {collection: "demo.expenses"}, {items: [], count: 0})
kpis = Stack([total, count, biggest], "row")
total = Stat("Spent", @Round(@Sum(expenses.items.amount), 2), "all categories")
count = Stat("Entries", expenses.count)
biggest = Stat("Largest", @Max(expenses.items.amount), null, "up")
tabs = Tabs([TabItem("add", "Add", [form]), TabItem("list", "List", [table]), TabItem("chart", "Chart", [chart])])
form = Form("expense", Buttons([saveBtn]), [amountField, catField, noteField])
amountField = FormControl("Amount", Input("amount", "0.00", "number", {required: true, min: 0}, $amount))
catField = FormControl("Category", Select("category", [SelectItem("food", "Food"), SelectItem("travel", "Travel"), SelectItem("home", "Home")], null, null, $category))
noteField = FormControl("Note", Input("note", "What was it?", "text", null, $note))
add = Mutation("items_add", {collection: "demo.expenses", item: {amount: $amount * 1, category: $category, note: $note}})
remove = Mutation("items_remove", {collection: "demo.expenses", id: $selected})
saveBtn = Button("Add expense", Action([@Run(add), @Run(expenses), @Reset($amount, $note)]))
table = Table([Col("Note", expenses.items.note), Col("Category", @Each(expenses.items, "e", Tag(e.category, "info"))), Col("Amount", expenses.items.amount, "number"), Col("", @Each(expenses.items, "e", Button("Delete", Action([@Set($selected, e.id), @Run(remove), @Run(expenses)]), "tertiary", "destructive", "small")))])
chart = BarChart(["Food", "Travel", "Home"], [Series("Spent", [@Sum(@Filter(expenses.items, "category", "==", "food").amount), @Sum(@Filter(expenses.items, "category", "==", "travel").amount), @Sum(@Filter(expenses.items, "category", "==", "home").amount)])])`;

// The parts of window.tinker an OpenUI app uses.
const stub = `window.tinker = {
  storage: {
    get: async (k) => JSON.parse(localStorage.getItem(k) ?? "null"),
    set: async (k, v) => localStorage.setItem(k, JSON.stringify(v)),
  },
  answer: async (t) => { console.log("[answer]", t); document.title = "answer: " + t; },
  browse: async (u) => console.log("[browse]", u),
  fetch: async () => { throw new Error("no network in the demo"); },
  connector: async () => { throw new Error("no connectors in the demo"); },
  ask: async (p) => "(the model would answer: " + p + ")",
  reportError: (e, where) => console.error("[reportError]", where, e.message || e),
};`;

const esc = (s) => s.replace(/<\/script/gi, "<\\/script");
const page = (code, head = "") => `<!doctype html><html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">${head}
<title>OpenUI demo</title>
<style>${read("widget_runtime.css")}${read("widget_kit.css")}\nhtml{background:var(--tk-bg)}</style>
<script>${stub}</script><script>${read("widget_kit.js")}</script><script>${read("openui_renderer.js")}</script>
</head><body>
<script type="text/openui" id="openui-src">
${esc(code)}
</script>
</body></html>`;

// stream.html shows the program arriving the way the app sends it while the
// model writes: a preview page (core/src/openui.rs `stream_page`) that the
// host fills with the program so far, a few characters at a time.
const host = `<!doctype html><html><head><meta charset="utf-8"><title>OpenUI stream</title>
<style>html,body{margin:0;height:100%}iframe{border:0;width:100%;height:100%}</style></head><body>
<iframe id="f" src="preview.html"></iframe>
<script>
const code = ${JSON.stringify(program)};
const f = document.getElementById("f");
f.addEventListener("load", () => {
  let n = 0;
  const tick = setInterval(() => {
    n = Math.min(code.length, n + 40);
    f.contentWindow.postMessage({ __tenkts: "openui-stream", code: code.slice(0, n) }, "*");
    if (n === code.length) (clearInterval(tick), (document.title = "streamed"));
  }, 60);
});
</script></body></html>`;

mkdirSync(join(here, "demo"), { recursive: true });
writeFileSync(join(here, "demo", "index.html"), page(program));
writeFileSync(join(here, "demo", "preview.html"), page("", '<meta name="openui-stream">'));
writeFileSync(join(here, "demo", "stream.html"), host);
console.log("wrote demo/index.html, demo/stream.html");
