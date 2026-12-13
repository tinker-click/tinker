// Checks an openui-lang program the way renderer.js does when it loads one,
// without a browser: what it would report to the model (parse errors, unknown
// components, bad arguments, names used but never defined, no root, tools
// that do not exist). Queries show their defaults, as while an app streams in.
// Not covered: a component that fails while it is drawn, which needs the page.
// build.mjs bundles this, with cli for tinker.eval, into eval/src/openui_check.mjs.

import { createParser, createStore, enrichErrors, evaluate, evaluateRoot } from "@openuidev/lang-core";
import { library } from "./library.js";
import { specs } from "./tools.js";

const schema = library.toJSONSchema();
const names = Object.keys(library.components);
const tools = new Set(specs.map((t) => t.name));
const parser = createParser(schema, library.root);

// As renderer.js words them for `tinker.reportError`.
const describe = (e) =>
  [
    e.statementId ? `Statement \`${e.statementId}\`` : null,
    e.component ? `(${e.component})` : null,
    `${e.code}: ${e.message}`,
    e.hint ? `Hint: ${e.hint}` : null,
  ]
    .filter(Boolean)
    .join(" ");

/** The problems the app would report for `code`, worded as it reports them. */
export function check(code) {
  let result;
  try {
    result = parser.parse(code);
  } catch (e) {
    return [`parse-failed: the OpenUI program could not be parsed (${e.message}).`];
  }
  const store = createStore();
  store.initialize(result.stateDeclarations || {}, {});
  const unwrap = (v) => (v && typeof v === "object" && !Array.isArray(v) && "value" in v ? v.value : v);
  const ctx = {
    getState: (name) => unwrap(store.get(name)),
    resolveRef: (name) => {
      const q = result.queryStatements.find((x) => x.statementId === name);
      return q?.defaultsAST ? evaluate(q.defaultsAST, ctx) : null;
    },
    functions: {},
    actions: schema.actions,
  };
  const errors = [];
  let root = null;
  try {
    root = evaluateRoot(result, { ctx, library, store, errors });
  } catch (e) {
    errors.push({ code: "runtime-error", message: `Evaluating the program failed: ${e.message}` });
  }
  const found = [...enrichErrors(result.meta.errors.filter((e) => e.severity !== "warning"), schema, names), ...errors];
  if (result.meta.unresolved.length) {
    found.push({ code: "unresolved", message: `these names are used but never defined: ${result.meta.unresolved.join(", ")}` });
  }
  if (!root && !result.rootExpression) found.push({ code: "no-root", message: "nothing to show: the program has no `root = Stack(...)` statement" });
  for (const s of [...result.queryStatements, ...result.mutationStatements]) {
    let tool = null;
    try {
      tool = s.toolAST ? evaluate(s.toolAST, ctx) : null;
    } catch {
      // reported above as an evaluation error
    }
    if (typeof tool === "string" && !tools.has(tool)) {
      found.push({ code: "tool-not-found", statementId: s.statementId, message: `there is no tool "${tool}" (the tools are ${[...tools].join(", ")})` });
    }
  }
  return [...new Set(found.map(describe))];
}
