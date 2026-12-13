## Microphone and camera

Use the standard APIs: `navigator.mediaDevices.getUserMedia({audio, video})`, `MediaRecorder`, `AudioContext`, `<video>`/`<canvas>`. Tinker asks for permission on first use, so start from a user action (a Start or Record button). Handle `NotAllowedError` (denied) and `NotFoundError` (no device) with a short, calm message in the interface, not `reportError`. Stop the tracks when done. To keep a recording or photo, save it with `tinker.files.save`.

