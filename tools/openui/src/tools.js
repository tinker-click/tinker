// The tools an OpenUI app reaches with Query() and Mutation(). They run in
// the widget on top of the `window.tinker` bridge, so the usual approvals
// apply (web requests, connectors). `specs` describes them for the prompt
// (build.mjs); `provider` runs them (renderer.js).

import { ToolNotFoundError } from "@openuidev/lang-core";

const obj = (properties, required = Object.keys(properties)) => ({ type: "object", properties, required });
const str = (description) => ({ type: "string", description });
const any = (description) => ({ description });

export const specs = [
  {
    name: "items_list",
    description:
      "Read a saved collection of records (kept across restarts, newest last). Name collections after the app and what they hold, e.g. \"expenses-tracker.expenses\". Each item has an `id` and `created` (ISO time) besides its own fields.",
    inputSchema: obj({ collection: str("Collection name") }),
    outputSchema: obj({ items: { type: "array", items: { type: "object" } }, count: { type: "number" } }),
    annotations: { readOnlyHint: true },
  },
  {
    name: "items_add",
    description: "Add a record to a collection. Returns it with its new `id`.",
    inputSchema: obj({ collection: str("Collection name"), item: { type: "object", description: "The record's fields" } }),
    outputSchema: obj({ item: { type: "object" } }),
  },
  {
    name: "items_update",
    description: "Change some fields of one record (by `id`).",
    inputSchema: obj({ collection: str("Collection name"), id: str("The record's id"), changes: { type: "object", description: "Fields to set" } }),
    outputSchema: obj({ item: { type: "object" } }),
  },
  {
    name: "items_remove",
    description: "Delete one record (by `id`).",
    inputSchema: obj({ collection: str("Collection name"), id: str("The record's id") }),
    outputSchema: obj({ removed: { type: "boolean" } }),
    annotations: { destructiveHint: true },
  },
  {
    name: "items_clear",
    description: "Delete every record of a collection.",
    inputSchema: obj({ collection: str("Collection name") }),
    outputSchema: obj({ removed: { type: "number" } }),
    annotations: { destructiveHint: true },
  },
  {
    name: "value_get",
    description: "Read one saved value (a setting, a counter, a note), or `fallback` when none is saved yet.",
    inputSchema: obj({ key: str("Key, named after the app"), fallback: any("Value when nothing is saved") }, ["key"]),
    outputSchema: obj({ value: any("The value") }),
    annotations: { readOnlyHint: true },
  },
  {
    name: "value_set",
    description: "Save one value under a key.",
    inputSchema: obj({ key: str("Key"), value: any("Any JSON value") }),
    outputSchema: obj({ value: any("The value") }),
  },
  {
    name: "now",
    description: "The current local date and time. Query it with a refresh interval (seconds) for a live clock.",
    inputSchema: obj({}),
    outputSchema: obj({ iso: str(""), date: str("e.g. Friday 24 October 2026"), time: str("e.g. 14:05:09"), hour: { type: "number" }, minute: { type: "number" }, second: { type: "number" }, timestamp: { type: "number" } }),
    annotations: { readOnlyHint: true },
  },
  {
    name: "http_json",
    description:
      "A web request (the user approves each new site). Returns the status and the body: parsed as `data` when it is JSON, else as `text`. Use it with public JSON APIs that need no key.",
    inputSchema: obj({ url: str("Full URL"), method: str("GET (default), POST, …"), body: any("JSON body for POST/PUT") }, ["url"]),
    outputSchema: obj({ status: { type: "number" }, data: any("Parsed JSON"), text: str("Body when it is not JSON") }),
    annotations: { readOnlyHint: true },
  },
  {
    name: "connector",
    description:
      "Call a tool of a connector the user set up (email, databases, …; see the Connectors section), e.g. {id: \"sqlite\", tool: \"query\", args: {sql: \"select …\"}}. Returns that tool's result object.",
    inputSchema: obj({ id: str("Connector id"), tool: str("Tool name"), args: { type: "object", description: "The tool's arguments" } }, ["id", "tool"]),
    outputSchema: obj({}),
  },
  {
    name: "ask_ai",
    description:
      "Ask a language model and get text back (translate, summarize, classify, write). Use it as a Mutation fired by a button, with the user's input in the prompt.",
    inputSchema: obj({ prompt: str("The request"), system: str("Optional instructions") }, ["prompt"]),
    outputSchema: obj({ text: str("The answer") }),
  },
];

