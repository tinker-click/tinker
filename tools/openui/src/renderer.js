// Runs an OpenUI app in a widget. The page carries the program in
// <script type="text/openui" id="openui-src"> (see core/src/openui.rs); this
// parses it with lang-core, keeps its $variables and Query/Mutation results,
// draws the components of library.js and carries out button actions.
//
// It follows @openuidev/react-lang's Renderer (useOpenUIState): the same
// store layout ($variables at the top, form fields under the form's name),
// the same evaluation context and the same action steps. Problems the model
// can fix (unknown components, bad arguments, unknown tools) go to
// `tinker.reportError`, so auto-fix sends them back to the model.

import {
  ACTION_STEPS,
  BuiltinActionType,
  createParser,
  createQueryManager,
  createStreamingParser,
  createStore,
  enrichErrors,
  evaluate,
  evaluateRoot,
  parseStructuredRules,
  resolveStateField,
  validate,
} from "@openuidev/lang-core";
import css from "./renderer.css";
import { h, morph } from "./dom.js";
import { library } from "./library.js";
import { provider } from "./tools.js";

const unwrap = (v) => (v && typeof v === "object" && !Array.isArray(v) && "value" in v ? v.value : v);
const plain = (state) => {
  if (!state || typeof state !== "object") return state;
  return Object.fromEntries(
    Object.entries(state).map(([k, v]) => [k, v && typeof v === "object" && !Array.isArray(v) && !("value" in v) ? plain(v) : unwrap(v)]),
  );
};

const reported = new Set();
function report(text) {
  if (reported.has(text)) return;
  reported.add(text);
  const err = new Error(text);
  if (window.tinker?.reportError) window.tinker.reportError(err, "OpenUI");
  else console.error("[OpenUI]", text);
}
const describe = (e) =>
  [
    e.statementId ? `Statement \`${e.statementId}\`` : null,
    e.component ? `(${e.component})` : null,
    `${e.code}: ${e.message}`,
    e.hint ? `Hint: ${e.hint}` : null,
  ]
    .filter(Boolean)
    .join(" ");

