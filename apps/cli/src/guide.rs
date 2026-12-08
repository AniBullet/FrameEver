use serde::Serialize;

use crate::{OutputFormat, write_json};

const GUIDE_SCHEMA_VERSION: u32 = 3;

/// Machine-readable capability + schema manifest. `frameever guide --json` is the single document an agent
/// can fetch to learn the output convention, env vars, exit codes, and the per-command output shape
/// without reverse-engineering each command by running it. `schemaVersion` versions this contract.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Guide {
    schema_version: u32,
    binary: &'static str,
    version: &'static str,
    description: &'static str,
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
    /// A single JSON object on stdout when `--json`/`--format json` is set.
    SingleJson,
    /// Newline-delimited JSON events streamed to stdout.
    Ndjson,
    /// Always emits a single JSON object (no text mode).
    AlwaysJson,
    /// Human text only; no JSON form.
    TextOnly,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CommandDoc {
    command: &'static str,
    summary: &'static str,
    output_mode: OutputMode,
    /// For NDJSON streams: the set of `type` tag values emitted.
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

fn build() -> Guide {
    Guide {
        schema_version: GUIDE_SCHEMA_VERSION,
        binary: env!("CARGO_PKG_NAME"),
        version: env!("CARGO_PKG_VERSION"),
        description: "FrameEver screen recording, driven from the command line. Add --json to any command \
                      for machine-readable output.",
        output_convention: OutputConvention {
            json_flag: "--json (global) or a command's --format json",
            stdout: "Authoritative result. JSON when --json/--format json is set.",
            stderr: "Human-readable logs and the final `error: <message>` line on failure.",
            errors: "Failures exit non-zero. In JSON mode a final object/event carries an \"error\" \
                     string field. clap usage/parse errors exit 2.",
            streaming: "record and export emit newline-delimited JSON (NDJSON) events on stdout.",
        },
        env: vec![EnvVar {
            name: "FRAMEEVER_NO_MODIFY_PATH",
            required: false,
            used_by: "desktop install-cli",
            description: "Set to skip editing shell profiles / user PATH during install.",
        }],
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
                "List screens/windows/cameras/mics. `id` (screen/window), `deviceId` (camera) and `name` (mic) feed back into record/screenshot.",
                OutputMode::SingleJson,
                &[],
            ),
            CommandDoc {
                requires_duration: false,
                notes: Some(
                    "The `started` then `stopped` sequence applies to the foreground run. With `--detach` the stream emits only `started` (or `error`) and returns immediately with recordingId+pid; the `stopped` event is delivered by `frameever record stop`. Low disk space: start is refused (exit 3) at 512 MB free or less; `storage` (status low/ok, availableBytes, recordingBytes, reservedBytes) reports when free space runs low; before saving would no longer fit the recording stops by itself, saves, emits `stopped` with reason `lowStorage`, then `error` with code `lowStorage`, and exits 3. Detached sessions show `storageLow` and `stopReason` in `record status`. When a Studio capture fails part way, the recording recovers what was captured, emits `stopped` with reason `captureFailed`, then `error` with code `captureFailed`, and exits 4. Windows Studio: when tracks are still being written at the stop limit, the recording waits up to 120 s for them; past that it emits `error` with code `stillFinishing` and exits 1, and nothing is discarded (`frameever export <path.ever>` recovers it).",
                ),
                ..cmd(
                    "record start",
                    "Start a recording. Foreground emits `started` then `stopped` (success requires recordingMetaExists:true); see notes for `--detach` and low disk space.",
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
                "record status",
                "List detached recording sessions with their status: recording, saving (stopped and writing its files), stopped or error.",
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
                    "Render a .ever project to a video file.",
                    OutputMode::Ndjson,
                    &["Progress", "Completed", "Error"],
                )
            },
            cmd(
                "compress",
                "Make a smaller HEVC copy of each Instant recording given, beside its original, as the library's Compress does. --keep-only-compressed removes the original afterwards. JSON streams progress, then compressed {project, savedBytes, savedPercent, keptOriginal} or skipped {project, reason} per recording.",
                OutputMode::Ndjson,
                &["progress", "compressed", "skipped"],
            ),
            cmd(
                "screenshot",
                "Capture a still of a screen/window. JSON emits {path,width,height}.",
                OutputMode::SingleJson,
                &[],
            ),
            cmd(
                "update",
                "Ask the desktop app to check GitHub Releases for a signed update and install it.",
                OutputMode::SingleJson,
                &[],
            ),
            cmd(
                "mcp serve",
                "Run the local stdio MCP server. Tools return only paths, ids, status and device names. Stdout is reserved for protocol traffic.",
                OutputMode::TextOnly,
                &[],
            ),
            cmd(
                "agents install",
                "Preview and install the FrameEver skill, the local MCP configuration, or both for one explicit agent target.",
                OutputMode::SingleJson,
                &[],
            ),
            cmd(
                "recordings list",
                "List .ever recordings in the desktop library (or --dir).",
                OutputMode::SingleJson,
                &[],
            ),
            cmd(
                "project inspect",
                "Print project metadata + editor config. `meta` is RecordingMeta (snake_case passthrough). The input record and typed text are never returned.",
                OutputMode::SingleJson,
                &[],
            ),
            cmd(
                "project validate",
                "Verify a project's metadata + media files exist. Exits non-zero when invalid.",
                OutputMode::AlwaysJson,
                &[],
            ),
            cmd(
                "project config get|set",
                "Read/replace a project's editor configuration (project-config.json). Keyboard segments are returned without their typed text; `set` keeps the text of segments whose id the project already has.",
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
                "completions",
                "Print a shell completion script for bash/zsh/fish/powershell.",
                OutputMode::TextOnly,
                &[],
            ),
        ],
        notes: vec![
            "Wrapper JSON keys are camelCase. Shapes shared with the desktop (RecordingMeta, \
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