const bridge = () => {
  if (!window.tinker) throw new Error("This works only inside TenKts.");
  return window.tinker;
};
const key = (collection) => {
  const name = String(collection || "").trim();
  if (!name) throw new Error("`collection` is required.");
  return `openui:items:${name}`;
};
const load = async (collection) => {
  const v = await bridge().storage.get(key(collection));
  return Array.isArray(v) ? v : [];
};
const save = (collection, items) => bridge().storage.set(key(collection), items);
const newId = () => Date.now().toString(36) + Math.random().toString(36).slice(2, 6);

// Writes to one collection happen one after another, so two quick clicks
// never lose a record.
let queue = Promise.resolve();
const serial = (fn) => (queue = queue.then(fn, fn));

const run = {
  items_list: async ({ collection }) => {
    const items = await load(collection);
    return { items, count: items.length };
  },
  items_add: ({ collection, item }) =>
    serial(async () => {
      const items = await load(collection);
      const record = { ...(item && typeof item === "object" ? item : { value: item }), id: newId(), created: new Date().toISOString() };
      items.push(record);
      await save(collection, items);
      return { item: record };
    }),
  items_update: ({ collection, id, changes }) =>
    serial(async () => {
      const items = await load(collection);
      const i = items.findIndex((it) => String(it.id) === String(id));
      if (i < 0) throw new Error(`No item with id ${id} in ${collection}.`);
      items[i] = { ...items[i], ...(changes || {}), id: items[i].id };
      await save(collection, items);
      return { item: items[i] };
    }),
  items_remove: ({ collection, id }) =>
    serial(async () => {
      const items = await load(collection);
      const kept = items.filter((it) => String(it.id) !== String(id));
      await save(collection, kept);
      return { removed: kept.length < items.length };
    }),
  items_clear: ({ collection }) =>
    serial(async () => {
      const n = (await load(collection)).length;
      await save(collection, []);
      return { removed: n };
    }),
  value_get: async ({ key: k, fallback }) => {
    const v = await bridge().storage.get(`openui:value:${k}`);
    return { value: v ?? fallback ?? null };
  },
  value_set: async ({ key: k, value }) => {
    await bridge().storage.set(`openui:value:${k}`, value);
    return { value };
  },
  now: async () => {
    const d = new Date();
    return {
      iso: d.toISOString(),
      date: d.toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long", year: "numeric" }),
      time: d.toLocaleTimeString(),
      hour: d.getHours(),
      minute: d.getMinutes(),
      second: d.getSeconds(),
      timestamp: d.getTime(),
    };
  },
  http_json: async ({ url, method, body }) => {
    const opts = { method: method || "GET" };
    if (body !== undefined && body !== null) {
      opts.body = typeof body === "string" ? body : JSON.stringify(body);
      opts.headers = { "Content-Type": "application/json" };
    }
    const res = await bridge().fetch(url, opts);
    try {
      return { status: res.status, data: JSON.parse(res.body) };
    } catch {
      return { status: res.status, text: res.body };
    }
  },
  connector: ({ id, tool, args }) => bridge().connector(id, tool, args || {}),
  ask_ai: async ({ prompt, system }) => ({ text: await bridge().ask(prompt, system ? { system } : {}) }),
};

export const provider = {
  async callTool(name, args) {
    const fn = run[name];
    if (!fn) throw new ToolNotFoundError(name, Object.keys(run));
    return fn(args || {});
  },
};
