# External JavaScript libraries in the apps

The generated apps load JavaScript libraries from public CDNs. This page lists every library found in the apps so far, and the local copy of each one kept in `tinker.click.site/public/cdn`.

The survey was made on 2026-11-06 from the server database `D:\tinker\logs\tinker-1793948177.sqlite` (1,025 apps, 2,031 saved versions).

## How the list was made

Every app's HTML was searched: both panes (`apps.html`, `apps.html2`), every saved version (`app_versions`), every extra window (`app_windows`), and the published and sent apps. A library counts when the code loads it from another site in any of these ways:

- a `<script src>` tag;
- an ES-module `import` (static or `import()`), or an import map;
- any CDN `.js` address elsewhere in the code, which catches scripts added at runtime (`script.src = "..."`).

Stylesheets alone (for example the reveal.js themes) are not counted.

The hosts are `cdn.jsdelivr.net`, `cdnjs.cloudflare.com`, `unpkg.com`, `esm.sh` and `copy.sh`.

## The libraries

**Apps** is the number of apps that are not deleted, then the number including deleted apps and old versions, when the two differ. **Local copy** is the version kept in `public/cdn`.

| # | Library | Apps | Versions the apps use | CDN | Local copy |
|---|---|---|---|---|---|
| 1 | Three.js | 58 / 62 | r128, 0.149.0, 0.152.2, 0.158.0, 0.160.0, 0.186.1 (and `examples/jsm` add-ons) | jsDelivr, cdnjs | 0.158.0 and 0.186.1 |
| 2 | Chart.js | 44 | 4.4.1, 4.4.3, 4.4.8 | jsDelivr | 4.4.8 |
| 3 | Marked (Markdown) | 21 | 12.0.0, 12.0.2, unpinned | jsDelivr | 12.0.2 |
| 4 | Webamp | 13 / 14 | 1.4.2, 1.7.1 | jsDelivr, unpkg | 1.5.0 |
| 5 | SheetJS (xlsx) | 13 | 0.18.5 | jsDelivr, cdnjs | 0.20.3 |
| 6 | math.js | 10 | 11.11.0, 12, 12.4.1, 14 | jsDelivr, cdnjs, unpkg | 14.9.1 |
| 7 | reveal.js | 10 | 4.6.1, 5.1.0 | jsDelivr | 5.1.0 |
| 8 | chess.js | 7 / 8 | 1.x (ES module) | jsDelivr, unpkg, esm.sh | 1.4.0 |
| 9 | canvas-confetti | 5 | 1.9.3 | jsDelivr | 1.9.3 |
| 10 | jsPDF | 2 / 4 | 2.5.1 | jsDelivr, cdnjs | 2.5.2 |
| 11 | dragology | 2 / 3 | 0.1.7 | esm.sh | 0.1.7 |
| 12 | html2canvas | 2 | 1.4.1 | jsDelivr, cdnjs | 1.4.1 |
| 13 | jsPDF-AutoTable | 2 | 3.8.2 | jsDelivr | 3.8.2 |
| 14 | JSZip | 2 | 3.10.1 | jsDelivr | 3.10.1 |
| 15 | DOMPurify | 2 | 3.0.11 | cdnjs | 3.4.17 |
| 16 | CodeMirror 5 (css, htmlmixed, javascript and xml modes) | 2 | 5.65.16 | cdnjs | 5.65.16 |
| 17 | js-beautify | 2 | 1.15.1 | cdnjs | 1.15.1 |
| 18 | React and React DOM | 1 / 2 | 19.2.5 | esm.sh | 19.2.5 |
| 19 | htm | 1 / 2 | 3.1.0 | esm.sh | 3.1.0 |
| 20 | SpessaSynth (SoundFont synthesizer) | 1 / 2 | 4.3.14 | jsDelivr | 4.3.14 |
| 21 | v86 (x86 emulator) | 1 | 0.3.2, latest, GitHub master | jsDelivr, unpkg, copy.sh | 0.5.473 |
| 22 | jsmediatags | 1 | 3.9.5 | cdnjs | 3.9.5 |
| 23 | Leaflet (maps) | 1 | 1.9.4 | cdnjs | 1.9.4 |
| 24 | Mammoth (.docx to HTML) | 1 | 1.6.0 | cdnjs | 1.6.0 |
| 25 | CodeMirror 6 (state, view, language, autocomplete, lang-sql, @lezer/highlight) | 1 | 6.x | esm.sh | 6.0.2 (packages at their latest 6.x) |
| 26 | sql-formatter | 1 | 15 | esm.sh | 15.9.0 |
| 27 | Pyodide (Python in the browser) | 0 / 2 | 0.26.4 | jsDelivr | 0.26.4 |
| 28 | TensorFlow.js | 0 / 1 | 3.21.0 | jsDelivr | 3.21.0 |
| 29 | MediaPipe Hands and drawing_utils | 0 / 1 | 0.4 / 0.3 | jsDelivr | 0.4.1675469240 / 0.3.1675466124 |
| 30 | Handtrack.js | 0 / 1 | 0.0.13, unpinned | jsDelivr | 0.1.5 |
| 31 | docx (Word document generator) | 0 / 1 | 8.5.0 | jsDelivr | 8.5.0 |
| 32 | heic2any | 0 / 1 | 0.0.4 | jsDelivr | 0.0.4 |

