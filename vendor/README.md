# tinyasr in this repository

`tinyasr/` is the source of [tinyasr](https://github.com/dkaraush/tinyasr) by dkaraush (GPL-3.0-or-later, `tinyasr/LICENSE`)
at commit `70dc7786290e6481693242ab9f296b6e446576e1` (2026-12-05), changed for Movo.

- Changed files: `src/file.rs`, `src/lib.rs`, `src/model.rs`, `src/session.rs`. The caller supplies the voice activity
  detector, so the Silero model is not needed. `git log -- vendor/tinyasr` shows the upstream source and the changes as
  separate commits.
- Left out: `models/` and `web/`. `tools/fetch_tinyasr_models.py` downloads the models Movo uses from the same commit.

To move to a newer tinyasr: replace the files with the new upstream ones and commit, apply Movo's changes again and commit,
then update the commit above and the commit and checksums in `tools/fetch_tinyasr_models.py`.
