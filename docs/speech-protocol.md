# Speech bridge protocol

Apps can speak (text to speech) and listen (speech to text) with standard web APIs,
and **no model is shipped in the app**: speech models are downloaded on demand from a catalog and
managed in their own card, `/speech` (like `/soundfonts` for fonts, but separate).

## Text to speech: the system's voices, and Kokoro's and Piper's on the desktop

`speechSynthesis` / `SpeechSynthesisUtterance` already work in WKWebView and WebView2, so apps use
them directly. The kit adds `tk.speech.say` / `voices` sugar and the prompt documents it.

On the desktop a person can also download a Kokoro or Piper model in the speaking column of `/speech`
(`core/speech/voices.toml`, run by sherpa-onnx, `tinker_core::voices`, feature `voices`). While one
is in use, the runtime adds its voices to `speechSynthesis.getVoices()`, and an utterance with no
voice uses the model's default for its language. Choosing a system voice, or "System voices" in the
card, goes to the system as before. iOS and Android do not have the methods, reject them, and keep
the system's voices.

| method | args | result |
|---|---|---|
| `voices_status` | `{}` | `{ready: bool, voices: [{id, name, lang, engine, default}]}`: those of the model in use |
| `voices_say` | `{voice: id, text, speed?: 0.5-2}` | `{pcm: base64, rate}`: little-endian signed 16-bit mono. At most 2000 characters; the page sends one sentence at a time. |

sherpa-onnx 2 has no phonemizer (no espeak-ng, so no GPL code of its own): Kokoro says what is in the
model's dictionaries, which means English and Chinese, and skips other words. Kokoro's other voices
are left out for that reason, and those languages stay with the system's voices. English digits are
spelled out first (`spell_numbers`); Chinese uses the rule files in the archive.

