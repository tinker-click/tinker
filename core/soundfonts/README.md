# SoundFonts

`super-small-font.sf2` is NitroShoe's [Super Small 'Font](https://github.com/nitro-shoe/super-small-font)
v1.1 (15 KB, all 128 General MIDI presets and the standard drum kit), unmodified, under the
[Creative Commons Attribution 4.0 International](https://creativecommons.org/licenses/by/4.0/) license.
It is the font every app plays until the person picks another one in `/soundfonts`, and it is built into
the app (`core/src/soundfonts.rs`), so music works offline and on first run.

`catalog.toml` lists the larger fonts the Soundfonts card offers. They are not shipped: the card downloads
each one from its author's address and checks it against the size and SHA-256 written there.
