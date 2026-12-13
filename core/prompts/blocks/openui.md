# OpenUI apps
<!-- tools: render_openui -->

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

- `Stack(children: any[], ...Flex)`: Layout container, a column unless direction is "row". The root Stack is the page, a centered column up to 720px.
- `Card(children: any[], variant?: "card" | "sunk" | "clear", ...Flex)`: Raised panel; "sunk" is recessed, "clear" has no frame. Cards in a row share its width. The variant comes before the layout: `Card([a, b], "card", "row", "m")`, never `Card([a, b], "row")`; write `null` for the default variant.
- `CardHeader(title?: string, subtitle?: string)`: Header with optional title and subtitle
- `TextContent(text: string, size?: "small" | "default" | "large" | "small-heavy" | "large-heavy")`: Text with markdown: **bold**, *italic*, `code`, lists, links.
- `Stat(label: string, value: any, hint?: string, trend?: "up" | "down" | "flat")`: A key number with its label (KPI tile). value: number or string. Optional hint line and trend arrow.
- `Tag(text: string, variant?: "neutral" | "info" | "success" | "warning" | "danger")`: Small status label (badge).
- `Callout(variant: "info" | "warning" | "error" | "success" | "neutral", title: string, description: string, visible?: $binding<boolean>)`: Callout banner. Optional visible is a reactive $boolean: when bound, the banner shows while it is true.
- `Separator(orientation?: "horizontal" | "vertical")`: Visual divider between content sections
- `Image(src: string, alt: string, width?: number)`: A picture from a data: URL (the page has no network access, so web addresses do not load).
- `Tabs(items: TabItem[])`: Tabbed container
- `TabItem(value: string, trigger: string, content: any[])`: value is unique id, trigger is tab label, content is array of components
- `ListBlock(items: ListItem[], variant?: "number" | "plain")`: A list of items, numbered by default (variant "plain" for none). Use @Each to build items from data.
- `ListItem(title: string, subtitle?: string, actionLabel?: string, action?: ActionExpression)`: With action: a button labelled actionLabel, or the whole row when there is none.
- `Table(columns: Col[])`: Data table, column-oriented. Each Col holds its own data array.
- `Col(label: string, data: any, type?: "string" | "number" | "action")`: One value per row: a plucked array (data.items.name), or @Each for components (Tag, Button).
- `BarChart(labels: string[], series: Series[], xLabel?: string, yLabel?: string, height?: number, variant?: "grouped" | "stacked")`: Vertical bars; use for comparing values across categories with one or more series
- `LineChart(labels: string[], series: Series[], xLabel?: string, yLabel?: string, height?: number, variant?: "linear" | "step")`: Lines over ordered labels (time); use for trends with one or more series
- `PieChart(labels: string[], values: number[], variant?: "pie" | "donut")`: Circular slices; use plucked arrays: PieChart(data.categories, data.values)
- `Series(category: string, values: number[])`: One data series: its name and one value per label
- `Button(label: string, action?: ActionExpression, variant?: "primary" | "secondary" | "tertiary", type?: "normal" | "destructive", size?: "small" | "medium" | "large")`: Primary by default; "tertiary" has no border; type "destructive" for deleting.
- `Buttons(buttons: Button[], direction?: "row" | "column")`: A row of buttons (or a column).
- `Form(name: string, buttons: Buttons, fields?: FormControl[])`: Form container with fields and explicit action buttons
- `FormControl(label: string, input: Input | TextArea | Select | Checkbox | Slider, hint?: string)`: Field with label, input component, and optional hint text
- `Input(name: string, placeholder?: string, type?: "text" | "email" | "password" | "number" | "url" | "date" | "time", rules?: Rules, value?: $binding<string>)`
- `TextArea(name: string, placeholder?: string, rows?: number, rules?: Rules, value?: $binding<string>)`
- `Select(name: string, items: SelectItem[], placeholder?: string, rules?: Rules, value?: $binding<string>)`
- `SelectItem(value: string, label: string)`: Option for Select
- `Checkbox(name: string, label: string, value?: $binding<boolean>)`: One checkbox with its label. Bind a $boolean to read or set it.
- `Slider(name: string, min: number, max: number, step?: number, label?: string, value?: $binding<number>)`: Numeric slider. Bind a $number to read or set it.

