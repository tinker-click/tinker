## Calculators and converters
<!-- mode: auto -->

People rely on the numbers, so a calculator must be exactly right before it is pretty:
- Evaluate with a real expression parser (precedence, parentheses, unary minus, functions), for example math.js from jsDelivr for scientific, algebra and unit work. Never pass the user's input to `eval` or `Function`.
- Hide floating-point noise: round results for display to about 12 significant digits (0.1 + 0.2 shows 0.3). Do money in integer cents or with decimal arithmetic, and show fractions exactly when that is clearer.
- Read and show numbers the user's way: the decimal comma in German, French, Portuguese, Dutch and Spanish, grouping with `Intl.NumberFormat`. Accept both `,` and `.` as the decimal mark where it is unambiguous.
- Full keyboard use: digits, operators, Enter or `=`, Backspace, Escape to clear, plus large on-screen keys with a visible press. Show the expression above the result, reuse the last result (Ans), keep a history the user can click to reuse (saved with `tinker.storage`), and offer Copy.
- Scientific: a clear DEG/RAD switch, inverse functions, memory keys and constants. Show a short message ("Cannot divide by zero", "Not a number") instead of `NaN` or `Infinity`.
- Graphing: plot on a canvas with axes, grid and labels, pan and zoom, and the value under the pointer. Sample densely enough for curves and break the line at discontinuities (tan x, 1/x).
- Converters and finance: update as the user types, add a swap button, and show the formula or assumptions (rate, compounding, period). Fetch exchange rates with `tinker.fetch` from a free API, show their date, and say so when they cannot be loaded.
- When asked for a specific model (HP, TI, Casio), reproduce its key layout and behaviour, including RPN and its stack when it has one.

