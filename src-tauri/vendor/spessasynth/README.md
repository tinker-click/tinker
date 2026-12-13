# SpessaSynth (vendored)

The SoundFont synthesizer behind `tk.synth` (`src/widget_kit.js`), from
[spessasynth_lib](https://github.com/spessasus/spessasynth_lib) 4.3.14 and spessasynth_core 4.3.22
(Apache-2.0, see `LICENSE`). Widget pages load both files from the widget scheme only when an app first
makes a sound (`src/widgets.rs`), so apps without music never pay for them.

- `synth.js`: `WorkletSynthesizer` and `Sequencer`, bundled with their spessasynth_core imports into one
  script that sets `window.SpessaSynth`.
- `synth_worklet.js`: the library's own `dist/spessasynth_processor.min.js`, unmodified except for the
  `sourceMappingURL` line, which is removed.

To update, in an empty folder:

```
npm i --ignore-scripts spessasynth_lib@<version> esbuild
echo 'export { WorkletSynthesizer, Sequencer } from "spessasynth_lib";' > entry.js
npx esbuild entry.js --bundle --minify --format=iife --global-name=SpessaSynth --target=es2022 --outfile=synth.js
```

then copy `synth.js` and `node_modules/spessasynth_lib/dist/spessasynth_processor.min.js` (as
`synth_worklet.js`, without its last `sourceMappingURL` line) here, and change the versions above.
