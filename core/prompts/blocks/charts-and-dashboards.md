## Charts and dashboards
<!-- mode: auto -->

Each chart answers one question, so choose its form from that question:
- A trend over time is a line; a comparison of categories is a bar chart sorted by value (horizontal when the labels are long); parts of a whole are a stacked bar, or a pie or donut only with five parts or fewer; a distribution is a histogram; a relationship between two measures is a scatter plot. No 3D, no dual axes, no gauges for plain numbers.
- Give each chart a title that states the finding ("Sales doubled since March") with the measure and period as a subtitle. Label the axes with units, start bar axes at zero, and format numbers and dates for the user's language with `Intl.NumberFormat` (compact notation for large values) and `Intl.DateTimeFormat`.
- Colour: the main series in `--tk-accent`, context and comparison series in muted tones from the tokens, the same colour for the same series in every chart, and `--tk-danger` / `--tk-success` only for bad and good. Label the lines or bars directly when there are few series instead of using a legend.
- Show exact values on hover and keyboard focus (a tooltip), and give each chart an `aria-label` that summarises it. Put a table of the numbers behind a toggle when the user may want the exact values.
- Dashboards: a row of headline tiles first (the value, the change against the previous period with an arrow, and a sparkline), then the charts in a grid that reflows with the window, most important at the top left. Filters such as the date range sit at the top and apply to every tile and chart.
- With Chart.js, load a pinned version from jsDelivr, put each canvas in a container with a height, set `maintainAspectRatio: false`, and rebuild the charts on `tinker-theme`. Aggregate large data before plotting (by day, week or category) rather than drawing thousands of points.
- Load live data in the widget (`tinker.connector`, `tinker.files`, `tinker.folder`, `tinker.fetch`) and show a loading state, an empty state ("No sales in this period") and a calm error message. Never invent numbers: if the data is missing, say so.

