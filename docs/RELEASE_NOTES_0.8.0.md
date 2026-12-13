# Tinker.click 0.8.0

Version 0.8.0 gives apps a voice, ears and MIDI. Apps can take dictation with a speech model that runs on your own device, speak, and play or listen to MIDI instruments, on the desktop, iOS and Android. The desktop app can now update itself, and iOS gains much of what the desktop already had.

## Speech

- **Apps can listen.** An app can take dictation with the standard web speech recognition, on the desktop, iOS and Android. It runs Whisper on your own device, and nothing you say leaves it.
- **`/speech`** (Tools > Speech, or Settings on iOS and Android) lists the models, from Tiny to Small, some for English only. No model ships with Tinker: each is downloaded when you ask, can be paused and resumed, and is checked before use.
- **The first time an app listens** with no model, Tinker offers to download Whisper Tiny and then goes on to the microphone, instead of the app saying the microphone is blocked. On a cellular or metered connection it says so first.
- **Apps can speak.** They use your system's voices. Android's web view has none of its own, so Tinker now connects apps to Android's text to speech.
- **Kokoro and Piper voices on the desktop.** The speaking column of `/speech` downloads a Kokoro or Piper model. While one is in use, its voices join the system's. Kokoro speaks English and Chinese, and each Piper model is one voice in one language; other languages stay with the system's voices.

## MIDI

- **Apps can use MIDI devices,** with the standard Web MIDI API: input and output, on the desktop, iOS and Android, with devices noticed as they are plugged in.
- **Tinker asks first,** and asks again, more firmly, before an app may use system exclusive messages.
- **Play a device through an app's instruments.** A music app can connect a MIDI input to its SoundFont synthesizer.
- Bluetooth MIDI devices have to be paired outside Tinker.

## Updating the desktop app

- **Update now.** When a newer version is announced, the card can download it, check its signature, install it and restart. Nothing is installed until you press the button.
- The Arch package, the Flatpak, the Microsoft Store build and copies you built yourself keep **Download**.

## Models

- **OpenRouter** is a new provider, in `/model-login` and for a server's model logins.
- **Your server.** `/model-login` calls the model login your own server gives you **Your server**, and says what it takes when the server sends none. This is for people running their own server node.
- **Classification Login.** An administrator on the desktop can set up the prompt clarifier on their own computer, with Model > Classification Login…, for Jev or another provider that answers the same way. It works without a server too. Classification Logout goes back to the server's.

## Design systems and menus

- **Built-in design systems have neutral names,** without other companies' names, slogans or fonts. If you had picked one, or built apps with one, they follow it to its new name.
- The Design systems card's filter is now **Default, My own and Public**, and the theme card gives a public theme's author a line of their own.
- **View** has a section for Themes and Background art, above Layouts, and **Allowed domains**, moved from Settings. **File** has **Current theme**. **Close window** moved to the App menu, under Close.
- **Hide ratings** is gone from Settings: the server decides whether ratings show.
- Category lists are sorted by name, with Other last, and None comes last in the Gallery's design system menu.
- **Windows.** The set-aside arrow is on each window's bar. Dragging a window onto the edge of another moves it there, and onto its middle swaps the two. When there is only one window, a ✕ on its bar closes the app.
- **An app's prompts.** The document button beside the message box opens them in a window that slides out over the right side of the app, instead of a card.
- **Ask a question.** A cross deletes a question and its answer, after asking. The Ask button sits inside the question box.

## iOS and Android

- **iOS catches up again.** It now has `/like-app`, `/app-undo`, `/app-redo`, `/rename` and `/app-duplicate`, formal and informal address (Sie/du, usted/tú, u/je, tu/você), default shared folders, saving a web page as an app, CSV and Excel files attached to a request, a notification when an app arrives in the inbox, the offer to see the app during a long turn, the welcome tour's animated tutorial, the panel beside the commands on a wide stage, and the tinker.click look.
- **On iPad, parked apps stay alive.** Their timers, audio and state keep going, and nothing reloads when one comes back.
- **On Android,** full screen now works on phones too, with a button, `/present` and F11, and pages can go full screen themselves.

## For people who build Tinker

- **The desktop app and the mobile engine now need CMake,** and LLVM on Windows, to build whisper.cpp. The server and the terminal tools do not.
- **Windows builds** pass `--config src-tauri/tauri.dlls.conf.json`, which puts the voice engine's DLLs beside the app. `build-installer.bat` and the release workflow do.
- **The Android engine builds from Windows,** with a patched `whisper-rs-sys` in `vendor/`.
- **The Tinker Book** (`docs/book/`) explains how the app is put together, with diagrams of every subsystem and process.
- The README, the crates and the Linux packaging now say **AGPL-3.0-only**, as `LICENSE` already did.

## For server administrators

- **Publishing an update for the app:** `scripts/sign-update.py` signs each build and collects them in `latest.json`, which goes to the downloads folder after the installers. Keep the private key safe: without it, everyone installed has to reinstall by hand. See "Installing an update from the app" in `docs/SERVER.md`.
- The first start upgrades the database to give built-in design systems their new names.
- `tinker-cli model-logins` takes `--provider openrouter`.
