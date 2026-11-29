# Handoff: FrameEver

The state of the work on one page. Keep it that short: when something here stops being true, replace it.

- What is left: the open issues on `AniBullet/FrameEver` (`docs/agents/issue-tracker.md`).
- What a ticket did: its closing comment (commits, per-commit verdicts for upstream ports, what was seen failing, measurements, what was not checked). Do not copy it here.
- Why something is the way it is: `docs/adr/`, `GLOSSARY.md`, `docs/design/README.md`.
- Everything before 2026-11-20: `handoff-until-2026-11-20.md` (the old handoff, by ticket) and `0.6.1.md` (the upstream merge log).

## Where things stand (2026-11-29)

- FrameEver 1.1.5 was released on 2026-11-29 (`v1.1.5`: #260 to #265 and #267: Studio frame rates and custom bitrate, Windows stop and lost-frame fixes, the update prompt as a title-bar label, default names, UI Automation). 1.1.4 on 2026-11-28 is #258 and #259 (one app-wide compression queue with cancel and pause-while-recording, `frameever compress`, the compression design page `docs/design/surfaces/compression.html`, icons that set their own colour; 1.1.3 on 2026-11-26 is #255 to #257; 1.1.0 to 1.1.2 on 2026-11-25, 1.0.0 on 2026-11-19): Windows installer, FrameEver Converter, macOS disk image, `latest.json`. 1.1.1 is #247 to #252; the owner released it before looking at any of it in the running app, so what they find comes back as new issues. 1.1.2 is #254 (the preview's picture is no longer under its controls) and #253 (one process-wide raw mouse hub, `crates/recording/src/mouse_hub.rs`, read by the input display, click highlights and Studio click events). The keyboard is still polled and has the same blind spot in principle. #252 (mouse held in a game) stays open until the owner confirms it there; #253 is the same blind spot in click highlights. macOS is built and tested in CI only; nothing has run on a real Mac, so the macOS fixes of #196, #219, #238 and #239 have only been compiled.
- `main` is the only branch that matters. Work is one ticket at a time in the main checkout.
- The upstream comparison #192 (`5a8927de5..beb537fe6`) is closed: every child ticket is done, and each closing comment says what was ported and why. The last ones were #231 (device switching leftovers), #220 (chapter marks move with the late-audio migration) and #204 (the app runs the Automations rules after its own recordings, screenshots, imports and deletes, `src/automation.rs`, without upload).
- Round `beb537fe6..55a188028` is done: #241 (capture, rendering, export and caption fixes), #242 (camera picture) and #243 (library folders, pins, smart folders, content-drawn cards; design in `docs/design/surfaces/main-window-library.html`, section Folders) are on `main`. #244 and #245 removed the last ties to official Cap: caption models live in our own folder and download from our `models-v1` release, and the forked build dependencies come from `AniBullet/frameever-*` mirrors. The rest of the range is web, billing, iOS, Linux and the meetings product, not taken (ADR-0012).
- Round `55a188028..efe94b1d3` (2026-11-24 to 2026-11-27) is done: #263 (a late Windows Studio stop saves in the background behind the library card's saving state, `src/library/saving.rs`, with a 10-minute ceiling before recovery; screen frame totals are counted on Windows only) and #264 (Studio frame rates up to `MAX_STUDIO_FPS`, 120 on Windows and 240 on macOS, plus Match display; Instant has its own frame rate; a Custom Studio screen bitrate of 2 to 400 Mbps; the Studio recording size under Studio quality; `frameever record --video-bitrate`). The rest is web, billing, uploads, Linux audio and meetings, not taken. The next comparison starts at `efe94b1d3`.

## Waiting for the owner in the running app

Agents never screenshot the owner's screen, so nothing visible is confirmed until the owner has looked. The closing comments of #180 to #194 each end with a "Not checked" line, and the old handoff has 51 such notes going back to October. They have not been gathered into one list. What the owner finds becomes a new issue; it does not reopen the ticket.

## Things that cost time before

- `pnpm fe test --all` does not run the library tests of `frameever-recording`, `frameever-project` or `frameever-rendering`: run `pnpm fe test --crate <package>` for the ones a change touches. No `pnpm fe` command runs a root-workspace crate's `tests/` folder, so a ported integration test goes into the library as a `#[cfg(test)]` module.
- `pnpm fe fmt` and the format check in `pnpm fe lint` cover the GPUI workspace and six root crates only. They skip `frameever-rendering`, `frameever-editor`, `frameever-recording`, `frameever-project` and `frameever-verify`: after editing those, run `cargo fmt -p <package>` and restore the files you did not touch.
- `crates/verify/tests/recording.rs` runs with `FRAMEEVER_VERIFY_CAPTURE=off cargo test -p frameever-verify --test recording` (FFmpeg's `bin` on `PATH`); without that variable its `real_capture` test opens a window and records it.
- A single ticket never gets its own worktree: each one compiles the GPUI app from scratch (10 to 20 minutes). A worktree that is needed anyway wants the git-ignored setup copied from the main checkout first: `.cargo/config.toml`, `target/native-deps`, `target/ffmpeg` and `apps/desktop-gpui/assets/fonts/harmonyos-sans`.
- After the checkout moves or is renamed, a stale `ffmpeg-sys-next` build cache points at the old folder and linking fails with `avcodec.lib` missing: `cargo clean -p ffmpeg-sys-next` in both workspaces.
- Package from the main checkout. MSVC's linker and NSIS fail past 260 characters even with Windows long paths on.
- In a new clone, set the `upstream` remote and `gh repo set-default AniBullet/FrameEver` as `docs/agents/issue-tracker.md` says.
- gpui: a native modal dialog is opened from a spawned task's async body, never inside a listener, `update` or `render` (it panics with "RefCell already borrowed"); `window.request_animation_frame()` is called only while drawing.
- Upstream ports: read upstream's own commits (`git log --no-merges <merge>^1..<merge>`), not the merge diff. Try `git apply --3way` with the crate names rewritten first; when it conflicts in more than a few places, port by hand from the diff. Bring upstream's test over and watch it fail before the fix.
