# Movo

**English** | [Українська](README.uk.md)

Push-to-talk dictation for Windows. Hold a mouse button or a key, speak, release: the text is pasted at the cursor, in any program. Recognition runs on your PC (CPU only, no cloud, no account) with [tinyasr](https://github.com/dkaraush/tinyasr), the speech model Telegram ships in its Android app.

[![Download the installer](https://img.shields.io/badge/Download-Setup.exe-bd0078?style=for-the-badge&logo=windows&logoColor=white)](../../releases/latest/download/movo-win-Setup.exe)
[![Download the portable zip](https://img.shields.io/badge/Download-Portable%20zip-6e6e78?style=for-the-badge&logo=windows&logoColor=white)](../../releases/latest/download/movo-win-Portable.zip)

Windows 10 or 11, 64-bit. [All releases](../../releases)

![The recording pill](docs/screenshots/pill/recording.png)

## Contents

- [Features](#features)
- [Install](#install)
- [Usage](#usage)
- [Settings](#settings)
- [Build from source](#build-from-source)
- [Notes](#notes)
- [Credits and license](#credits-and-license)

## Features

- Works in every window: hold the button, speak, release. A short click starts a recording and the next click stops it. Esc cancels.
- Live recognition while you speak, so the text is ready right after you release (about 0.25 s after 20 s of speech).
- English, Ukrainian and Russian (one model; several languages at once, e.g. English and Ukrainian). With several, the program's own language is the main one: a sentence comes out in another language only when it is clearly spoken in it.
- A small always-on-top pill shows the recording: level wave, timer, the last lines of text, the result. It never takes the focus and is left out of screenshots and screen sharing.
- Any mouse button or key as the trigger, with or without Ctrl / Alt / Shift / Win. The program learns it from two presses.
- Optional paragraphs for long texts, automatic gain for quiet microphones.
- Interface in Ukrainian or English (as Windows, or your choice).
- Small: about 75 MB of memory while idle, one program.

## Install

Releases (Setup.exe and a portable zip) will be published on the Releases page of this repository. Until then, build it yourself: see [Build from source](#build-from-source).

- **Setup.exe** installs for the current user (no administrator rights). A new version is downloaded in the background; the tray menu then offers **Update to …**.
- **Portable zip**: unpack anywhere and run `movo.exe`; settings are kept in that folder, and it updates the same way.
- The program is not code-signed, so Windows SmartScreen may warn on the first start of a downloaded file.

## Usage

1. Start `movo.exe`. On the first start the settings window opens and waits for your button: press the mouse button or key you want to dictate with, then press it once more to confirm.
2. Put the cursor where the text should go. Hold the button, speak, release.
3. The tray icon is pale pink while waiting and magenta while recording. Right click it for Settings, Change button, Quit.

![Settings: the button](docs/screenshots/en/button.png)

## Settings

Open the tray menu, **Settings**.

| Section | What you set |
|---|---|
| Button | the dictation button; whether Esc cancels a recording |
| Text | dictation language(s), space after the text, paragraphs for long texts, quiet voice |
| Microphone | the device; open only while recording |
| Pill | show or hide it, where it sits (six places, distances from the edges), size, transparency, theme |
| System | the program's language, start with Windows |

![Settings: text](docs/screenshots/en/text.png)

![Settings: pill](docs/screenshots/en/pill.png)

The pill in each state: recording, recognizing, pasted, nothing heard.

![Recording](docs/screenshots/pill/recording.png)
![Recognizing](docs/screenshots/pill/processing.png)
![Pasted](docs/screenshots/pill/success.png)
![Nothing heard](docs/screenshots/pill/failure.png)

Settings live in `movo.json` next to the program (installed copy: one folder above `current`). The window writes it; you may edit it by hand too.

Windows running as administrator ignore a normal program's input: to dictate into them, start Movo as administrator as well.

## Build from source

You need Rust (MSVC toolchain, via rustup), Git and Windows 10 or 11.

1. `git clone https://github.com/dkaraush/tinyasr vendor/tinyasr`
2. `git -C vendor/tinyasr checkout 70dc778`, then `git -C vendor/tinyasr apply ../tinyasr-external-vad.patch`
3. Unpack (gunzip) the model `vendor\tinyasr\models\en-ru-uk.tzf.gz` to `models\en-ru-uk.tzf` (and `tinypar.tpar.gz` to `models\tinypar.tpar` for paragraphs).
4. `cargo build --release -p movo`, then run `target\release\movo.exe`.

Tests: `cargo test --release`. Helper scripts are in `tools\` (icons, screenshots, packaging); they are Python 3.12 scripts, some need `pip install -r requirements.txt`.

## Speed and memory

Measured on 2026-12-06 with the portable build on an AMD Ryzen 5 5600 (6 cores), 32 GB RAM, Windows 11; recognition on 4 threads (the default), a 46 s voice message in Ukrainian.

| | one language | two languages (uk, en) |
|---|---|---|
| text ready after you release | 0.27 s | 0.46 s |
| the whole recording recognized at once | 15 s (3× faster than speech) | 21 s (2.2×) |
| memory while recognizing | 96 MB | 102 MB |

| | |
|---|---|
| memory while idle | 76 MB (55 MB private) |
| movo.exe | 19 MB |
| installed (program and model) | 59 MB |
| Setup.exe download | 52 MB |

## Notes

- No GPU: tinyasr has CPU code only, and the wait after release is already a fraction of a second.
- The first words of a recording are the least sure; the pill greys the words that may still change.

## Credits and license

Movo is free software under the GNU GPL v3 or later (see [LICENSE](LICENSE)), the same as the engine it builds on.

- [tinyasr](https://github.com/dkaraush/tinyasr) by dkaraush (GPL-3.0): the recognizer and its models, trained on YODAS v3 (CC BY 3.0).
- [earshot](https://github.com/pykeio/earshot) (MIT / Apache-2.0): voice activity detection ([licence text](licenses/earshot-MIT.txt)).
- [Slint](https://slint.dev) for the windows, [Velopack](https://velopack.io) for the installer and updates, and the Rust crates listed in `Cargo.lock`.
