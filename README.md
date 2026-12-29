<div align="center">

<img src="docs/logo.png" alt="Movo" width="128">

# Movo

**Push-to-talk dictation for Windows that runs on your PC**

**English** | [Українська](README.uk.md)

[![release](https://img.shields.io/github/v/release/web-revizor/movo?label=release)](../../releases/latest)
[![installer downloads](https://img.shields.io/github/downloads/web-revizor/movo/movo-win-Setup.exe?label=installer)](../../releases)
[![license](https://img.shields.io/github/license/web-revizor/movo)](LICENSE)
[![Listed on Rustyard](https://rustyard.store/badge.svg)](https://rustyard.store/apps/movo/)
[![Made in Ukraine](https://img.shields.io/badge/made_in-Ukraine-ffd700.svg?labelColor=0057b7)](https://github.com/web-revizor)
[![Windows 10 | 11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?logo=windows&logoColor=white)](#install)

[![Download the installer](https://img.shields.io/badge/Download-Setup.exe-bd0078?style=for-the-badge&logo=windows&logoColor=white)](../../releases/latest/download/movo-win-Setup.exe)
[![Download the portable zip](https://img.shields.io/badge/Download-Portable%20zip-6e6e78?style=for-the-badge&logo=windows&logoColor=white)](../../releases/latest/download/movo-win-Portable.zip)

Windows 10 or 11, 64-bit. [All releases](../../releases)

</div>

Hold a mouse button or a key, speak, release: the text is pasted at the cursor, in any program. Recognition runs on your PC (CPU only, no cloud, no account) with the [tinyasr](https://github.com/dkaraush/tinyasr) speech model.

<div align="center">

https://github.com/user-attachments/assets/cf2105c9-ce16-48da-a3b8-91fabe52dd84



</div>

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
- English, Ukrainian and Russian (one model; several languages at once, e.g. English and Ukrainian). With several, each sentence is recognized in the one the model is surest of.
- A small always-on-top recording indicator shows: level wave, timer, the last lines of text, the result. It never takes the focus and is left out of screenshots and screen sharing.
- Any mouse button or key as the trigger, with or without Ctrl / Alt / Shift / Win. The program learns it from two presses.
- Optional paragraphs for long texts, automatic gain for quiet microphones.
- The first letter and the end of the text as you choose, or automatic: a capital letter at the start of a sentence, no period when you dictate into the middle of one.
- Conversation records: your microphone and the other side's sound apart, the text with times and who said what, copy or save as .md / .txt. Say who each speaker is once and choose them again in other conversations; sort people into categories such as work and home, and show only the recordings of the people and categories you choose. Audio and video files (MP3, M4A, WAV, FLAC, WMA, MP4…) can be imported the same way. A record can be processed again with the number of people in it, which splits the voices more accurately; the new text is shown beside the old one with the changes marked, and you keep either one or only the changes you want. With the audio kept, you can listen to a recording and follow its text. When a program (Telegram, Zoom, Teams, a browser…) starts a call, Movo offers to record it; the recording ends by itself when the call is over. Nothing is recorded without your click, and the recordings stay on your PC.
- Replacements for words that keep coming out wrong, such as names and terms: in dictation and in recordings.
- AI agents on your PC can find and read the recordings you open to them. Off until you turn it on; what an agent in the cloud reads goes to its server.
- Summaries of recorded conversations: the main points, decisions, tasks and open questions, when you ask. Correct a summary, copy it or save it as .md / .txt. They are made by a service you connect with your own key (OpenAI, Google, OpenRouter, Claude) or by your own server, such as LM Studio or Ollama. The text of the conversation is sent there, the audio stays on your PC.
- Emoji by mood in dictation, after sentences or at the end of the text. Off until you download the model (289 MB) and turn them on.
- The last dictation can stay on the clipboard for Ctrl+V, in place of what you copied before, and the last five can be copied again in the **Dictations** section. They are never written to disk and are gone when Movo closes. Off until you turn it on.
- Music and videos can get quieter or pause while you dictate, and come back afterwards. Off until you turn it on; calls are left alone.
- A more accurate model for Ukrainian conversations, Parakeet UK, can be downloaded in the settings (640 MB). It runs on your PC too.
- Interface in Ukrainian or English (as Windows, or your choice).
- Small: about 85 MB of memory while idle, one program.

## Install

Download Setup.exe or the portable zip with the buttons above or from the [Releases](../../releases) page, or [build it yourself](#build-from-source).

- **Setup.exe** installs for the current user (no administrator rights). A new version installs itself while you are not using Movo. With **Install updates automatically** off in the **System** section, Movo only tells you about a new version, shows what it changes and offers to update (also from the tray menu, **Update to …**; to look at once: **Check for updates** there). All changes: [CHANGELOG.md](CHANGELOG.md).
- **Portable zip**: unpack anywhere and run `movo.exe`; settings are kept in that folder, and it updates the same way.
- The program is not code-signed, so Windows SmartScreen may warn on the first start of a downloaded file.

## Usage

1. Start `movo.exe`. On the first start the settings window opens and waits for your button: press the mouse button or key you want to dictate with, then press it once more to confirm.
2. Put the cursor where the text should go. Hold the button, speak, release.
3. The tray icon is pale pink while waiting and magenta while recording. Left click it to open Movo, right click it for the menu: Open Movo, Record a conversation, Settings, Change button, Quit.
4. Record a conversation with **Record a conversation** in the tray menu, or with **Record** in the Recordings section or in the prompt that shows when a call starts. Dictation pauses while it records. The finished text opens in the Recordings section: click a speaker's name to choose who it is or to type a new name.

   Some countries require everyone in a conversation to agree to being recorded. Checking this and asking for consent is up to you.

![A call starts: record it?](docs/screenshots/pill/en/offer.png)
![Recording a conversation: your side and theirs](docs/screenshots/pill/en/conversation.png)

<img src="docs/screenshots/en/records.png" alt="Recordings: an open conversation with its speakers and the player" width="100%">

<img src="docs/screenshots/en/summary.png" alt="The summary of a conversation: main points, decisions and tasks" width="100%">

<img src="docs/screenshots/en/button.png" alt="Settings: the button" width="68%">

## Settings

Open the tray menu, **Settings**.

| Section | What you set |
|---|---|
| Recordings | recorded conversations, their summaries and a search in them; offer to record when a program starts a call; tell the speakers apart; keep the audio; file format |
| People | the people from your recordings, their categories and the conversations with them |
| Agents | which recordings AI agents may read or name: by category, or your conversations with one person; off until you turn it on. An agent is connected with a text pasted into its chat or through MCP |
| Button | the dictation button; whether Esc cancels a recording |
| Text | dictation language(s), emoji, fitting to the field, first letter, end of the text, space after it, paragraphs for long texts, quiet voice |
| Dictations | keep the last dictations: the latest one on the clipboard, the last five to copy again |
| Replacements | words Movo keeps getting wrong and how to write them; in dictation, in recordings or both |
| Microphone | the device; open only while recording; music while dictating: leave it, make it quieter or pause it |
| Indicator | show or hide it, where it sits (six places, distances from the edges), size, transparency, theme |
| Models | download or delete Parakeet UK and the model for emoji, choose the model that writes the text of recordings, connect a server for summaries |
| System | the look of the window (Movo's own or as in Windows), the program's language, start with Windows, checking for updates and installing them, the folder for the data |

<img src="docs/screenshots/en/text.png" alt="Settings: text" width="68%">

<img src="docs/screenshots/en/pill.png" alt="Settings: indicator" width="100%">

The indicator in each state: recording, recognizing, pasted, nothing heard.

![Recording](docs/screenshots/pill/en/recording.png)
![Recognizing](docs/screenshots/pill/en/processing.png)
![Pasted](docs/screenshots/pill/en/success.png)
![Nothing heard](docs/screenshots/pill/en/failure.png)

Settings live in `movo.json`: for the installed copy in `%AppData%\Movo` (kept through updates, a reinstall and uninstalling), for the portable zip next to the program. The window writes it; you may edit it by hand too. `window.txt` beside it keeps the place and size of that window. Conversation recordings, models and saved dictations can be kept in another folder, for example on another disk: **System** → **Where the data is kept** → **Change…**. Movo moves them there itself.

Windows running as administrator ignore a normal program's input: to dictate into them, start Movo as administrator as well.

## Build from source

You need Rust (MSVC toolchain, via rustup), Git and Windows 10 or 11.

1. Clone this repository.
2. `python tools/fetch_tinyasr_models.py` downloads the speech and paragraph models (34 MB) to `models\`. It needs Python 3.12 or newer.
3. `cargo build --release -p movo`, then run `target\release\movo.exe`.

Tests: `cargo test --release`. Helper scripts are in `tools\` (icons, screenshots, packaging); they are Python 3.12 scripts, some need `pip install -r requirements.txt`.

## Speed and memory

Measured on 2026-12-06 with the portable build on an AMD Ryzen 5 5600 (6 cores), 32 GB RAM, Windows 11; recognition on 4 threads (the default), a 46 s voice message in Ukrainian. Idle memory and sizes: version 1.6.1, 2026-12-29.

| | one language | two languages (uk, en) |
|---|---|---|
| text ready after you release | 0.27 s | 0.46 s |
| the whole recording recognized at once | 15 s (3× faster than speech) | 21 s (2.2×) |
| memory while recognizing | 96 MB | 102 MB |

| | |
|---|---|
| memory while idle | 87 MB (61 MB private) |
| movo.exe | 33 MB |
| installed (program and models) | 130 MB |
| Setup.exe download | 97 MB |

## Notes

- Recognition needs no graphics card: tinyasr has CPU code only, and the wait after release is already a fraction of a second.
- The first words of a recording are the least sure; the indicator greys the words that may still change.

## Credits and license

Copyright © 2026 Vitalii Nykyforenko, [Web Revizor](https://github.com/web-revizor).

Movo is free software under the GNU GPL v3 or later (see [LICENSE](LICENSE)), the same as the engine it builds on.

Movo is an independent project, not affiliated with Telegram or the authors of tinyasr. It comes without any warranty, as the license says.

- [tinyasr](https://github.com/dkaraush/tinyasr) by dkaraush (GPL-3.0): the recognizer and its models, trained on YODAS v3 (CC BY 3.0).
- [earshot](https://github.com/pykeio/earshot) (MIT / Apache-2.0): voice activity detection ([licence text](licenses/earshot-MIT.txt)).
- [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) (Apache-2.0) with [ONNX Runtime](https://github.com/microsoft/onnxruntime) (MIT, [licence text](licenses/onnxruntime-MIT.txt)): telling the speakers of a recorded conversation apart.
- [pyannote segmentation-3.0](https://huggingface.co/pyannote/segmentation-3.0) (MIT, [licence text](licenses/pyannote-segmentation-3.0-MIT.txt)) and [3D-Speaker](https://github.com/modelscope/3D-Speaker) CAM++ VoxCeleb (Apache-2.0, [model card](licenses/3D-Speaker-CAMPP-VoxCeleb-model-card.md)): the speaker models.
- Parakeet UK (CC BY 4.0), downloaded only when you ask: [NVIDIA](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3) (base model), [ihnatov-yuri](https://huggingface.co/ihnatov-yuri/parakeet-tdt-0.6b-v3-uk) (training for Ukrainian), [byte24](https://huggingface.co/byte24/parakeet-tdt-0.6b-v3-uk-int8-sherpa) (compressed build). The files come from [movo-models](https://github.com/web-revizor/movo-models).
- Emoji: [multilingual-emotions-small](https://huggingface.co/Horizon-Labs/multilingual-emotions-small) by Horizon Labs (Apache-2.0), based on [mmBERT](https://huggingface.co/jhu-clsp/mmBERT-small) (MIT) and trained on [GoEmotions](https://huggingface.co/datasets/google-research-datasets/go_emotions) (Apache-2.0). Downloaded only when you ask. ONNX Runtime runs it through [ort](https://github.com/pykeio/ort) (MIT / Apache-2.0).
- [Slint](https://slint.dev) for the windows, [Velopack](https://velopack.io) for the installer and updates, and the Rust crates listed in `Cargo.lock`.
