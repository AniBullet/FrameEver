use serde::Serialize;

use crate::{OutputFormat, write_json};

const GUIDE_SCHEMA_VERSION: u32 = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Topic {
    Record,
    Edit,
    Look,
    Captions,
    Export,
    Settings,
}

impl Topic {
    fn text(self) -> &'static str {
        match self {
            Self::Record => include_str!("../guide/record.md"),
            Self::Edit => include_str!("../guide/edit.md"),
            Self::Look => include_str!("../guide/look.md"),
            Self::Captions => include_str!("../guide/captions.md"),
            Self::Export => include_str!("../guide/export.md"),
            Self::Settings => include_str!("../guide/settings.md"),
        }
    }
}

const PROTECTION_ON: &str = "Content protection is on: results leave out caption text, typed keys and window titles. Do not open or read a recording, screenshot or subtitle file unless the user asks.";
const PROTECTION_OFF: &str = "Content protection is off: results include caption text, typed keys and window titles, and you may read those files when the task needs it.";

pub fn topic(topic: Topic, format: OutputFormat) -> Result<(), String> {
    let protected = crate::content_protection::is_on();
    let text = topic.text().replace("\r\n", "\n");
    match format {
        OutputFormat::Json => write_json(&serde_json::json!({
            "contentProtection": protected,
            "text": text,
        })),
        OutputFormat::Text => {
            println!(
                "{}\n\n{text}",
                if protected {
                    PROTECTION_ON
                } else {
                    PROTECTION_OFF
                }
            );
            Ok(())
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Guide {
    schema_version: u32,
    binary: &'static str,
    version: &'static str,
    description: &'static str,
    content_protection: bool,
    output_convention: OutputConvention,
    env: Vec<EnvVar>,
    exit_codes: Vec<ExitCode>,
    commands: Vec<CommandDoc>,
    notes: Vec<&'static str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OutputConvention {
    json_flag: &'static str,
    stdout: &'static str,
    stderr: &'static str,
    errors: &'static str,
    streaming: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EnvVar {
    name: &'static str,
    required: bool,
    used_by: &'static str,
    description: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExitCode {
    code: i32,
    meaning: &'static str,
}

#[derive(Serialize, Clone, Copy)]
#[serde(rename_all = "camelCase")]
enum OutputMode {
    SingleJson,
    Ndjson,
    AlwaysJson,
    TextOnly,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CommandDoc {
    command: &'static str,
    summary: &'static str,
    output_mode: OutputMode,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    event_tags: &'static [&'static str],
    requires_tty: bool,
    requires_duration: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    notes: Option<&'static str>,
}

const fn cmd(
    command: &'static str,
    summary: &'static str,
    output_mode: OutputMode,
    event_tags: &'static [&'static str],
) -> CommandDoc {
    CommandDoc {
        command,
        summary,
        output_mode,
        event_tags,
        requires_tty: false,
        requires_duration: false,
        notes: None,
    }
}

const APP_JOB_NOTE: &str = "FrameEver does this and is started in the background when it is not running. `error` codes: `notFound`, `inUse` (still recording, saving or busy), `openInEditor` (the person has the project open; nothing was changed), `noSpeech`, `unreachable` (FrameEver did not start or answer), `failed`.";

fn build() -> Guide {
    Guide {
        schema_version: GUIDE_SCHEMA_VERSION,
        binary: env!("CARGO_PKG_NAME"),
        version: env!("CARGO_PKG_VERSION"),
        description: "FrameEver screen recording, driven from the command line. Add --json to any command \
                      for machine-readable output.",
        content_protection: crate::content_protection::is_on(),
        output_convention: OutputConvention {
            json_flag: "--json (global) or a command's --format json",
            stdout: "Authoritative result. JSON when --json/--format json is set.",
            stderr: "Human-readable logs and the final `error: <message>` line on failure.",
            errors: "Failures exit non-zero. In JSON mode a final object/event carries an \"error\" \
                     string field. clap usage/parse errors exit 2.",
            streaming: "record, export, compress, update, captions create, project auto-zoom|add and recordings rename|delete|import emit newline-delimited JSON (NDJSON) events on stdout.",
        },
        env: vec![
            EnvVar {
                name: "FRAMEEVER_NO_MODIFY_PATH",
                required: false,
                used_by: "desktop install-cli",
                description: "Set to skip editing shell profiles / user PATH during install.",
            },
            EnvVar {
                name: "FRAMEEVER_AGENT_HOME",
                required: false,
                used_by: "agents install, agents remove, agents list",
                description: "Folder to use in place of the home folder when finding the skills folders.",
            },
        ],
        exit_codes: vec![
            ExitCode {
                code: 0,
                meaning: "Success, or a diagnostic/report ran (inspect `ok`/`valid`/`captureReady`).",
            },
            ExitCode {
                code: 1,
                meaning: "Runtime failure. See the JSON `error` field or the stderr `error:` line. An `error` with code `stillFinishing` means a Windows Studio recording was still being written 120 s after its stop limit; nothing was discarded and `frameever export <path.ever>` recovers it.",
            },
            ExitCode {
                code: 2,
                meaning: "Usage / argument parse error (from clap).",
            },
            ExitCode {
                code: 3,
                meaning: "Recording refused or stopped early because its drive is almost full. A `stopped` event with reason `lowStorage` before the error means everything captured was saved and the project is complete.",
            },
            ExitCode {
                code: 4,
                meaning: "Studio recording stopped early because capture failed (for example the encoder stopped). A `stopped` event with reason `captureFailed` before the error means what was captured until then was recovered and the project is complete.",
            },
        ],
        commands: vec![
            cmd(
                "doctor",
                "Environment + capture-readiness diagnostics. Exits 0 even when checks fail; branch on `ok`/`captureReady`.",
                OutputMode::SingleJson,
                &[],
            ),
            cmd(
                "targets",
                "List screens/windows/cameras/mics. `id` (screen/window), `deviceId` (camera) and `name` (mic) feed back into record/screenshot. Window titles are left out while contentProtection is true; `--title <text>` lists only the windows whose title contains that text, with their titles. A window with `minimized: true` has no `bounds`; recording or capturing it opens it again behind the other windows.",
                OutputMode::SingleJson,
                &[],
            ),
            CommandDoc {
                requires_duration: false,
                notes: Some(
                    "The `started` then `stopped` sequence applies to the foreground run. With `--detach` the stream emits only `started` (or `error`) and returns immediately with recordingId+pid; the `stopped` event is delivered by `frameever record stop`. Low disk space: start is refused (exit 3) at 512 MB free or less; `storage` (status low/ok, availableBytes, recordingBytes, reservedBytes) reports when free space runs low; before saving would no longer fit the recording stops by itself, saves, emits `stopped` with reason `lowStorage`, then `error` with code `lowStorage`, and exits 3. Detached sessions show `storageLow` and `stopReason` in `record status`. When a Studio capture fails part way, the recording recovers what was captured, emits `stopped` with reason `captureFailed`, then `error` with code `captureFailed`, and exits 4. Windows Studio: when tracks are still being written at the stop limit, the recording waits up to 120 s for them; past that it emits `error` with code `stillFinishing` and exits 1, and nothing is discarded (`frameever export <path.ever>` recovers it). A --window recording shows that window alone, so it can sit behind other windows and does not need focus; `--window-style client` on Windows removes the system title bar and borders while keeping the window isolated. With a camera this requires Studio. `--window-style screen` records its place on the screen instead, and so does --mode instant with --camera. On Windows, --system-audio follows the saved App sound only setting, off by default. All system sound is included when it is off. Use `--window-audio app` for the program and its child processes or `--window-audio all` for all system sound. App capture fails if isolation is unavailable. When present, `appAudio` summarizes input since start (noSamples, silent or signal). The stopped event may include `screenFrames` with lostInCapture, lostBeforeEncoder and lostInEncoder. Missing fields mean unknown. The picture keeps its starting size: a resized window is fitted into it with black bars. A minimized window draws nothing, so its picture stands still; `record status` then shows `windowMinimized`. --quality is for Studio; --max-resolution, --click-highlight and --show-input are for --mode instant.",
                ),
                ..cmd(
                    "record start",
                    "Start a recording of a --screen, one --area of it, a --window, a --camera or --audio. Foreground emits `started` then `stopped` (success requires recordingMetaExists:true); see notes for `--detach` and low disk space.",
                    OutputMode::Ndjson,
                    &["started", "storage", "stopped", "error"],
                )
            },
            cmd(
                "record stop",
                "Finalize a detached recording by recordingId (or --path). Waits up to `--timeout` seconds before ending the recording process. Without `--timeout` it waits 180 s (past the recording's own 120 s finish wait), and up to 600 s from the stop while the session status is `saving` (stopped and writing its files). Exits 3 after `stopped` with reason `lowStorage` when the recording stopped itself for low disk space, or 4 after reason `captureFailed`; exits 1 with `error` code `stillFinishing` when a Windows Studio recording was still being written (`frameever export <path.ever>` recovers it).",
                OutputMode::Ndjson,
                &["stopped", "error"],
            ),
            cmd(
                "record pause|resume",
                "Pause a detached recording, or continue it, by recordingId (or --path; neither is needed while one recording runs). Returns once the recorder has switched. The paused time is not in the recording and does not count towards --duration. `record stop` works while paused.",
                OutputMode::Ndjson,
                &["paused", "resumed", "error"],
            ),
            cmd(
                "record mark",
                "Add a chapter mark at this moment to a detached Studio recording (--name names it). Marks show on the editor's timeline and as `chapterMarks` in `project inspect`.",
                OutputMode::Ndjson,
                &["marked", "error"],
            ),
            cmd(
                "record discard",
                "End a detached recording and move it to the Recycle Bin instead of keeping it. Automations do not run.",
                OutputMode::Ndjson,
                &["discarded", "error"],
            ),
            cmd(
                "record status",
                "List detached recording sessions with their status: recording, paused, saving (stopped and writing its files), stopped or error. A recording of a window alone carries `window` (its id), and `windowMinimized: true` while that window is minimized and its picture stands still. Windows app audio reports `appAudio` since start. Completed Studio sessions can include `screenFrames`.",
                OutputMode::SingleJson,
                &[],
            ),
            CommandDoc {
                notes: Some(
                    "EXCEPTION: export NDJSON uses PascalCase `type` tags and snake_case fields \
                     (rendered_count, total_frames) for desktop compatibility. --format selects the \
                     CONTAINER (mp4/gif/mov), NOT output mode; use --json for machine-readable output. --tracks screen,camera,microphone,system-audio (or all) writes the recorded tracks as separate files that follow the edit into the --output folder; Completed.path is that folder.",
                ),
                ..cmd(
                    "export",
                    "Render a .ever project to a video file. A screenshot project is written with its annotations to the .png file given with --output.",
                    OutputMode::Ndjson,
                    &["Progress", "Completed", "Error"],
                )
            },
            cmd(
                "export-preview",
                "Render one frame of the export at --frame-time with --settings-json, to check how an export will look.",
                OutputMode::SingleJson,
                &[],
            ),
            cmd(
                "compress",
                "Make a smaller HEVC copy of each Instant recording given, beside its original, as the library's Compress does. --keep-only-compressed removes the original afterwards. JSON streams progress, then compressed {project, savedBytes, savedPercent, keptOriginal}, skipped {project, reason} or failed {project, error} per recording, and a last error when any failed.",
                OutputMode::Ndjson,
                &["progress", "compressed", "skipped", "failed", "error"],
            ),
            cmd(
                "screenshot",
                "Capture a still of a screen/window, or with --area of one part of a screen. JSON emits {path,width,height}.",
                OutputMode::SingleJson,
                &[],
            ),
            cmd(
                "open",
                "Open a .ever recording, a screenshot project or a video file on the person's screen, in FrameEver or their video player. JSON emits {requested, path} once the request is handed over. `--settings <page>` opens a page of the settings instead.",
                OutputMode::SingleJson,
                &[],
            ),
            CommandDoc {
                notes: Some(
                    "Nobody has to click anything. FrameEver is started in the background when it is not running. It downloads and verifies the signed release from GitHub, installs it, closes and opens again. The command ends at `installing`, because the installer replaces this command too: do not run `frameever` for about a minute, then compare `frameever version` with `version` from the event. `error` codes: `busy` (a recording, export, import or transcription is running; nothing was interrupted, run it again afterwards), `unsaved` (an open editor could not save), `unreachable` (FrameEver did not start or answer), `failed` (no network, or the download or install failed). `--check` ends at `available` or `upToDate` and does not install.",
                ),
                ..cmd(
                    "update",
                    "Update FrameEver to the newest release from start to finish. Ends with `installing` {currentVersion, version} or `upToDate` {currentVersion}.",
                    OutputMode::Ndjson,
                    &[
                        "downloading",
                        "available",
                        "upToDate",
                        "installing",
                        "error",
                    ],
                )
            },
            cmd(
                "agents install",
                "Install the FrameEver skill into a skills folder: --target <agents|claude|antigravity|agent id> or --folder <path>. --dry-run previews; --yes skips the prompt.",
                OutputMode::SingleJson,
                &[],
            ),
            cmd(
                "agents remove",
                "Remove the FrameEver skill from one folder (--target or --folder), or from every folder when both are left out.",
                OutputMode::SingleJson,
                &[],
            ),
            cmd(
                "agents list",
                "List the skills folders and the agents, with which agent finds the skill through which folder.",
                OutputMode::SingleJson,
                &[],
            ),
            cmd(
                "recordings list",
                "List the recordings in the desktop library (or --dir), newest first, with name, path, recordingType, outputPath and createdAt (Unix seconds). --screenshots lists the screenshot projects with name, path and createdAt.",
                OutputMode::SingleJson,
                &[],
            ),
            CommandDoc {
                notes: Some(APP_JOB_NOTE),
                ..cmd(
                    "recordings rename",
                    "Rename a recording. `done` carries its path, which changes for a video file.",
                    OutputMode::Ndjson,
                    &["done", "error"],
                )
            },
            CommandDoc {
                notes: Some(APP_JOB_NOTE),
                ..cmd(
                    "recordings delete",
                    "Move a recording to the Recycle Bin, where the person can restore it. Windows only.",
                    OutputMode::Ndjson,
                    &["done", "error"],
                )
            },
            CommandDoc {
                notes: Some(APP_JOB_NOTE),
                ..cmd(
                    "recordings import",
                    "Copy a video, audio or image file into the library as a project that can be edited. `done` carries the project's path.",
                    OutputMode::Ndjson,
                    &["progress", "done", "error"],
                )
            },
            CommandDoc {
                notes: Some(APP_JOB_NOTE),
                ..cmd(
                    "project auto-zoom",
                    "Zoom in on the clicks recorded in a Studio project, replacing its zooms, as Generate does in the editor. A project that was never opened in the editor has no zooms until this runs. `done` carries path and `zooms`; 0 means there were no usable clicks and nothing changed.",
                    OutputMode::Ndjson,
                    &["done", "error"],
                )
            },
            CommandDoc {
                notes: Some(APP_JOB_NOTE),
                ..cmd(
                    "captions create",
                    "Transcribe a Studio project on this computer and turn its captions on, replacing the generated ones it had. `done` carries path and the number of captions, never their text. A missing caption model is downloaded first (466 MB to 2.4 GB), which `progress` reports as `downloadingModel`.",
                    OutputMode::Ndjson,
                    &["progress", "done", "error"],
                )
            },
            cmd(
                "captions export",
                "Write a project's captions to the .srt or .vtt file given with --output, timed to the edit. Returns {path, captions}, never the text.",
                OutputMode::SingleJson,
                &[],
            ),
            cmd(
                "presets list",
                "List the editor presets saved in FrameEver: name and default.",
                OutputMode::SingleJson,
                &[],
            ),
            cmd(
                "presets save",
                "Save the look of a project (background, camera, pointer, sound, caption style; not the edit) as a preset with --name. --replace overwrites one of the same name.",
                OutputMode::SingleJson,
                &[],
            ),
            cmd(
                "presets rename|delete",
                "Rename or delete a preset by name.",
                OutputMode::SingleJson,
                &[],
            ),
            cmd(
                "presets default",
                "Choose the preset new recordings start with, or --none.",
                OutputMode::SingleJson,
                &[],
            ),
            cmd(
                "settings list",
                "List FrameEver's settings: name, value, default, accepts and does. Settings that only the person changes, such as content protection, are not listed.",
                OutputMode::SingleJson,
                &[],
            ),
            cmd(
                "settings get|set|reset",
                "Read one setting, change it, or put it back to its default. Returns the setting as `settings list` does. An invalid value changes nothing.",
                OutputMode::SingleJson,
                &[],
            ),
            CommandDoc {
                notes: Some(APP_JOB_NOTE),
                ..cmd(
                    "project add",
                    "Copy a file into a Studio project and use it: --music or --library-music on a new audio track, --image over the video, --background around the recording, --camera-picture in place of the camera. --start and --end are seconds of the edited video.",
                    OutputMode::Ndjson,
                    &["done", "error"],
                )
            },
            cmd(
                "project inspect",
                "Print project metadata + editor config. `clips` lists each recorded clip with its durationSecs; `durationSecs` is the length after the edit; `chapterMarks` lists the marks as recordedAt (seconds of the recording, clips one after another) and name. `meta` is RecordingMeta (snake_case passthrough). The input record is never returned; typed text and caption text only when contentProtection is false.",
                OutputMode::SingleJson,
                &[],
            ),
            cmd(
                "project validate",
                "Verify a project's metadata + media files exist. Exits non-zero when invalid.",
                OutputMode::AlwaysJson,
                &[],
            ),
            CommandDoc {
                notes: Some(
                    "While contentProtection is true, keyboard and caption segments are returned without their text. `set` and `patch` keep the text of segments whose id the project already has. `patch --patch-json` is a JSON merge patch: objects merge, arrays and values replace, null resets a field. To trim or cut, patch `timeline.segments` with one entry per kept piece: {recordingSegment: clip index, start, end, timescale: 1}, in seconds of that clip. `set` and `patch` fail while the project is open in the editor.",
                ),
                ..cmd(
                    "project config get|set|patch",
                    "Read a project's editor configuration (project-config.json), replace all of it, or change only some fields.",
                    OutputMode::SingleJson,
                    &[],
                )
            },
            cmd(
                "project apply-preset",
                "Apply a preset saved in FrameEver to a project by --name. The edit, captions and clips stay.",
                OutputMode::SingleJson,
                &[],
            ),
            cmd(
                "version",
                "CLI version + execution context (distribution, bundled binaries).",
                OutputMode::SingleJson,
                &[],
            ),
            cmd(
                "desktop status|install-cli|uninstall-cli",
                "Inspect or manage the `frameever` shim on PATH.",
                OutputMode::SingleJson,
                &[],
            ),
            cmd(
                "automations list",
                "List the automation rules configured in FrameEver (Settings > Automations) that the CLI honors after screenshot/record.",
                OutputMode::SingleJson,
                &[],
            ),
            cmd(
                "guide",
                "Print this capability manifest: commands, output shapes, exit codes and environment variables. With a topic (record, edit, look, captions, export, settings), print how to do that kind of task instead.",
                OutputMode::SingleJson,
                &[],
            ),
            cmd(
                "completions",
                "Print a shell completion script for bash/zsh/fish/powershell.",
                OutputMode::TextOnly,
                &[],
            ),
        ],
        notes: vec![
            "contentProtection is the person's choice in Settings > Advanced > AI agent skill, on by default. While it is true, results leave out caption text, typed text and window titles.",
            "Wrapper JSON keys are camelCase. Shapes the desktop app also uses (RecordingMeta, \
             ProjectConfiguration, export NDJSON) preserve their original field casing.",
            "`frameever completions <shell>` prints a shell completion script.",
            "Recording without --duration requires either --detach or an interactive terminal.",
            "Automations authored in FrameEver run automatically after `frameever screenshot`, `frameever record` \
             finishes. Clipboard/OCR/notification/editor actions are desktop-only and \
             are skipped on the CLI. List them with `frameever automations list`.",
        ],
    }
}

pub fn run(format: OutputFormat) -> Result<(), String> {
    let guide = build();
    match format {
        OutputFormat::Json => write_json(&guide),
        OutputFormat::Text => {
            println!(
                "{} {} — agent capability manifest",
                guide.binary, guide.version
            );
            println!("\n{}", guide.description);
            println!("\nOutput: {}", guide.output_convention.stdout);
            println!("Errors: {}", guide.output_convention.errors);
            println!("\nEnvironment:");
            for env in &guide.env {
                let req = if env.required { "required" } else { "optional" };
                println!(
                    "  {} ({req}, {}): {}",
                    env.name, env.used_by, env.description
                );
            }
            println!("\nCommands:");
            for command in &guide.commands {
                println!("  {} — {}", command.command, command.summary);
            }
            println!("\nRun `frameever guide --json` for the full machine-readable manifest.");
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use clap::ValueEnum;
    use serde_json::Value;

    use super::*;

    fn kept(asked: &Value, saved: &Value) -> bool {
        match (asked, saved) {
            (Value::Object(asked), Value::Object(saved)) => asked
                .iter()
                .all(|(key, value)| saved.get(key).is_some_and(|saved| kept(value, saved))),
            (Value::Array(asked), Value::Array(saved)) => {
                asked.len() == saved.len()
                    && asked
                        .iter()
                        .zip(saved)
                        .all(|(asked, saved)| kept(asked, saved))
            }
            (Value::Number(asked), Value::Number(saved)) => {
                (asked.as_f64().unwrap() - saved.as_f64().unwrap()).abs() < 1e-4
            }
            (asked, saved) => asked == saved,
        }
    }

    #[test]
    fn every_patch_in_the_topics_is_one_the_project_keeps() {
        let mut checked = 0;
        for topic in Topic::value_variants() {
            let text = topic.text().replace("\r\n", "\n");
            for block in text.split("```json\n").skip(1) {
                let json = block.split("```").next().unwrap();
                let patch: Value = serde_json::from_str(json)
                    .unwrap_or_else(|error| panic!("{topic:?}: {error}\n{json}"));
                let mut config =
                    serde_json::to_value(frameever_project::ProjectConfiguration::default())
                        .unwrap();
                crate::project::fill_missing_parts(&mut config, &patch, Vec::new);
                crate::project::merge_patch(&mut config, patch.clone());
                let read: frameever_project::ProjectConfiguration = serde_json::from_value(config)
                    .unwrap_or_else(|error| panic!("{topic:?}: {error}\n{json}"));
                let saved = serde_json::to_value(read).unwrap();
                assert!(kept(&patch, &saved), "{topic:?} loses part of {json}");
                checked += 1;
            }
        }
        assert!(checked >= 15, "checked only {checked} patches");
    }

    #[test]
    fn the_skill_names_every_topic_and_stays_short() {
        let skill = include_str!("../skill/frameever/SKILL.md");
        for topic in Topic::value_variants() {
            let name = topic.to_possible_value().unwrap();
            assert!(skill.contains(&format!("`frameever guide {} --json`", name.get_name())));
        }
        assert!(skill.len() < 3000, "{} bytes", skill.len());
    }
}