## Problems found in the apps

- **Three.js is pinned to six versions.** Several apps use the old `three.min.js` global build, which Three.js stopped shipping after 0.158. Those apps cannot move to a newer version without being rewritten as modules.
- **Some apps load unpinned "latest" builds** (Marked, Handtrack.js, `v86@latest`, v86 from GitHub master). They can break when those libraries publish a new version.
- **Three addresses point at versions or files that do not exist**, so the apps using them were already broken:
  - `webamp@1.7.1`: the last 1.x release is 1.5.0.
  - `@mediapipe/drawing_utils@0.3.1675469257`: the nearest real version is 0.3.1675466124.
  - `docx@8.5.0/build/index.js`: the browser file in that package is `build/index.umd.js`.
- **Two versions in use have known security flaws:** SheetJS 0.18.5 and DOMPurify 3.0.11.

## The local copies

`tinker.click.site/public/cdn` holds one copy of each library (two for Three.js), 289 MB in all. It has two parts.

### `cdn/npm/<package>@<version>/`

The full npm package, laid out like jsDelivr's `/npm/` addresses. An app moves to the local copy by replacing `https://cdn.jsdelivr.net/npm/` with `/cdn/npm/`, and the version where it changed. For example:

```
https://cdn.jsdelivr.net/npm/chart.js@4.4.8/dist/chart.umd.min.js
/cdn/npm/chart.js@4.4.8/dist/chart.umd.min.js
```

The cdnjs and unpkg addresses map to the same packages, but their file paths can differ from npm's (cdnjs drops `dist/`, for example).

### `cdn/esm/`

A copy of the esm.sh modules for the ES-module libraries: React, React DOM, CodeMirror 6, htm, sql-formatter, dragology and chess.js. Their internal imports were rewritten to point at `/cdn/esm/...`. Each entry is one file named after the package and version:

```
https://esm.sh/react@19.2.5          /cdn/esm/react@19.2.5.mjs
https://esm.sh/react-dom@19.2.5/client   /cdn/esm/react-dom@19.2.5/client.mjs
https://esm.sh/@codemirror/view@6    /cdn/esm/@codemirror/view@6.43.15.mjs
```

React and the CodeMirror core (`@codemirror/state`) exist once, so every library that uses them shares the same copy. dragology and React DOM were built against React 19.2.5 for that reason.

### How the local version was chosen

Usually the newest version the apps already use. The exceptions:

