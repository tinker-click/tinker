// Smoke test of library.js and the patterns the prompt teaches, without a
// browser: parse, evaluate with fake tool results, look at the result.
// Run: node check.mjs

import { createParser, createStore, evaluate, evaluateRoot, mergeStatements } from "@openuidev/lang-core";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { library } from "./src/library.js";

process.env.OPENUI_TELEMETRY_DISABLED = "1";

const parser = createParser(library.toJSONSchema(), library.root);

function run(code, results = {}) {
  const r = parser.parse(code);
  const store = createStore();
  store.initialize(r.stateDeclarations, {});
  const ctx = { getState: (n) => store.get(n), resolveRef: (n) => results[n] ?? null, functions: {}, actions: {} };
  const errors = [];
  const root = evaluateRoot(r, { ctx, library, store, errors });
  return { r, root, store, ctx, errors };
}

// A row action sets $selected to that row's id, then runs the mutation.
const todo = `root = Stack([list])
$selected = ""
todos = Query("items_list", {collection: "t.todos"}, {items: [], count: 0})
toggle = Mutation("items_update", {collection: "t.todos", id: $selected, changes: {done: true}})
list = ListBlock(rows)
rows = @Each(todos.items, "t", ListItem(t.title, t.done ? "Done" : "Open", "Done", Action([@Set($selected, t.id), @Run(toggle), @Run(todos)])))`;
{
  const items = [{ id: "a1", title: "Milk", done: false }, { id: "b2", title: "Eggs", done: true }];
  const { r, root, store, ctx } = run(todo, { todos: { items, count: 2 } });
  assert.deepEqual(r.meta.errors, []);
  const rowItems = root.props.children[0].props.items;
  assert.equal(rowItems.length, 2);
  assert.equal(rowItems[1].props.subtitle, "Done");
  const steps = rowItems[1].props.action.steps;
  assert.deepEqual(steps.map((s) => s.type), ["set", "run", "run"]);
  // What renderer.js does on click: evaluate the Set step's value now.
  store.set(steps[0].target, evaluate(steps[0].valueAST, ctx));
  assert.equal(store.get("$selected"), "b2", "the loop variable is captured in the action");
  const m = r.mutationStatements.find((x) => x.statementId === "toggle");
  assert.equal(evaluate(m.argsAST, ctx).id, "b2");
  console.log("ok  row actions capture the row");
}

// Every component of the library parses with its documented signature.
{
  const all = `root = Stack([h, t, st, tg, c, sep, tabs, tbl, bar, line, pie, form, card])
h = CardHeader("Title", "Sub")
t = TextContent("**Hi** there", "large")
st = Stat("Total", 42, "this week", "up")
tg = Tag("New", "success")
c = Callout("info", "Note", "Something")
sep = Separator()
tabs = Tabs([TabItem("a", "A", [t]), TabItem("b", "B", [st])])
tbl = Table([Col("Name", ["x", "y"]), Col("N", [1, 2], "number")])
bar = BarChart(["Jan", "Feb"], [Series("Sales", [3, 5])], "stacked")
line = LineChart(["Jan", "Feb"], [Series("Sales", [3, 5])])
pie = PieChart(["A", "B"], [1, 2], "donut")
form = Form("f", Buttons([Button("Save", @ToAssistant("save"))]), [FormControl("Name", Input("name", "Your name", "text", {required: true}, $name)), FormControl("Pick", Select("pick", [SelectItem("1", "One")], null, null, $pick)), FormControl("Ok", Checkbox("ok", "Agree", $ok)), FormControl("Vol", Slider("vol", 0, 10, 1, "Volume", $vol))])
card = Card([ListBlock([ListItem("One", "first")])], "sunk", "row")`;
  const { r, root } = run(all);
  assert.deepEqual(r.meta.errors, [], JSON.stringify(r.meta.errors));
  assert.equal(root.props.children.length, 13);
  console.log("ok  every component parses");
}

// A patch replaces statements by name; appending it has the same effect.
{
  const base = `root = Stack([a])\na = TextContent("one")`;
  const patch = `root = Stack([a, b])\nb = TextContent("two")`;
  const { root } = run(`${base}\n${patch}`);
  assert.equal(root.props.children.length, 2);
  assert.equal(mergeStatements(base, patch).split("\n").length, 3);
  console.log("ok  patches append");
}

// The examples in the OpenUI prompt parse without errors.
{
  const section = readFileSync(new URL("../../core/prompts/blocks/openui.md", import.meta.url), "utf8");
  const examples = [...section.matchAll(/```\r?\n([\s\S]*?)```/g)].map((m) => m[1]);
  assert.ok(examples.length > 0);
  for (const code of examples) {
    const { r, root } = run(code, {});
    assert.deepEqual(r.meta.errors, [], JSON.stringify(r.meta.errors));
    assert.deepEqual(r.meta.unresolved, []);
    assert.ok(root);
  }
  console.log(`ok  the prompt's examples parse (${examples.length})`);
}

// Unknown components are reported, not silently fine.
{
  const { r } = run(`root = Stack([x])\nx = Fancy("no")`);
  assert.ok(r.meta.errors.some((e) => e.code === "unknown-component"));
  console.log("ok  unknown components are errors");
}
