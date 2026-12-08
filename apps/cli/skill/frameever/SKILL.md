---
name: frameever
description: >-
  Record the screen, a window, an area, a camera or audio only on this computer, take screenshots, and
  work with FrameEver recordings: list, validate, inspect, export to MP4, GIF, MP3 or WAV, and compress them.
  Use when the user asks for any of this without opening the FrameEver app, or asks an agent to record,
  capture, export or compress something. Everything stays on this computer.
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
- A recording is complete only when `recordingMetaExists` is `true`. Exit codes 3 and 4 mean it stopped early and what was captured is saved.

## Use a recording

```sh
frameever recordings list --json
frameever export <path.ever> --output out.mp4 --json
frameever compress <path.ever> --json
frameever screenshot --screen <id> --path shot.png --json
```

- `export --format mp3` or `wav` writes the sound of a project alone.
- `compress` makes a smaller copy of an Instant recording beside the original.
- `frameever project inspect <path.ever> --json` reads a project's metadata and editor configuration.

## Limits

- Results hold paths, ids, status and device names. Never open, play or send a recording, screenshot or transcript unless the user asks.
- Nothing is uploaded; there are no sharing commands.