### Functions
`@`-functions compute values; use only these: `@Count(array)`, `@First(array)`, `@Last(array)`, `@Sum(numbers)`, `@Avg(numbers)`, `@Min(numbers)`, `@Max(numbers)`, `@Sort(array, field, direction?: "asc"|"desc")`, `@Filter(array, field, operator: "=="|"!="|">"|"<"|">="|"<="|"contains", value)`, `@Round(number, decimals?)`, `@Abs(number)`, `@Floor(number)`, `@Ceil(number)`.
`@Each(array, "x", Template(x.field))` builds one element per item; the loop variable exists only inside that inline template.

### Data, actions and state
- `q = Query("tool", {args}, {defaults}, refreshSeconds?)`: fetched at once and again when a $variable in its args changes; shows `defaults` (the result's shape, few rows) until then.
- `m = Mutation("tool", {args})`: runs only in an action; `m.status` is "idle" | "loading" | "success" | "error", `m.data`, `m.error`.
- Actions (`ActionExpression` props): one step, or `Action([steps])` run in order: `@Run(queryOrMutation)` (re-fetch, or run; a failed mutation stops the rest), `@Set($var, value)`, `@Reset($var, …)` (back to defaults), `@ToAssistant("message", context?)` (sent to you as the user's next request, with the form's fields), `@OpenUrl(url)` (browser view). A Button without an action sends its label to you.
- A Form groups fields by `name`; to use a field's value in Query/Mutation args, bind it to a $variable (last argument). Save with `Action([@Run(add), @Run(list), @Reset($title)])`.
- To act on one row (mark done, delete), set a $variable to its id first: `@Each(todos.items, "t", ListItem(t.title, t.done ? "Done" : "Open", "Done", Action([@Set($selected, t.id), @Run(markDone), @Run(todos)])))` with `markDone = Mutation("items_update", {collection: "todo-app.todos", id: $selected, changes: {done: true}})`.

### Tools for Query and Mutation
- `items_list({collection})` → `{items, count}`: Read a saved collection of records (kept across restarts, newest last). Name collections after the app and what they hold, e.g. "expenses-tracker.expenses". Each item has an `id` and `created` (ISO time) besides its own fields.
- `items_add({collection, item})` → `{item}`: Add a record to a collection. Returns it with its new `id`.
- `items_update({collection, id, changes})` → `{item}`: Change some fields of one record (by `id`).
- `items_remove({collection, id})` → `{removed}`: Delete one record (by `id`).
- `items_clear({collection})` → `{removed}`: Delete every record of a collection.
- `value_get({key, fallback?})` → `{value}`: Read one saved value (a setting, a counter, a note), or `fallback` when none is saved yet.
- `value_set({key, value})` → `{value}`: Save one value under a key.
- `now({})` → `{iso, date, time, hour, minute, second, timestamp}`: The current local date and time. Query it with a refresh interval (seconds) for a live clock.
- `http_json({url, method?, body?})` → `{status, data, text}`: A web request (the user approves each new site). Returns the status and the body: parsed as `data` when it is JSON, else as `text`. Use it with public JSON APIs that need no key.
- `connector({id, tool, args?})` → `{}`: Call a tool of a connector the user set up (email, databases, …; see the Connectors section), e.g. {id: "sqlite", tool: "query", args: {sql: "select …"}}. Returns that tool's result object.
- `ask_ai({prompt, system?})` → `{text}`: Ask a language model and get text back (translate, summarize, classify, write). Use it as a Mutation fired by a button, with the user's input in the prompt.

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

