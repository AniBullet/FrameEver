# FrameEver CLI

FrameEver screen recording from the command line. The `frameever` command is built for scripts, local
automation and AI agents: every command can print JSON, and nothing it records leaves your computer.

## Install

In FrameEver: Settings → CLI → Install CLI. This puts a `frameever` command on your PATH that runs the
CLI bundled with the app (`frameever-cli.exe` next to `FrameEver.exe`). Open a new terminal afterwards.

## For agents

FrameEver ships one skill, `frameever`, in the open Agent Skills format. It tells an agent when to use the
`frameever` command and sends it to one topic of `frameever guide` (`record`, `edit`, `look`, `captions`, `export` or `settings`, from `apps/cli/guide/`) for what the user wants. Install it in FrameEver under
Settings → Advanced → Command line → AI agents, with the installer option, or by hand for one agent:

```sh
frameever agents install --target <codex|claude|cursor> --dry-run --json
frameever agents install --target <codex|claude|cursor> --yes --json
frameever agents remove --target <codex|claude|cursor> --yes --json
```

Each agent gets one copy, in the folder it reads (`~/.claude/skills`, `~/.codex/skills`, `~/.cursor/skills`).
Cursor also reads the Claude and Codex folders, so it shares their copy instead of getting a second one.
`frameever agents remove` without `--target` removes every copy FrameEver installed. Restart the agent afterwards.
The full machine-readable contract is always `frameever guide --json`.

Desktop agents that read Windows UI Automation can also drive the app's windows directly. Every
button, tab, switch and dropdown has a role and a name in the interface language; the controls below
also have a fixed `AutomationId` that stays the same in every language:

| Window | AutomationId |
|---|---|
| Main window | `mode-instant`, `mode-studio` (tabs), `target-display`, `target-window`, `target-area`, `target-camera`, `target-audio` (tabs), `target-display-choose`, `target-window-choose`, `start-recording`, `recording-options`, `screenshot`, `library`, `settings` |
| Recording bar | `stop-recording`, `pause-recording`, `restart-recording`, `delete-recording`, `chapter-mark`, `draw` |
| Editor | `export`, `play`, `transport-prev`, `transport-next` |
| Settings | `settings-<page>` (tabs: `settings-general`, `settings-recording`, …) |

## Output conventions

- Pass `--json` for JSON on stdout; stderr stays human-readable.
- On failure the process exits non-zero, and in JSON mode the last object carries an `error` field.
- `record` and `export` stream newline-delimited JSON events.

### Low disk space

`frameever record` watches free space on the recording's drive, like the FrameEver app. It refuses to start
when 512 MB or less is free, and emits a `{"type":"storage","status":"low",...}` event when space runs low.
Before saving would no longer fit, it stops by itself, saves everything captured so far, emits `stopped` with
`"reason":"lowStorage"` and then an `error` event with `"code":"lowStorage"`, and exits `3`. The saved project
is complete: validate and export it as usual. A detached recording records the same in its session
(`storageLow`, `stopReason` in `frameever record status`), and `frameever record stop` reports it and exits `3`.

### Capture failures

When a Studio capture fails part way (for example the encoder stops), `frameever record` recovers what was
captured until then, like opening the recording in FrameEver does, emits `stopped` with `"reason":"captureFailed"`
and an `error` event with `"code":"captureFailed"`, and exits `4`. `frameever export` of a Studio project that an
earlier version left marked failed recovers it the same way before exporting.

### Studio recording still finishing (Windows)

When the tracks of a Studio recording are still being written at the stop limit, `frameever record` waits up to
120 s for them. If they finish, it saves the recording and emits `stopped` as usual. If not, it emits an `error`
event with `"code":"stillFinishing"` and exits `1` without waiting further. Nothing is discarded:
`frameever export <path.ever>` or opening it in FrameEver recovers the recording. A detached recording records
the same message and code in its session, and `frameever record stop` reports both. `record stop` waits 180 s by
default, long enough for that outcome. Once a detached recording has stopped and is writing its files, its session
shows `saving` in `frameever record status`, and `record stop` keeps waiting for it up to 10 minutes from the stop.
A `--timeout` replaces both waits and ends the recording process when it runs out.

## Environment variables

