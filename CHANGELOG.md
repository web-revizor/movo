# What's new in Movo

<!-- Generated from changelog/ by ~/.claude/tools/changelog: write new items in changelog/unreleased.md. -->

## 1.6.1 — 2026-12-29

### New
- The Movo window has two looks: «Movo», dark with pink accents, and «As in Windows», light or dark along with the system. Choose in «System» → «Appearance». After the update you keep the usual one, «As in Windows»; new users start with «Movo».
- The summary of a conversation can be saved to a file, as Markdown or plain text.
- The buttons to copy, save and process again are now above the recording's text, and in the same places for its summary.
- The name of each page and its buttons are on one line. In a wide window «Text» and «Summary» are there too, which leaves more room for the text.
- Before deleting a recording Movo asks in a window of its own, so it is harder to delete one by accident.
- New icons: processing again, deleting, opening a file, the sections «Models» and «Dictations».
- When you switch, say, between «Text» and «Summary», the mark of the chosen one glides over.
- The installer's window shows Movo's icon and name.

### Fixed
- The window no longer jumps when you go from one section to another.
- If a recording is gone by the time you have chosen where to save its text, Movo tells you.

## 1.6.0 — 2026-12-28

### New
- ★ Movo makes summaries of recorded conversations: the main points, decisions, tasks and open questions. Click a point to see its place in the conversation. You can correct, add and delete points, and compare a new summary with the old one. To make summaries, connect OpenAI, Google, OpenRouter or Claude in «Models» with your own key (the service may charge for it), or your own server, for example LM Studio or Ollama. Only the text is sent, the audio stays on your computer. Before the first text goes to a service or to a server that may pass it on, Movo asks you.
- Movo asks about words in a recording it is not sure of. Say once what is right, and it writes the word that way from then on. Other doubtful words are underlined: click one to correct it. Works for recordings processed with the Parakeet UK model; process older ones again. The questions can be turned off in «Replacements».
- Movo can add emoji that fit the mood of the text to your dictation: after sentences or at the end. Download their model (289 MB) in «Models» and turn emoji on in «Text». While they are on, Movo takes about 320 MB more memory.
- Movo can remember what you dictate. The last text stays on the clipboard in place of what you copied before, so you can paste it again with Ctrl+V. The last five are kept in «Dictations» until Movo closes. Turn it on there.
- Emoji and remembering are quickly switched on and off with the buttons in the indicator or in the tray menu.
- While you dictate, Movo can turn down or pause music, videos and other sound, then put everything back as it was. Choose which in «Microphone». Calls are left alone.
- Recordings, models and saved dictations can be kept in another folder or on another disk: «System» → «Where the data is kept». Movo moves them there itself and restarts.
- Settings are saved as you change them; there is no «Save» button any more. The recording settings open right over the list of recordings.

### Fixed
- Recordings processed with the Parakeet UK model have fewer torn and made-up words.
- With «Remove echo from the speakers» off, what you said stays whole in the recording, even where the other person spoke at the same time.
- If you press «Update and restart» while Movo makes a summary, processes a recording or moves its data, it updates as soon as it finishes.
- An extra icon no longer appears on the taskbar while recording.

## 1.5.0 — 2026-12-20

### New
- You can listen to a recording right on its page, if its audio was kept. The player under the text shows who speaks when, the line you hear is marked and the text follows it. Click a line to play from there. You can skip by line or by 10 seconds and change the speed.
- After «Process again», Movo shows the old and the new text with the changes marked. Keep either one, or take only the changes you want.
- The new «People» section keeps the people from your conversations. Click a speaker in a recording and say who it is; next time, choose them from the list. Put people into categories such as work and home, and show only the recordings of the people and categories you choose.
- The new «Replacements» section is for words Movo keeps getting wrong: list what it hears and how to write it. Replacements work in dictation and in new recordings. To add a word from a recording, point at its line, click the pencil and choose the word.
- The new «Agents» section lets AI agents on your PC, such as Claude Code, find and read the recordings you open to them, and name them if you allow it. Access is off until you turn it on. Agents can't get the audio or delete anything. If an agent works in the cloud, the text it reads goes to its server.
- Click the tray icon to open your recordings. The icon's menu now has «Open Movo».
- Click a Movo notification to open what it is about: a recording, the list of recordings or the settings.
- Every section uses the whole window when it is maximized, and the menu is split into groups.
- The recording settings have a switch, «Remove echo from the speakers». If you use headphones, you can turn it off.
- If nobody is heard for 3 minutes while a conversation is recorded, Movo asks whether it is over. It keeps recording until you answer.

### Fixed
- Movo notices the start and the end of a call sooner. The recording stops a few seconds after the call ends, also when you started it yourself while calling.
- The Movo window changes its accent colour together with Windows while it is open.

## 1.4.0 — 2026-12-16

### New
- You can see how the processing of a recording is going: the percentage, about how much time is left, and how many recordings are waiting.
- «Recordings» now has a search by name, speaker and the text of conversations. In the open recording the places found are marked and you can move between them. Ctrl+F takes you to the search.
- You can give a recording a name of your own: click the pencil beside its name. The name stays after the recording is processed again and is offered as the file name when you save the text.
- The «…» menu of a recording has «Details»: how long processing took, which model recognized the text, how many voices it has and how much space the audio takes. Older recordings show only what is known about them.
- The Movo window can be resized and maximized. It opens where you closed it, at the same size.
- «System» has separate switches for checking for updates and for installing them: Movo can just tell you about a new version and leave it to you when to install it.

### Fixed
- «Stop processing» works at once. On a long conversation it used to take over a minute.
- Long recordings are processed a little faster.

## 1.3.0 — 2026-12-16

### New
- There is a new «Models» section. From it you can download Parakeet UK, a model that recognizes Ukrainian conversations more accurately. It takes 640 MB on disk and 1–2 GB of memory while a recording is processed. The download starts only when you click, can be cancelled, and goes on from where it stopped if the connection breaks. To have it write the text of your recordings, press «Use for recordings» and «Save». Dictation still uses the built-in model.
- Conversations are still recognized on your PC: only the model itself comes from the internet, and recordings are never sent anywhere.
- The recording settings let you choose the conversation languages separately when they differ from the dictation ones.
- In «Recordings» the list is now on the left, and the recording you choose opens beside it.

### Fixed
- Movo splits one person into several speakers much less often. To fix a recording you already have with its audio, open it and choose «Process again» in the «…» menu.

[changelog/](changelog/)
