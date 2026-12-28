# Record

Record only when the user asked. Check `frameever doctor --json` and `frameever targets --json`.
Choose the requested source below. Start with `frameever record start <source and options> --detach --json`
and keep the returned `recordingId`. Without `--detach`, pass `--duration <seconds>` for a timed recording.

## Windows gameplay

Use the game's own window ID. This example records up to 60 fps without the system title bar.
Include `--system-audio` when sound is wanted. It captures all system sounds by default.
Add `--window-audio app` if the user wants only game audio.

```sh
frameever record start --window <id> --window-style client --system-audio --fps 60 --detach --json
```

This starts Studio without the microphone or camera. Check the session while the game is playing.
For 1080p, check the client size or set the export size. The outer window includes borders.

## Check the recording

- Match `recordingId` in `frameever record status --json`. When done, run `frameever record stop --id <recordingId> --json`. A timed foreground recording emits its own stop result.
- Check `recordingMetaExists` and the stop reason. Exit codes 3 and 4 after recording starts mean it stopped early. Report the saved portion. Run `frameever project validate <path.ever> --json` for a Studio project. For an MP4, follow `frameever guide export --json`.
- `appAudio` in status and the stop result summarizes app input since start. `noSamples` means no samples yet, `silent` means only zeros, and `signal` means some nonzero input. It cannot verify continuous sound or the final mix. If silence is unexpected, check the game's background audio setting.
- For Studio, check `screenFrames` on stop or in a completed session's status. Report `lostInCapture`, `lostBeforeEncoder` and `lostInEncoder` separately. Zero losses do not prove the game rendered at the requested rate. Missing fields mean unknown.

## What to record

| The user wants | Use |
|---|---|
| A whole screen | `--screen <id>` |
| Part of a screen | `--screen <id> --area <x,y,width,height>`, in the units of that screen's `logicalSize` |
| One program, while they keep working | `--window <id>` |
| A game or window without the Windows title bar and borders | `--window <id> --window-style client` |
| The camera alone | `--camera <deviceId>` without a screen |
| Sound alone | `--audio` with `--mic <name>`, `--system-audio` or both |

Add `--camera`, `--mic` and `--system-audio` to a screen or window as needed. When an app has several windows and `targets` shows no titles, run `frameever targets --title <words the user gave> --json`.

## A window in the background

- `--window` records that window alone. It can stay behind other windows and without focus. With `--mode instant` and `--camera` together it records the window's place on the screen, with whatever covers it: use Studio then.
- On Windows, `--window-style client` keeps the window isolated and removes its system frame. Title bars drawn by the app stay. With a camera, use Studio for this style.
- On Windows, `--system-audio` follows the saved sound setting. By default it includes other apps and notifications. Use `--window-audio app` only when the user wants just the program and its child processes. If a game stops sending audio in the background, app capture cannot recover it. If isolation is unavailable, app capture fails. Only use `--window-audio all` when the user wants all system sound.
- A minimized window draws nothing. It is opened again behind the others when recording starts. If `frameever record status --json` shows `windowMinimized` later, the picture stands still: tell the user.
- Some programs slow down without focus. In Unreal Editor, turn off Editor Preferences > Use Less CPU when in Background.
- A window resized while recording is fitted into the starting size with black bars.

## Mode and picture

- Studio, the default, gives a project to edit. `--mode instant` gives a finished video.
- Studio: `--quality ultra`, or `--video-bitrate <Mbps>`. Instant: `--max-resolution`, `--click-highlight`, `--show-input`. Both: `--fps`.
- Camera, microphone and system audio are off unless requested with their flags. Without `--fps`, FrameEver uses the configured frame rate.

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
