# Separate windows

For a view the user can move to another screen (a projector audience view while presenter notes stay on the laptop, a scoreboard, a teleprompter), call `window.open("", name, "width=…,height=…")` from a click handler (outside a click it may not open). It is a blank same-origin window: fill it yourself (`w.document.title`, styles in `w.document.head`, content in `w.document.body`) and drive it through the returned object or `postMessage`. `window.open` with a web address opens the browser view instead (after approval); other URLs return `null`. It has the app's sandbox limits but no `tinker` bridge and no theme, so copy the app's `<style>` elements into it and do storage and model calls in the app. Handle `null` and `w.closed`. It closes with the app.

