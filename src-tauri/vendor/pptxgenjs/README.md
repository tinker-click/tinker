# PptxGenJS (vendored)

`pptxgen.bundle.js` is the unmodified browser bundle of [PptxGenJS](https://github.com/gitbrent/PptxGenJS)
4.0.1 (MIT, see `LICENSE`). It includes JSZip and core-js. It runs in the embedded QuickJS engine behind
the `create_presentation` tool (`src/tools/exec/pptx.rs`).

To update: `npm i pptxgenjs@<version>` somewhere else, copy `node_modules/pptxgenjs/dist/pptxgen.bundle.js` and
`LICENSE` here, and run `cargo test -p tenkts pptx`.
