---
name: frameever
description: >-
  Record the screen, a window, an area, a camera or audio only on this computer, take screenshots, and
  work with FrameEver recordings: list, rename, delete, import, trim, caption, validate, inspect, export to
  MP4, GIF, MP3, WAV or subtitles, and compress them.
  Also updates FrameEver itself. Use when the user asks for any of this without opening the FrameEver app,
  or asks an agent to record, capture, export or compress something. Everything stays on this computer.
---

# FrameEver

Use the `frameever` command, not the app's window. If it is not found, tell the user to install it in
FrameEver under Settings > Advanced > Command line.

Read the contract once per task. It lists every command, output shape, exit code and environment variable:

```sh
frameever guide --json
```

Add `--json` to any command. Stdout is the result, stderr is diagnostics. `frameever <command> --help` lists flags.

## Record

```sh
frameever doctor --json
frameever targets --json
frameever record start --screen <id> --detach --json
frameever record stop --id <recordingId> --json
frameever project validate <path.ever> --json
```

- Record a screen or window only when the user asked for it. It captures their display.
- Choose the source with `--screen`, `--window` or `--camera`, add `--mic` or `--system-audio`, or use `--audio` for sound only.
- When an app has several windows and `targets` shows no titles, add `--title <words the user gave>`.
- For a break in a detached recording, run `frameever record pause --id <recordingId> --json`, then the same with `resume`.
- For part of a screen, add `--area <x,y,width,height>` to `--screen`, in the units of that screen's `logicalSize`.
- A recording is complete only when `recordingMetaExists` is `true`. Exit codes 3 and 4 mean it stopped early and what was captured is saved.

## Edit

```sh
frameever project inspect <path.ever> --json
frameever project config patch <path.ever> --patch-json '{"timeline":{"segments":[{"recordingSegment":0,"start":2,"end":9.5,"timescale":1}]}}' --json
frameever presets list --json
frameever project apply-preset <path.ever> --name <preset> --json
frameever captions create <path.ever> --language zh --json
frameever captions export <path.ever> --output out.srt --json
```

- `inspect` gives the length of each clip and the current configuration. Patch only what should change; an array replaces the whole array.
- Cut first, then create captions, so they match the edit.
- The first `captions create` may download a caption model, which takes a few minutes.
- `error` code `openInEditor`: the user has the project open. Ask them to close it, then retry.
- To edit a video, audio or image file, run `frameever recordings import <file> --json` and edit the project it returns.

## Use a recording

```sh
frameever recordings list --json
frameever export <path.ever> --output out.mp4 --json
frameever compress <path.ever> --json
frameever screenshot --screen <id> --path shot.png --json
```

- `export --format mp3` or `wav` writes the sound of a project alone.
- `compress` makes a smaller copy of an Instant recording beside the original.
- `frameever recordings rename <path> <name>` renames one. `frameever recordings delete <path>` moves it to the Recycle Bin.
- `frameever open <path.ever>` shows a recording in the app. `frameever open --settings <page>` opens a settings page.

## Update FrameEver

```sh
frameever update --check --json
frameever update --json
```

- `update` downloads, installs and restarts FrameEver by itself. The user does not have to click anything.
- After `installing`, wait a minute without running `frameever`, then confirm with `frameever version --json`.
- `error` code `busy` means a recording or export is running. Retry when it ends.

## Limits

- `contentProtection` in `frameever guide --json` is the user's choice in FrameEver.
  - `true`: results leave out caption text, typed keys and window titles. Do not open or read a recording, screenshot or subtitle file unless the user asks.
  - `false`: they are included, and you may read those files when the task needs it.
- Everything stays on this machine.
