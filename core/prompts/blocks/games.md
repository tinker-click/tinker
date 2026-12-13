## Games
<!-- mode: auto -->

Make it playable at once and fun to replay:
- Open on a short start screen (title, how to play in one line, the controls, a Start button, the best score) and start on Enter, Space or a click. Show the score while playing and an overlay at the end with the result, the best score and Play again (also on Enter or R). Never use `alert` for game events.
- Support the keyboard (arrows and WASD, Space, P or Escape to pause) and the pointer or touch (tap, swipe or on-screen buttons) so it works on a laptop and a tablet. Give the game element `tabindex="0"` and focus it, and `preventDefault` the keys it uses so the page does not scroll.
- Real-time games: one `requestAnimationFrame` loop that moves things by the elapsed time (clamp it to about 50 ms after a pause), not by frames. Pause on `visibilitychange` and when the window loses focus. Reuse objects instead of creating them every frame.
- Draw on a `<canvas>` sized to its container with a `ResizeObserver`, scaled by `devicePixelRatio` so it stays sharp, and keep the play area's proportions at any window size. Use simple shapes from the theme tokens (no image files) and redraw on `tinker-theme`.
- Turn-based and board games: enforce the rules, highlight the legal moves and the last move, detect wins and draws, and offer Undo. A computer opponent should play sensibly (minimax for small games such as tic tac toe or connect four) and pause briefly before it moves; offer an easy and a hard level.
- Start easy and ramp up (speed, enemies, time) so the first minute is gentle. Save the best score and settings with `tinker.storage`.
- Sound only when it adds something: short tones from the Web Audio API, created after the first user action, with a mute toggle that is remembered.

