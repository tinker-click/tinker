# MIDI bridge protocol

Apps use the standard Web MIDI API (`navigator.requestMIDIAccess`). `widget_runtime.js`
replaces it with a polyfill that talks to the host over the usual widget bridge, because
WKWebView (macOS, iOS), WebKitGTK (Linux) and Android WebView have no usable Web MIDI.
Each platform implements the native side below. The polyfill is shared and lives in
`src-tauri/src/widget_runtime.js` (copied to iOS and Android by the existing build scripts).

## Widget → host calls (`call(method, args)`, answered by id)

| method | args | result |
|---|---|---|
| `midi_access` | `{sysex: bool}` | `{inputs: [Port], outputs: [Port]}`. Asks the user (title "Use MIDI devices", or "Use MIDI devices, including system exclusive" when `sysex`; the "allow this session" option as for `media_access`, key `midi:<sysex>`). Rejects with "The user denied access." Once granted for the app, later calls are not asked again that session. Starts watching for device changes. |
| `midi_open` | `{id}` | `null`. Opens the port (input or output, by its id) so messages flow. |
| `midi_close` | `{id}` | `null` |
| `midi_send` | `{id, data: [int], delay?: number}` | `null`. Sends one message (0–255 each) to an output. `delay` is milliseconds from now (default 0); the host schedules it as exactly as the platform allows (CoreMIDI timestamp, Android `send(…, timestamp)`, midir: a timer on a dedicated thread). |

`Port` = `{id: string, name: string, manufacturer: string, state: "connected"|"disconnected", connection: "open"|"closed"|"pending", type: "input"|"output"}`. Ids are stable for a device while it stays attached (and ideally across sessions), unique across inputs and outputs (prefix `in:`/`out:` if the platform reuses numbers).

### Sysex rules (enforced in the host, not only the polyfill)

- `midi_access` without `sysex` ⇒ any message starting `0xF0` is rejected by `midi_send` (error "System exclusive was not allowed.") and incoming sysex is dropped before it reaches the page.
- With `sysex` the user has approved the stronger prompt; both directions flow.
- A later `midi_access` with `sysex: true` after a plain grant asks again (different key).
- Validate `data`: non-empty, every byte 0–255, a message at most 64 KiB, status byte first (running status is not accepted: the polyfill already rejects it, as the Web MIDI spec does).

## Host → widget events

Posted to the widget frame like the existing `peer` and `theme` messages:

```
{__tenkts: "midi", ev: "message", id, data: [int], t}   // t = host receive time in ms on the same clock as performance.now() as best the platform can; the polyfill uses its own performance.now() if t is absent
{__tenkts: "midi", ev: "ports", inputs: [Port], outputs: [Port]}   // whenever a device is added or removed (full lists)
```

Messages are only sent for ports the page opened. A hot-unplugged device appears in `ports` with `state: "disconnected"` until it is gone from the list, then is dropped. Several messages that arrive together may be batched by the host into one `ev: "message"` per message; do not coalesce bytes of different messages.

Each widget frame only gets events for the ports it opened; closing the app (or its frame) closes its ports.

## Limits

- Never block the UI thread on MIDI. Incoming messages go through a channel / queue to the page.
- At most 64 open ports per app; reject more.
- `midi_send` data arrays are plain JSON ints.

## Per-platform notes

- Desktop (Tauri, `src-tauri/src/midi.rs`): `midir` (CoreMIDI, WinMM, ALSA). Approval through `SysOp` like `Media`. Sysex: each input calls `ignore(Ignore::Sysex)`, or `ignore(Ignore::None)` when granted.
- iOS (`ios/Tinker/Midi.swift`): CoreMIDI (`MIDIClientCreateWithBlock`, `MIDIInputPortCreateWithProtocol` or the legacy bytes API, `MIDIOutputPortCreate`, `MIDISend`). Bluetooth LE MIDI pairing UI is out of scope for v1 (CoreMIDI shows paired devices; see `ios/README.md`).
- Android (`android/.../Midi.kt`): `android.media.midi.MidiManager` (devices, `openDevice`, `MidiOutputPort.connect`, `MidiInputPort.send(data, off, count, timestamp)`), `DeviceCallback` for hot-plug.

## tk.synth glue (shared JS, `widget_kit.js`)

`tk.synth.connectMidi(input?)` routes a MIDI input (default: all) into the SoundFont synth
(note on/off, cc, program change, pitch bend); `tk.synth.midiOut()` is not part of v1.