function start() {
  const src = document.getElementById("openui-src");
  if (!src) return;
  const source = src.textContent.replace(/<\\\/script/gi, "</script");
  document.head.append(h("style", {}, css));
  const mount = h("div", { id: "openui-root" });
  document.body.append(mount);

  // A preview while the model is still writing the program: TenKts sends
  // the program so far (`openui-stream` messages) and the finished app
  // replaces this page. Nothing runs until then: no tools, no actions, no
  // error reports, and queries show their defaults.
  const streaming = !!document.querySelector('meta[name="openui-stream"]');

  const schema = library.toJSONSchema();
  const names = Object.keys(library.components);
  const stream = createStreamingParser(schema, library.root);
  let result;
  try {
    result = streaming ? stream.set(source, false) : createParser(schema, library.root).parse(source);
  } catch (e) {
    report(`parse-failed: the OpenUI program could not be parsed (${e.message}).`);
    return;
  }

  const store = createStore();
  const queries = createQueryManager(streaming ? null : provider);
  if (!streaming) queries.activate();
  store.initialize(result.stateDeclarations || {}, {});

  const ctx = {
    getState: (name) => unwrap(store.get(name)),
    resolveRef: (name) => {
      if (!streaming) return queries.getMutationResult(name) ?? queries.getResult(name);
      const q = result.queryStatements.find((x) => x.statementId === name);
      return q?.defaultsAST ? evaluate(q.defaultsAST, ctx) : null;
    },
    functions: {},
    actions: schema.actions,
  };

  if (streaming) {
    window.addEventListener("message", (e) => {
      const m = e.data;
      if (e.source !== window.parent || m?.__tenkts !== "openui-stream" || typeof m.code !== "string") return;
      try {
        result = stream.set(m.code, false);
      } catch {
        return; // a half-written line; the next piece fixes it
      }
      // Defaults still being written keep updating (they stay "pristine").
      store.initialize(result.stateDeclarations || {}, {});
      schedule();
    });
  }

  // Query() calls: evaluated again whenever a $variable changes; the query
  // manager only fetches when a call's arguments or dependencies changed.
  const runQueries = () => {
    if (streaming) return;
    const snapshot = store.getSnapshot();
    queries.evaluateQueries(
      result.queryStatements.map((q) => {
        const deps = {};
        for (const ref of q.deps || []) deps[ref] = snapshot[ref];
        return {
          statementId: q.statementId,
          toolName: q.toolAST ? evaluate(q.toolAST, ctx) : "",
          args: q.argsAST ? evaluate(q.argsAST, ctx) : null,
          defaults: q.defaultsAST ? evaluate(q.defaultsAST, ctx) : null,
          refreshInterval: q.refreshAST ? evaluate(q.refreshAST, ctx) : undefined,
          deps: Object.keys(deps).length ? deps : undefined,
          complete: q.complete,
        };
      }),
    );
  };
  queries.registerMutations(
    result.mutationStatements.map((m) => ({ statementId: m.statementId, toolName: m.toolAST ? evaluate(m.toolAST, ctx) : "" })),
  );

  // ── Form fields ───────────────────────────────────────────────────────────
  const getField = (form, name) => {
    if (!form) return unwrap(store.get(name));
    const data = store.get(form);
    return data && typeof data === "object" && !Array.isArray(data) ? unwrap(data[name]) : undefined;
  };
  const putField = (form, name, value) => {
    const wrapped = { value };
    if (!form) return store.set(name, wrapped);
    const data = store.get(form);
    store.set(form, { ...(data && typeof data === "object" && !Array.isArray(data) ? data : {}), [name]: wrapped });
  };
  let forms = {};
  const fieldErrors = new Map();
  const validateForm = (form) => {
    let ok = true;
    for (const [name, f] of Object.entries(forms[form] || {})) {
      const msg = validate(f.get(), f.rules);
      if (msg) {
        ok = false;
        fieldErrors.set(`${form}:${name}`, msg);
      } else fieldErrors.delete(`${form}:${name}`);
    }
    schedule();
    return ok;
  };
  const formState = (form) => {
    if (form && store.get(form)) return plain({ [form]: store.get(form) });
    return plain(store.getSnapshot());
  };

  // ── Actions ───────────────────────────────────────────────────────────────
  const onAction = (event) => {
    const t = window.tinker;
    if (event.type === BuiltinActionType.OpenUrl) {
      if (event.params.url) t?.browse(event.params.url);
      return;
    }
    if (event.type === BuiltinActionType.ContinueConversation) {
      const extra = {};
      if (event.params.context !== undefined) extra.context = event.params.context;
      const fields = event.formState && Object.fromEntries(Object.entries(event.formState).filter(([, v]) => v != null && v !== ""));
      if (fields && Object.keys(fields).length) extra.fields = fields;
      const message = event.humanFriendlyMessage || "Continue";
      t?.answer(Object.keys(extra).length ? `${message}\n\n(From the interface: ${JSON.stringify(extra)})` : message);
      return;
    }
    console.warn("[OpenUI] unhandled action", event);
  };

  const act = async (label, form, action, primary) => {
    if (streaming) return;
    const plan = action && "steps" in action ? action : null;
    const needsValid = !plan || plan.steps.some((s) => s.type === ACTION_STEPS.ToAssistant || s.type === "custom_action" || (s.type === ACTION_STEPS.Run && s.refType === "mutation"));
    if (primary && form && needsValid && !validateForm(form)) return;
    if (action && !plan) {
      // A legacy action object: { type, url?, context?, params? }.
      const params = { ...(action.params || {}) };
      if (action.url) params.url = action.url;
      if (action.context) params.context = action.context;
      return onAction({ type: action.type || BuiltinActionType.ContinueConversation, params, humanFriendlyMessage: label, formState: formState(form), formName: form });
    }
    if (!plan) {
      return onAction({ type: BuiltinActionType.ContinueConversation, params: {}, humanFriendlyMessage: label, formState: formState(form), formName: form });
    }
    for (const step of plan.steps) {
      switch (step.type) {
        case ACTION_STEPS.Run:
          if (step.refType === "mutation") {
            const m = result.mutationStatements.find((x) => x.statementId === step.statementId);
            const args = m?.argsAST ? evaluate(m.argsAST, ctx) : {};
            schedule();
            if (!(await queries.fireMutation(step.statementId, args))) return;
          } else queries.invalidate([step.statementId]);
          break;
        case ACTION_STEPS.ToAssistant:
          onAction({ type: BuiltinActionType.ContinueConversation, params: step.context !== undefined ? { context: step.context } : {}, humanFriendlyMessage: step.message, formState: formState(form), formName: form });
          break;
        case ACTION_STEPS.OpenUrl:
          onAction({ type: BuiltinActionType.OpenUrl, params: { url: step.url }, humanFriendlyMessage: "", formName: form });
          break;
        case "custom_action":
          onAction({ type: step.name, params: step.params, humanFriendlyMessage: "", formState: formState(form), formName: form });
          break;
        case ACTION_STEPS.Set:
          if (step.valueAST) store.set(step.target, evaluate(step.valueAST, ctx));
          break;
        case ACTION_STEPS.Reset: {
          const decls = result.stateDeclarations || {};
          for (const target of step.targets) store.set(target, decls[target] ?? null, { pristine: true });
          break;
        }
      }
    }
  };

  // What components get besides their props (see library.js).
  const local = new Map();
  const rt = {
    field: (name, binding, form) =>
      resolveStateField(name, binding, store, ctx, (n) => getField(form, n), (n, v) => putField(form, n, v)),
    setField: (field, form, name, value) => {
      fieldErrors.delete(`${form}:${name}`);
      field.setValue(value);
    },
    register: (form, name, rules, get) => {
      const parsed = parseStructuredRules(rules);
      if (form && parsed.length) (forms[form] ||= {})[name] = { rules: parsed, get };
    },
    fieldError: (form, name) => fieldErrors.get(`${form}:${name}`),
    act,
    busy: (action) =>
      !!action?.steps?.some((s) => s.type === ACTION_STEPS.Run && s.refType === "mutation" && queries.getMutationResult(s.statementId)?.status === "loading"),
    loading: () => queries.isAnyLoading(),
    local,
    refresh: () => schedule(),
  };

  // ── Drawing ───────────────────────────────────────────────────────────────
  let errors = [];
  const draw = (value, scope) => {
    if (value == null || value === false) return null;
    if (typeof value === "string" || typeof value === "number" || typeof value === "boolean") return String(value);
    if (Array.isArray(value)) return value.map((v) => draw(v, scope));
    if (typeof value !== "object" || value.type !== "element") return null;
    const comp = library.components[value.typeName]?.component;
    if (!comp) return null;
    try {
      return comp({ props: value.props, kids: (v, more) => draw(v, more ? { ...scope, ...more } : scope), rt, scope, id: value.statementId });
    } catch (e) {
      errors.push({ source: "runtime", code: "render-error", component: value.typeName, statementId: value.statementId, message: `${value.typeName} could not be drawn: ${e.message}` });
      return null;
    }
  };

  const render = () => {
    errors = [];
    forms = {};
    let root = null;
    try {
      root = evaluateRoot(result, { ctx, library, store, errors });
    } catch (e) {
      errors.push({ source: "runtime", code: "runtime-error", message: `Evaluating the program failed: ${e.message}` });
    }
    morph(mount, h("div", { id: "openui-root" }, draw(root, {})));
    if (!streaming) checkErrors(root);
  };

  // Changes made together draw once. A microtask rather than an animation
  // frame: frames pause in a hidden page, and a parked task keeps working.
  let pending = false;
  function schedule() {
    if (pending) return;
    pending = true;
    queueMicrotask(() => {
      pending = false;
      render();
    });
  }

  function checkErrors(root) {
    const parse = enrichErrors(
      result.meta.errors.filter((e) => e.severity !== "warning"),
      schema,
      names,
    );
    const found = [...parse, ...errors];
    if (result.meta.unresolved.length) {
      found.push({ code: "unresolved", message: `these names are used but never defined: ${result.meta.unresolved.join(", ")}` });
    }
    if (!root && !result.rootExpression) found.push({ code: "no-root", message: "nothing to show: the program has no `root = Stack(...)` statement" });
    for (const e of queries.getSnapshot().__openui_errors) if (e.code === "tool-not-found") found.push(e);
    for (const e of found) report(describe(e));
  }

  store.subscribe(() => {
    runQueries();
    schedule();
  });
  queries.subscribe(schedule);
  runQueries();
  render();
  window.__openui = { source, result: () => result, store, queries, streaming };
}

if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", start);
else start();
