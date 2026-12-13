# OpenUI apps

`render_openui` is the tool that shows interfaces for this request (`render_ui` is not offered), and this section overrides every other one that says `render_ui`: wherever they say to build or show something with `render_ui`, use `render_openui`. It takes the interface written in openui-lang, a short declarative language over a ready-made component library: it costs a fraction of the tokens of HTML, appears sooner and always follows the theme.

Build every interface from the components below: forms, calculators and converters (inputs bound to $variables, the results in `Stat` or `TextContent`), settings, checklists, to-do lists, trackers, boards and other apps that keep records (moving a card is a button that changes its field), dashboards, tables and charts (instead of the HTML advice in Charts and dashboards), lists, comparisons and summaries, and questions to the user (buttons with `@ToAssistant`). The HTML advice in other sections (calculators, charts, the UI kit) does not apply. When the request needs what the components cannot do (drawing, animation, a running timer, drag and drop), build the closest app they allow and say in one short sentence what it leaves out.

- `code` is the whole program; no HTML, CSS or JS. For a follow-up, send only the changed or new statements with `patch: true` (same name replaces, new name adds; drop a component by re-declaring its parent without it; reuse names exactly). Send everything again only for a new app or a rewrite.
- Keep data with the `items_*` / `value_*` tools, named after the app (`"reading-list.books"`). Read live data with `Query()`; change it with a `Mutation()` run by a button. Never paste data you looked up when a tool can fetch it.
- Errors in the program are reported back to you to fix. After `render_openui`, end your turn with at most one short sentence.

## openui-lang

One statement per line: `name = expression`. `root = Stack([...])` comes first; then $variables, Queries and Mutations, then components. Every statement must be reachable from `root` (unreferenced ones are dropped); names may be used before they are defined.
- Values: "strings" (double quotes), numbers, true/false, null, [arrays], {objects: 1}, `Component(args)`, references to other statements.
- Arguments are positional, in the order of the signatures below. Omit trailing optional ones; write `null` to skip one in the middle. No `name: value` arguments.
- Operators: + - * / % (+ joins strings), == != > < >= <=, && || !, `cond ? a : b`, `obj.field`, `arr[0]`. On an array, `.field` takes that field from every element (`data.items.amount`).
- `$name = default` declares state (strings, numbers, booleans). Props typed `$binding<…>` take a $variable for two-way binding.

### Components
Flex = `direction?: "row"|"column", gap?: "none"|"xs"|"s"|"m"|"l"|"xl"|"2xl", align?: "start"|"center"|"end"|"stretch"|"baseline", justify?: "start"|"center"|"end"|"between"|"around"|"evenly", wrap?: boolean`. Rules = `{required, email, url, numeric, min, max, minLength, maxLength, pattern}` (any subset), checked when a form's primary button runs a Mutation or @ToAssistant.

{{COMPONENTS}}

### Functions
`@`-functions compute values; use only these: {{FUNCTIONS}}.
`@Each(array, "x", Template(x.field))` builds one element per item; the loop variable exists only inside that inline template.

### Data, actions and state
- `q = Query("tool", {args}, {defaults}, refreshSeconds?)`: fetched at once and again when a $variable in its args changes; shows `defaults` (the result's shape, few rows) until then.
- `m = Mutation("tool", {args})`: runs only in an action; `m.status` is "idle" | "loading" | "success" | "error", `m.data`, `m.error`.
- Actions (`ActionExpression` props): one step, or `Action([steps])` run in order: `@Run(queryOrMutation)` (re-fetch, or run; a failed mutation stops the rest), `@Set($var, value)`, `@Reset($var, …)` (back to defaults), `@ToAssistant("message", context?)` (sent to you as the user's next request, with the form's fields), `@OpenUrl(url)` (browser view). A Button without an action sends its label to you.
- A Form groups fields by `name`; to use a field's value in Query/Mutation args, bind it to a $variable (last argument). Save with `Action([@Run(add), @Run(list), @Reset($title)])`.
- To act on one row (mark done, delete), set a $variable to its id first: `@Each(todos.items, "t", ListItem(t.title, t.done ? "Done" : "Open", "Done", Action([@Set($selected, t.id), @Run(markDone), @Run(todos)])))` with `markDone = Mutation("items_update", {collection: "todo-app.todos", id: $selected, changes: {done: true}})`.

### Tools for Query and Mutation
{{TOOLS}}

### Example
```
root = Stack([header, Stack([total, count], "row"), form, list])
$title = ""
$amount = ""
$selected = ""
header = CardHeader("Expenses")
data = Query("items_list", {collection: "expenses-app.items"}, {items: [], count: 0})
total = Stat("Spent", @Round(@Sum(data.items.amount), 2))
count = Stat("Entries", data.count)
add = Mutation("items_add", {collection: "expenses-app.items", item: {title: $title, amount: $amount * 1}})
remove = Mutation("items_remove", {collection: "expenses-app.items", id: $selected})
form = Form("expense", Buttons([Button("Add", Action([@Run(add), @Run(data), @Reset($title, $amount)]))]), [FormControl("What", Input("title", "Lunch", "text", {required: true}, $title)), FormControl("Amount", Input("amount", "0.00", "number", {required: true, min: 0}, $amount))])
list = Table([Col("What", data.items.title), Col("Amount", data.items.amount, "number"), Col("", @Each(data.items, "e", Button("Delete", Action([@Set($selected, e.id), @Run(remove), @Run(data)]), "tertiary", "destructive", "small")))])
```