| Variable                   | Used by               | Notes                                                    |
| -------------------------- | --------------------- | -------------------------------------------------------- |
| `FRAMEEVER_NO_MODIFY_PATH` | `desktop install-cli` | Set to skip editing shell profiles / the user PATH.      |
| `FRAMEEVER_AGENT_HOME`     | `agents`              | Folder used in place of the home folder for agent skills. |

Run Command automations receive `FRAMEEVER_PROJECT_PATH`, `FRAMEEVER_IMAGE_PATH` and
`FRAMEEVER_OUTPUT_PATH` when the trigger provides them. FrameEver Converter brings rules over from older versions.

## Typical workflow

```sh
frameever doctor --json                               # permissions and capture readiness
frameever targets --json                              # screens, windows, cameras, microphones
frameever record start --screen <id> --json --detach  # -> {"type":"started","recordingId","pid","path"}
frameever record stop --id <recordingId> --json       # finalize the .ever recording
frameever project validate <path.ever> --json          # confirm it is complete
frameever export <path.ever> --output out.mp4 --json   # H.264 by default; --codec hevc|av1
```

## Commands

- `record start` / `stop` / `status`: record in the foreground or with `--detach`, and manage sessions. The project folder is created only once the devices are ready, `--detach` needs a UTF-8 path, `stop --timeout` takes a finite number of seconds from 0, and `stop` without `--id` picks the one recording that is still running. A session counts as running only while the worker that wrote it is: same PID and same process start time, so a PID the system has given to another program does not count, and `stop` never signals that program. Session files from before this check have no start time and never count as running. `--area X,Y,WIDTH,HEIGHT` with `--screen` records part of that screen, in the units of its `logicalSize`. `--audio` records only the microphone (`--mic`) and system audio (`--system-audio`), with no screen or camera, and needs at least one of them; it always makes a Studio project, whatever `--mode` says, which opens in the editor and exports with `--format mp3|wav`, or as video once the editor has given it visuals. `--fps` never goes above the display's refresh rate: a Studio recording takes up to 120 fps on Windows and 240 on macOS, an Instant recording up to 120. `--video-bitrate <Mbps>` (2 to 400, Studio recordings of a `--screen` or `--window` only) sets the screen video's bitrate in place of the quality preset's; the camera keeps its own. `--video-encoder hardware` keeps a macOS Studio recording on the hardware encoder at sizes and frame rates where the default `auto` switches to the software encoder; on Windows it behaves like `auto`.
- `record start --window`: the window alone is recorded, also while other windows cover it. `--window-style client` on Windows removes the system title bar and borders while keeping the window isolated. With a camera this requires Studio. `--window-style screen` records its place on the screen with whatever covers it. On Windows, `--system-audio` records all system sound by default. It follows the saved App sound only setting. Override it for one recording with `--window-audio all` or `--window-audio app` (the program and its child processes on Windows 10 2004 and later). App-only capture fails if its process cannot be isolated. The optional `appAudio` field in status and stopped events summarizes input since start (`noSamples`, `silent`, or `signal` for any nonzero sample). Completed Studio sessions can report `screenFrames` in status as well as on stop. A window resized during the recording is fitted into the starting size with black bars. A minimized window is opened again behind the others when the recording starts; minimized later, its picture stands still and `record status` shows `windowMinimized`.
- `record start --quality compatibility|balanced|ultra` is for Studio; `--max-resolution`, `--click-highlight` and `--show-input` are for `--mode instant`.
- `export`: render a `.ever` project to a video file. `--tracks screen,camera,microphone,system-audio` (or `all`) writes the recorded tracks of a Studio recording as separate files that follow the edit (`Screen.mp4`, `Camera.mp4`, `Microphone.wav`, `System audio.wav`) into the `--output` folder, `<project>/output/tracks` by default; it takes `--fps` only. A video export follows the project's saved Enhance quality choice (`enhanceQuality` in its configuration, off when absent); a tracks export never does. The cursor follows hover highlights only where the editor has already found them (a `*.cursor-hover.json` beside each screen video): `export` does not look for them. MP4 output always gets the `.mp4` extension, and `--settings-json` is checked like the flags (fps and resolution above zero). `--format mp3` (192 kb/s stereo) or `--format wav` (16-bit, 48 kHz) writes the edited sound of a Studio project alone, music included, to `<project>/output/result.mp3` or `result.wav` by default; it takes none of the video options.
- `export`, `export-preview`, `project inspect` and `project config get|set` refuse a project whose unused clip media clean-up was interrupted (an `unused-media-journal.json` in it), and `project validate` lists it as a problem: opening the project in FrameEver finishes or undoes the clean-up. `export`, `export-preview` and `config set` also wait up to 30 s while FrameEver is cleaning up the project or a recording still holds it; several exports of one project still run side by side, while `config set` waits for them.
- `compress <path.ever>...`: make the smaller HEVC copy of Instant recordings that the library's Compress makes, beside the original; `--keep-only-compressed` then removes the original. A recording that already has a compressed version is skipped.
- `screenshot`: capture a still of a screen, a window or, with `--area`, part of a screen.
- `targets`: list screens, windows, cameras and microphones. Window titles are left out while content protection is on; `--title <text>` lists only the windows whose title contains the text, with their titles. Minimized windows are listed with `minimized: true` and no `bounds`.
- `record pause` / `resume`: hold and continue a detached recording. The worker follows a `<id>.pause` file, so the command returns once the recorder has switched; a paused session has the status `paused`, and paused time does not count towards `--duration`.
- `record mark` / `discard`: add a chapter mark to a detached Studio recording; end a detached recording and move it to the Recycle Bin without running automations.
- `project auto-zoom <path>`: make the zooms the editor's Generate makes from the recorded clicks. Done by the app, like `captions create`.
- `project inspect` / `validate` / `config get|set|patch`: inspect and edit `.ever` projects. They never return the input record, and while content protection is on (Settings › Advanced › AI agent skill, the default) keyboard and caption segments come back without their text (`set` and `patch` keep the text of segments the project already has). `inspect` gives the length of each recorded clip and of the edit. `patch` is a JSON merge patch. Changes are refused while the project is open in the editor, which would overwrite them.
- `project add <path>`: copy music, a picture, a background picture or a camera picture into a project and use it. Done by the app.
- `settings list|get|set|reset`: FrameEver's settings, except those only the person changes (content protection, storage folder, excluded windows). The list is `crates/utils/src/setting_catalog.rs`.
- `presets save|rename|delete|default`: manage the editor presets.
- `presets list`, `project apply-preset <path> --name <preset>`: use the editor presets saved in FrameEver.
- `captions create <path>`: transcribe a Studio project and turn its captions on; a missing caption model is downloaded first. `captions export <path> --output <file.srt|file.vtt>` writes them to a file. Neither prints the text.
- `recordings list`: list `.ever` recordings in the FrameEver library; `--screenshots` lists the screenshots, which `export <path> --output <file.png>` writes with their annotations.
- `recordings rename <path> <name>`, `recordings delete <path>` (to the Recycle Bin), `recordings import <file>`: change the library. These and `captions create` are done by the app (`crates/utils/src/app_request.rs`, `apps/desktop-gpui/src/agent_requests.rs`), which the command starts in the background when it is not running.
- `open <path>`: open a recording, a screenshot project or a video file on screen.
- `update`: check GitHub Releases, then download, verify and install the newest signed release and restart FrameEver, with no clicks. FrameEver starts in the background if it is not running. The command talks to the app over the same local, authenticated endpoint as the installer (`crates/utils/src/update_request.rs`) and ends at `installing`, because the installer replaces the command too. It refuses with code `busy` while a recording, export, import or transcription runs, in the app or in another `frameever` process. `--check` only reports.
- `doctor` / `version` / `guide`: diagnostics, version, and the agent capability manifest.
- `automations list`: list the rules from Settings → Automations that the CLI runs.
- `desktop status|install-cli|uninstall-cli`: manage the `frameever` command on PATH.
- `agents install|remove`: install or remove the FrameEver skill for one agent.
- `completions <shell>`: shell completion scripts.

## Automations

Rules made in Settings → Automations are shared with the desktop app, which runs them after the recordings,
screenshots, imports and deletes it makes, and with the CLI, which runs them after `screenshot` and
when a recording finishes. Save, export, reveal, open, run command, apply preset and delete run here (save never copies a file onto itself or a hard link to it, reveal selects the file in its folder, and duration conditions work for Studio recordings);
clipboard, OCR, notification and open-editor actions need the desktop app and are skipped. See the active rules with `frameever automations list --json`.

Run `frameever --help` or `frameever <command> --help` for every flag.
