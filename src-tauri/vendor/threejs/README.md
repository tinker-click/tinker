# three.js (vendored)

`three.min.js` is the unmodified minified build of [three.js](https://github.com/mrdoob/three.js) r128
(MIT, see `LICENSE`). The Tutorial chip's 3D Tic Tac Toe (`samples/tic-tac-toe-3d.html`) gets it inline,
in place of its CDN `<script>`, so the tutorial works offline (`src/commands/samples.rs`).

To update: copy `https://cdnjs.cloudflare.com/ajax/libs/three.js/<version>/three.min.js` here, change the
version in the sample's `<script src>` to match, and run `cargo test -p tenkts samples`.
