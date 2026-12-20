# What's new in Movo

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

## 1.2.7 — 2026-12-15

### Fixed
- On some PCs Movo didn't start and Windows said that VCRUNTIME140.dll was not found. Movo no longer needs that file, and there is nothing extra to install.

## 1.2.6 — 2026-12-12

### New
- The «Text» section has a new switch, «Fit the text to the field». Movo looks at the text around the cursor: it starts with a capital letter at the start of a sentence and a small one in the middle, puts a space before the text when it would otherwise stick to the word before, and adds a period and a space after the text only where they belong. If a period or question mark already follows the cursor, no second one appears. If a program doesn't show Movo the text in the field, the text goes in as a sentence: capital letter, period and a space. The separate first-letter, end and space settings are now under «More» and apply when the switch is off. A new install has the switch on; it is also on if you had chosen «Automatic» before, otherwise turn it on yourself.

### Fixed
- If a message notification comes while you record a voice message, Movo no longer offers to record a conversation. The offer shows once the other person has been talking for a few seconds.
- When the text couldn't be pasted, the pill now says so in yellow with a clipboard icon and keeps the message up longer, with a bar at the bottom showing how long it stays. The message now fits in full. The text stays on the clipboard: paste it with Ctrl+V. Movo notes each such case in paste-failures.log next to its settings: which program was open and what read the clipboard. Your dictated text is not in it.

## 1.2.5 — 2026-12-10

### New
- If Movo has already noticed a call and you press «Record a conversation» yourself, it records the call's program, as after the offer, and stops when the call ends. With no call or several calls at once, it records all of the computer's sound, as before.
- In conversation records Movo tells the other people apart more accurately: it less often splits one person in two or mixes up who said what. To label a record you already have this way, open it and press «Process again».

### Fixed
- Movo no longer offers to record a conversation while you record a voice message in a messenger. The offer shows once you hear the other person, as in a call.

## 1.2.4 — 2026-12-10

### New
- While a conversation is recorded, the pill is now small, sits in the top right corner and folds into a dot after 5 seconds. Point at it to open it again. You can drag the pill with the mouse, and next time it appears in the same place.

## 1.2.3 — 2026-12-10

### New
- While a conversation is recorded, Movo no longer recognizes speech on the go, so the call puts less load on the computer. The text appears after the recording, as before. To see it during the recording, turn this on in the recording settings.

### Fixed
- After recent Windows updates, Movo stopped offering to record when a call starts. The offer shows again, including for calls in a browser, such as Google Meet.
- After a long recording, clicking Stop recording no longer freezes Movo.
- If Movo is closed while a recording is still being processed, the next start shows that processing goes on, and a notification appears when the text is ready.

## 1.2.2 — 2026-12-08

### New
- In About, you can turn on saving the audio of your dictations, to help find out why a text came out wrong. The audio stays on your computer.

### Fixed
- When dictating in Ukrainian and English, a short phrase no longer turns into English.
- Clicking or moving the mouse while the text is being pasted no longer shows a Ctrl+V error when the text was pasted.

## 1.2.1 — 2026-12-07

### New
- About section: the Movo version and a Check for updates button, which works even with automatic updates turned off.
- When a new version is ready, every settings section says so at the bottom, with an Update button.
- If you haven't installed a new version a day later, Movo reminds you once more.

### Fixed
- What's new no longer comes up empty when the version offered is the one you already have.

## 1.2.0 — 2026-12-07

### New
- Audio and video files can be added to records and turned into text.
- When you process a record again, you can say how many people speak in it.
- The first letter of dictated text can be capital, small or automatic: capital at the start of a sentence, small in
  the middle of one.
- The end of dictated text can have a period, none, or be automatic: no period when you dictate into the middle of a
  sentence.
- The Button section lets you set how short a press starts a recording that runs until the next press, and the
  shortest recording that gets pasted.

### Fixed
- Quiet calls in records are now turned into text in full, and noise in long pauses is no longer made louder.
- Buttons pressed while the Movo window is active can now be learned, and their names are easier to read.
- At the first start Movo opens the Button section while it waits for your button.

## 1.1.1 — 2026-12-07

### New
- The list of records has Process again and Delete buttons.
- The buttons on a record's page are smaller. Copy and Process again are now in the ⋯ menu.

### Fixed
- The settings window's content is no longer cut off on the right.

## 1.1.0 — 2026-12-07

### New
- Conversation records: Movo records your microphone and the sound of your computer, then turns the conversation
  into text and marks who said what.
- When a calling app turns on the microphone, Movo offers to record the conversation.
- Speakers in a record can be renamed. The new names appear in the copied text and in the saved file.
- A record's processing can be stopped. If processing failed or you stopped it, the record can be processed again.
- A finished record can be processed again too, if its audio is kept.
- You can delete only a record's audio; the text stays.
- The recording settings have a page of their own. The Esc key goes back.
- A speaker's new name can be saved with the tick button.
- Recognition is now more accurate. The settings let you pick the speed and the number of processor cores.
- Automatic updates can now be turned off.
- Before and after an update Movo shows what has changed.

### Fixed
- The settings window opened from the notification area icon's menu now comes up on top of other windows.

## 1.0.0 — 2026-12-06

### New
- First release: dictation into any window by pressing a mouse button or key, offline.