A Piper model is one voice in one language (`PIPER` in `voices.rs`, under the model's id). Piper has
no dictionary, so espeak-ng gives it phonemes, through `piper-phonemize-sys` (GPL-3.0-or-later, which
goes with this app's AGPL-3.0): they reach sherpa-onnx as `phoneme_codepoints`, and espeak-ng reads
digits itself in the voice's language. The crate above it, `piper-phonemize`, is not used, as it embeds
the data and always unpacks it to a fixed folder in the system's temp directory. Each archive holds that
data: the first Piper voice leaves it in the voices folder (`espeak-ng-data`), since espeak-ng starts
once per process, on one folder, which has to outlive any voice; it goes with the last voice deleted.
Only voices whose model card allows any use are offered, so several popular ones (`ryan`, `hfc_*`:
non-commercial; `amy`, `alan`: no clear licence) are left out on purpose.

On Windows sherpa-onnx and the phonemizer are linked as DLLs (`tauri.dlls.conf.json`, passed to `tauri build` on Windows, puts them beside the app) because
sherpa-onnx's static libraries use a different C runtime from whisper.cpp. Elsewhere they are linked statically. The native libraries
open paths in the system's narrow encoding, so on Windows they get the short (8.3) form of a path that is not ASCII (`native`).

Android's WebView has no `speechSynthesis`, so the runtime installs the standard API there (only
where the page has `tenktsHost`) and `android.speech.tts.TextToSpeech` serves it (`Speaker.kt`, one
per window). The queue, pausing and the events on utterances are the page's. The engine cannot
pause: `pause()` stops it, and `resume()` says the rest from the last word boundary, or from the
start of the utterance with a voice that reports none.

| method | args | result |
|---|---|---|
| `tts_voices` | `{}` | `[{name, voiceURI, lang, local, default}]`. `name` is for people, `voiceURI` is the engine's id. Voices that would need a download first are left out. Starts the engine. |
| `tts_speak` | `{id, text, lang?, voice? (a voiceURI), rate?, pitch?, volume?}` | Answers at once and replaces what was being said. A long text is cut to the engine's limit here. |
| `tts_stop` | `{}` | Stops speaking. Never starts the engine. |

The host sends `{__tenkts: "tts", ev, id}`, with `ev` one of `start`, `boundary` (and `charIndex`,
`charLength`, counted in the `text` of that `tts_speak`), `end` and `error` (and `error`, a name
from the Web Speech API). No approval prompt: nothing is recorded, and a network voice is one the
person set up in the system.

Since Android 11 the app must declare the `TTS_SERVICE` intent under `<queries>` in its manifest, or
`TextToSpeech` finds no engine.

## Speech to text: Whisper (whisper.cpp via the `whisper-rs` crate), models downloaded

The page captures the microphone itself (`getUserMedia`, which already asks the user through
`media_access`) and sends utterances to the host for transcription. Native code needs no audio
capture. The same Rust engine (`core`, feature `speech`) serves desktop, iOS (`ffi`) and Android (`ffi`).

### Widget → host calls

| method | args | result |
|---|---|---|
| `speech_status` | `{}` | `{ready: bool, model: string\|null, models: [{id, name, size, languages: "multilingual"\|"en", installed: bool}]}`. `ready` is true when the chosen model is installed. |
| `speech_offer` | `{}` | The answer of `speech_status`, after asking whether to download Whisper Tiny when `ready` is false, and downloading it on a yes. The recognizer calls it before failing with `service-not-allowed`; it waits for a download already under way. Desktop, iOS and Android; on a cellular or metered connection the question says so first. Only a role that has the Speech card is asked. A host without the method rejects, and the recognizer fails as before. |
| `speech_transcribe` | `{pcm: base64, lang?: string, prompt?: string}` | `{text: string, lang: string}`. `pcm` is little-endian signed 16-bit mono at 16 kHz, at most 30 s (960000 bytes). `lang` is a two-letter code ("en", "pt") or absent/"auto" to detect. Rejects with `No speech model is installed. Download one in /speech.` when `ready` is false. |

Rules: one transcription runs at a time (others queue, at most 4 waiting, then reject "Busy"); the
model loads on first use and is dropped after 5 idle minutes; never block the UI thread; no extra
approval prompt (the microphone prompt is the permission, and nothing leaves the device).

### The `/speech` card (host UI, not the widget bridge)

A card like the Soundfonts one (`ui/js/commands/speech.js`, iOS `Speech.swift`, Android `Speech.kt` and
`SpeechDownload.kt`): lists the catalog (name, size, "multilingual" or "English only", licence),
download with progress / cancel / retry / **resume**, delete, choose which installed model is used, disk used.
On the desktop it has two columns, listening and speaking, the second for the Kokoro and Piper models; on iOS and Android
a note says that spoken voices come from the system. Mobile: warn before a download on a cellular connection;
the files are kept out of backups (iOS Application Support, Android `no_backup`) in the app's `speech` folder,
never in the bundle.

### Catalog

`core/speech/catalog.toml`: `id, name, about, size, url, sha256, license, languages`. URLs pinned to a
Hugging Face commit of `ggerganov/whisper.cpp` (never `main`), sizes and sha256 taken from the repo's LFS
pointers (`https://huggingface.co/ggerganov/whisper.cpp/raw/<commit>/<file>` shows `oid sha256:` and `size`).
It lists `ggml-tiny-q5_1`, `ggml-base-q5_1`, `ggml-small-q5_1` and the English-only `tiny.en`/`base.en` q5_1
variants. A test checks that every entry has a 64-hex sha256, a size, and an https URL with a commit hash
and that **no model file exists in the repository or is `include_bytes!`'d**.
`core/speech/voices.toml` does the same for the Kokoro and Piper models, except that its archives come from
a sherpa-onnx release whose tag moves, so the sha256 is what pins each file (its test checks the size, the
sha256 and the `https://github.com/k2-fsa/` address).

A person can also add a model of their own, from a link or a file (`speech_add_link`, `speech_add_file`
on the desktop; "Add from a link…" and "Add from a file…" on iOS and Android). Listening takes a
whisper.cpp `.bin`, checked by its header, which also says whether it is English-only. Speaking (desktop
only) takes a Piper voice: sherpa-onnx's `vits-piper-….tar.bz2`, or a plain `.onnx` with its `.onnx.json`
(as on Hugging Face), which is converted on the computer, with espeak-ng's data fetched once (pinned) when
no voice brought it. Added models have no pinned checksum: they are kept in `added.json` beside each
folder, learn their size as they download, and deleting one takes it off the list with its files.

### Chosen model

Stored like the SoundFont: `speech_model` in the desktop `config.toml`; the same key in iOS/Android settings.
No default: nothing is chosen until the user installs one (installing the first model selects it).

### Build

`whisper-rs` builds whisper.cpp with cmake. It is behind the `speech` cargo feature of `tinker-core`
so `server`/`tui` builds do not need cmake; desktop, `ffi` (iOS, Android) enable it. Metal on Apple targets.
Building for Android from Windows uses the patched `whisper-rs-sys` in `vendor/` (`vendor/README.md`).

## Page side (`widget_runtime.js`, `widget_kit.js`)

- `window.SpeechRecognition` / `webkitSpeechRecognition` polyfill (installed only when a host exists, like
  MIDI): getUserMedia → AudioContext at 16 kHz → energy VAD → utterances → `speech_transcribe`; interim
  results about every second, final on silence; `lang`, `continuous`, `interimResults`, events
  `start audiostart speechstart result speechend audioend end error` (`not-allowed`, `service-not-allowed`
  when no model, `no-speech`, `audio-capture`, `network` when a transcription fails).
- `tk.speech.say(text, {lang, voice, rate, pitch})`, `tk.speech.voices()`, `tk.speech.listen({lang, continuous, onText})`.
