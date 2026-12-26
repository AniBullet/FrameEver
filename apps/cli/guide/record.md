# Record

Record a screen or window only when the user asked for it. It captures their display.

```sh
frameever doctor --json
frameever targets --json
frameever record start --screen <id> --detach --json
frameever record stop --id <recordingId> --json
frameever project validate <path.ever> --json
```

A recording is complete only when `recordingMetaExists` is `true`. Exit codes 3 and 4 mean it stopped early and what was captured is saved.

## What to record

| The user wants | Use |
|---|---|
| A whole screen | `--screen <id>` |
| Part of a screen | `--screen <id> --area <x,y,width,height>`, in the units of that screen's `logicalSize` |
| One program, while they keep working | `--window <id>` |
| The camera alone | `--camera <deviceId>` without a screen |
| Sound alone | `--audio` with `--mic <name>`, `--system-audio` or both |

Add `--camera`, `--mic` and `--system-audio` to a screen or window as needed. When an app has several windows and `targets` shows no titles, run `frameever targets --title <words the user gave> --json`.

## A window in the background

- `--window` records that window alone. It can stay behind other windows and without focus. With `--mode instant` and `--camera` together it records the window's place on the screen, with whatever covers it: use Studio then.
- With `--system-audio` only that program's sound is recorded. `--window-audio all` takes everything playing.
- Record a game or a program running in a game engine by its own window, not the editor's.
- A minimized window draws nothing. It is opened again behind the others when recording starts. If `frameever record status --json` shows `windowMinimized` later, the picture stands still: tell the user.
- Some programs slow down without focus. In Unreal Editor, turn off Editor Preferences > Use Less CPU when in Background.
- A window resized while recording is fitted into the starting size with black bars.

## Mode and picture

- Studio, the default, gives a project to edit. `--mode instant` gives a finished video.
- Studio: `--quality ultra`, or `--video-bitrate <Mbps>`. Instant: `--max-resolution`, `--click-highlight`, `--show-input`. Both: `--fps`.
- What a command leaves out follows FrameEver's settings.

## While it runs

```sh
frameever record status --json
frameever record pause --id <recordingId> --json
frameever record resume --id <recordingId> --json
frameever record mark --id <recordingId> --name <chapter> --json
frameever record discard --id <recordingId> --json
```

- `mark` names the current moment of a Studio recording. Find the marks again as `chapterMarks` in `frameever project inspect <path.ever> --json`, and cut there.
- `discard` ends the recording and moves it to the Recycle Bin.
- `--duration <seconds>` stops by itself.

## A still picture

```sh
frameever screenshot --screen <id> --path shot.png --json
```

It takes `--window` and `--area` too.