- **Three.js** has two copies. 0.158.0 is the last version with `build/three.min.js`, for the apps that use the global `THREE`. 0.186.1 is for the module apps and includes `examples/jsm`.
- **Security fixes:** SheetJS 0.20.3 instead of 0.18.5 (newer versions come only from SheetJS's own CDN, `cdn.sheetjs.com`), DOMPurify 3.4.17 instead of 3.0.11, and jsPDF 2.5.2 instead of 2.5.1. Each stays on the same major version.
- **Version ranges:** math.js 14.9.1, chess.js 1.4.0, v86 0.5.473 and Handtrack.js 0.1.5 are the latest releases in the ranges the apps asked for.
- **Versions that do not exist:** Webamp 1.5.0 and MediaPipe drawing_utils 0.3.1675466124, as above.

### Notes on single packages

- **Chart.js and canvas-confetti:** the `.min.js` files the apps load are not in the npm packages; jsDelivr makes them on request. These two files were downloaded from jsDelivr.
- **TensorFlow.js** is cut down to `dist/tf.min.js` and `dist/tf.es2017.min.js`. The full package is 140 MB.
- **Pyodide** holds the core runtime only. Python packages such as numpy still come from the internet unless an app sets `indexURL` and the packages are added.
- **The largest folders** are handtrackjs (65 MB, mostly model files), the two Three.js copies, MediaPipe and v86. Many packages also hold source and type files that the browser never loads; these can be deleted if the size matters for deployment.

No app has been changed to use the local copies yet.

## Plan: apps use the local copies first

This section is a design. None of it is built yet.

### How apps load libraries today

Libraries can come from public CDNs in two places, and both need to change:

1. **The prompt.** [building-the-interface.md](../core/prompts/blocks/building-the-interface.md) tells the model it may load from jsDelivr, cdnjs, unpkg or esm.sh, and [charts-and-dashboards.md](../core/prompts/blocks/charts-and-dashboards.md) says "a pinned version from jsDelivr". The model chooses versions itself, which is why Three.js ended up on six of them.
2. **The renderers.** Each one wraps the app's HTML in its own runtime (an `inject` step) and sends a CSP that allows only those four CDNs:
   - desktop: [src-tauri/src/widgets.rs](../src-tauri/src/widgets.rs) (`CSP`, plus `PRINT_CSP` for printing to PDF)
   - web server: [server/src/web/widgets.rs](../server/src/web/widgets.rs)
   - iOS: [ios/Tinker/WidgetWebView.swift](../ios/Tinker/WidgetWebView.swift)
   - Android: [android/.../WidgetWebView.kt](../android/app/src/main/java/com/gepsoft/tinker/WidgetWebView.kt)

   Published apps on tinker.click are a fifth path, served by `service/pages_service.py` in the site repo.

There's already a precedent: [samples.rs](../src-tauri/src/commands/samples.rs) swaps the tutorial's three.js CDN tag for a copy bundled with the app, so the tutorial works offline. The plan below does the same thing generally, driven by data instead of written by hand for each case.

### 1. A map file is the single source of truth

A generated `cdn-manifest.json` lists exact address pairs: the CDN URL an app uses, and the local file it should load instead.

```json
{
  "base": "https://cdn.tinker.click",
  "files": [
    { "from": "https://cdn.jsdelivr.net/npm/chart.js@4.4.1/dist/chart.umd.min.js",
      "to":   "/npm/chart.js@4.4.8/dist/chart.umd.min.js",
      "global": "Chart", "integrity": "sha384-…" },
    { "from": "https://cdnjs.cloudflare.com/ajax/libs/three.js/0.152.2/three.min.js",
      "to":   "/npm/three@0.152.2/build/three.min.js", "global": "THREE" }
  ],
  "prefixes": [
    { "from": "https://cdn.jsdelivr.net/npm/three@0.186.1/examples/jsm/",
      "to":   "/npm/three@0.186.1/examples/jsm/" }
  ]
}
```

- **Exact strings only.** The map pairs exact URLs and doesn't try to understand versions. Any URL not in the map passes through unchanged, so nothing breaks. Exact matching is also easy to write the same way in Rust, Swift, Kotlin and Python.
- **It's generated, not written by hand.** A tool, say `tools/cdn-mirror.py`, reads the apps database, downloads the packages, removes what browsers never load, and writes the map with integrity hashes. Running it again shows which CDN URLs the apps use that aren't mapped yet.
- **How far to map old versions is a policy in the tool.**
  - Exact versions always map.
  - Remapping within a major version is allowed only for libraries known to be safe, such as Chart.js 4.4.1 → 4.4.8 and Marked 12.0.0 → 12.0.2.
  - Three.js is never remapped to another version, because it changes behaviour between minor versions. Instead, the tool also downloads the exact files the old apps use. That only adds a few MB, since it's single files rather than whole packages.

### 2. Hosting

Serve the copies from **`https://cdn.tinker.click`**, a subdomain, rather than `tinker.click/cdn`:
- No site cookies are sent with library requests.
- The CSP entry names only that host.
- Library traffic can be rate-limited or cached separately from the site.

Keep the 289 MB out of git: the site deploys by `git pull`. Put it in `/srv/tinker/media/cdn` instead, the same way the downloads folder is handled, and copy it there with rsync from the mirror tool.

The nginx config for that host needs:
- `Access-Control-Allow-Origin: *`. This is required because app pages run on origins like `widget://`, `*.widget.<host>` or a sandboxed `null` origin, and module scripts and integrity checks are CORS requests.
- `Cache-Control: public, max-age=31536000, immutable`, which is safe because every path includes a version.
- `nosniff`, and MIME types for `.mjs` (`text/javascript`) and `.wasm` (`application/wasm`).

### 3. Rewrite app pages when they're shown, not when they're saved

Each renderer's `inject` step also rewrites matching URLs in:
- `<script src>` and `<link href>` tags
- import maps
- `import … from "…"` and `import("…")` in inline scripts

The stored HTML stays as the model wrote it. That means:
- old apps get the local copies with no migration;
- a page saved or exported to run standalone still works from the public CDNs;
- turning the feature off is just a flag.

Where it runs:
- **Desktop and server:** one Rust function, `core::cdn::rewrite`, with the map compiled in using `include_str!`, called from both `inject` functions.
- **iOS and Android:** the same JSON bundled as a resource, and a port of about 40 lines next to their `insert` / `Runtime.inject`.
- **Published pages:** the same pass in `pages_service.app_document`, with the map deployed beside the service.

With an integrity hash in the map, the rewriter also adds `integrity="…" crossorigin="anonymous"`, so a tampered copy on the server is refused by the browser.

### 4. CSP

Add `https://cdn.tinker.click` to `script-src`, `style-src` and `font-src` in all four CSPs, and to `PRINT_CSP` for styles and fonts. Keep the public CDNs allowed, for libraries that aren't mirrored.

One separate gap to decide on: `connect-src` blocks the `fetch` calls Pyodide, MediaPipe and TensorFlow.js use for their `.wasm` and model files. So those libraries can't fully work today on any CDN. Allowing `connect-src https://cdn.tinker.click/` would fix it. It's a read-only, static host of ours, and `script-src` already allows requests to CDNs, so it adds little risk.

### 5. The prompt points new apps at the preferred versions

Replace the host list in `building-the-interface.md` with a short catalogue generated from the map: library, version, exact URL and how to load it. For example: "Three.js: the module build `https://cdn.tinker.click/npm/three@0.186.1/build/three.module.js` with an import map; never `three.min.js`." Tell the model to use these, and fall back to the public CDNs only for libraries that aren't listed. Then `charts-and-dashboards.md` can name the Chart.js URL instead of "a pinned version".

Even with no rewrite, this alone stops new apps from spreading across versions.

### 6. If cdn.tinker.click is down

- **Classic scripts:** for libraries whose global the map knows, the rewriter adds the old jQuery-style fallback right after the tag: `<script>window.Chart||document.write('<script src="<original CDN URL>">\x3C/script>')</script>`. This keeps scripts loading in order, because `document.write` runs while the page is still being parsed. Fallbacks added later by script would not keep that order.
- **ES modules:** there is no fallback, because import maps can't fail over to another address. These would depend on the host being up. That's acceptable for something this small, or the folder could be mirrored to a second host.
- **Optional, desktop offline:** bundle a small core set (Three.js, Chart.js and Marked, about 10 MB) and serve it from the `widget://` scheme at `/_cdn/`, the way `_synth.js` is served. The map's `base` would then be chosen per platform.

### Rollout

1. **Host:** create `cdn.tinker.click`, move the files to `/srv`, write the mirror tool and map, and trim the packages.
2. **CSP:** allow the host on all four platforms. Apps don't change yet, so nothing can break.
3. **Rewrite on desktop and server**, behind a server setting, for example `prefer_local_cdn`. Test with one small page per library that checks the library loaded (its global exists, or its module imports).
4. **iOS, Android and published pages.**
5. **Prompt catalogue.**
6. **Optional:** the offline core set on desktop, and the `connect-src` change for the wasm-based libraries.

### Open decisions

- **Host:** `cdn.tinker.click` (recommended) or `tinker.click/cdn` (where the copies were downloaded).
- **Old versions:** map within a major version for safe libraries (recommended), or exact versions only.
- **Public CDNs:** keep them allowed as a fallback, or later allow only cdn.tinker.click. Removing them would block libraries that aren't mirrored.
