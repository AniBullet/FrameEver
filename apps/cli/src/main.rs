mod agents;
mod app;
mod area;
mod automation;
mod captions;
mod compress;
mod content_protection;
mod detached;
mod doctor;
mod export;
mod file_identity;
mod guide;
mod open;
mod presets;
mod project;
mod record;
mod recordings;
mod screenshot;
mod selftest;
mod session;
mod settings;
mod targets;
mod update;

use std::{
    io::{IsTerminal, Write, stderr, stdout},
    path::PathBuf,
};

use clap::{Args, CommandFactory, Parser, Subcommand, ValueEnum};
use export::{Export, ExportPreview};
use record::RecordStart;
use serde::Serialize;
use tracing_subscriber::{filter::LevelFilter, layer::SubscriberExt, util::SubscriberInitExt};

const TOKIO_WORKER_THREAD_STACK_SIZE: usize = 16 * 1024 * 1024;
const ANSI_RESET: &str = "\x1b[0m";
const ANSI_BOLD: &str = "\x1b[1m";
const ANSI_BLUE: &str = "\x1b[38;2;71;133;255m";
const ANSI_SOFT_BLUE: &str = "\x1b[38;2;173;201;255m";
const ANSI_WHITE: &str = "\x1b[38;2;255;255;255m";
const ANSI_MUTED: &str = "\x1b[38;2;118;128;145m";

const WELCOME_LINES: &[&[(&str, &str)]] = &[
    &[(ANSI_BLUE, "      ██████████")],
    &[
        (ANSI_BLUE, "    ███"),
        (ANSI_SOFT_BLUE, "████████"),
        (ANSI_BLUE, "███"),
    ],
    &[
        (ANSI_BLUE, "  ███"),
        (ANSI_SOFT_BLUE, "██"),
        (ANSI_WHITE, "████████"),
        (ANSI_SOFT_BLUE, "██"),
        (ANSI_BLUE, "███"),
    ],
    &[
        (ANSI_BLUE, "  ██"),
        (ANSI_SOFT_BLUE, "██"),
        (ANSI_WHITE, "██████████"),
        (ANSI_SOFT_BLUE, "██"),
        (ANSI_BLUE, "██"),
    ],
    &[
        (ANSI_BLUE, "  ██"),
        (ANSI_SOFT_BLUE, "█"),
        (ANSI_WHITE, "████████████"),
        (ANSI_SOFT_BLUE, "█"),
        (ANSI_BLUE, "██"),
        (ANSI_BOLD, "   FrameEver"),
    ],
    &[
        (ANSI_BLUE, "  ██"),
        (ANSI_SOFT_BLUE, "██"),
        (ANSI_WHITE, "██████████"),
        (ANSI_SOFT_BLUE, "██"),
        (ANSI_BLUE, "██"),
    ],
    &[
        (ANSI_BLUE, "  ███"),
        (ANSI_SOFT_BLUE, "██"),
        (ANSI_WHITE, "████████"),
        (ANSI_SOFT_BLUE, "██"),
        (ANSI_BLUE, "███"),
    ],
    &[
        (ANSI_BLUE, "    ███"),
        (ANSI_SOFT_BLUE, "████████"),
        (ANSI_BLUE, "███"),
    ],
    &[(ANSI_BLUE, "      ██████████")],
    &[],
    &[(
        ANSI_BOLD,
        "  Record and edit screen recordings from the command line.",
    )],
    &[],
    &[(ANSI_BLUE, "  frameever record start --screen <id> --detach")],
    &[(
        ANSI_MUTED,
        "  frameever targets     frameever doctor     frameever guide --json     frameever --help",
    )],
];

/// Long-form help epilogue. Agents read `frameever --help` before doing anything, so the conventions they
/// need to drive the CLI correctly (JSON on stdout, env vars, the canonical workflow) live here.
const AGENT_HELP: &str = "\
OUTPUT
  Pass --json (global) for machine-readable JSON on stdout; stderr stays human-readable.
  stdout is the authoritative result. On failure the process exits non-zero and, in --json
  mode, prints a final object/event containing an \"error\" field. Streaming commands (record,
  export) emit newline-delimited JSON (NDJSON) events. Run `frameever guide --json` for the full
  machine-readable capability + schema manifest.

ENVIRONMENT
  FRAMEEVER_NO_MODIFY_PATH
                      Set to skip editing shell profiles during `frameever desktop install-cli`.

TYPICAL AGENT WORKFLOW
  frameever doctor --json                          # verify permissions & capture readiness
  frameever targets --json                         # discover screens/windows/cameras/mics
  frameever record start --screen <id> --json --detach  # start in background -> {recordingId, pid, path}
  frameever record stop --id <recordingId> --json  # finalize the .ever recording
  frameever project validate <path.ever> --json     # confirm the recording is complete
  frameever export <path.ever> --output out.mp4 --json";

#[derive(Parser)]
#[command(
    name = "frameever",
    version,
    about = "FrameEver screen recording from the command line",
    long_about = "FrameEver screen recording from the command line.\n\nDesigned to be driven by automation and AI agents: add --json to any command for \
machine-readable output. See the sections below for the JSON convention, environment variables, and \
the canonical record -> export workflow.",
    after_help = AGENT_HELP,
    after_long_help = AGENT_HELP
)]
struct Cli {
    #[arg(long, value_enum, global = true, default_value_t = CliLogLevel::Warn)]
    log_level: CliLogLevel,
    /// Emit machine-readable JSON to stdout (overrides each command's --format)
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
enum CliLogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

impl CliLogLevel {
    fn level_filter(self) -> LevelFilter {
        match self {
            Self::Trace => LevelFilter::TRACE,
            Self::Debug => LevelFilter::DEBUG,
            Self::Info => LevelFilter::INFO,
            Self::Warn => LevelFilter::WARN,
            Self::Error => LevelFilter::ERROR,
        }
    }
}

#[derive(Subcommand)]
enum Commands {
    /// Export a '.ever' project to a video file
    Export(Export),
    #[command(about = "Create captions for a Studio recording, or save them as a subtitle file")]
    Captions(captions::CaptionsArgs),
    #[command(about = "List, save, rename, delete or choose the editor presets")]
    Presets(PresetsArgs),
    #[command(about = "Read or change FrameEver's settings")]
    Settings(settings::SettingsArgs),
    /// Render an export preview frame
    ExportPreview(ExportPreview),
    /// Inspect or validate a '.ever' project
    Project(ProjectArgs),
    #[command(
        about = "Make a smaller HEVC copy of Instant recordings, as the library's Compress does"
    )]
    Compress(compress::Compress),
    /// Start a recording or list available capture targets and devices
    Record(RecordArgs),
    /// Capture a still screenshot of a screen or window
    Screenshot(screenshot::Screenshot),
    /// List recordings discovered in the desktop library (or a custom directory)
    Recordings(RecordingsArgs),
    #[command(about = "Open a recording in FrameEver for the person to look at or edit")]
    Open(open::Open),
    #[command(
        about = "Update FrameEver: check, download, verify and install, then restart the app"
    )]
    Update(update::Update),
    /// Install or remove the FrameEver skill for an AI agent
    Agents(agents::AgentsArgs),
    /// List available capture targets and devices
    Targets(TargetsArgs),
    /// Report CLI environment and capture-readiness diagnostics
    Doctor(FormatArgs),
    /// Run end-to-end diagnostics that verify FrameEver works on this machine
    Selftest(selftest::SelftestArgs),
    /// Print CLI version and execution context
    Version(FormatArgs),
    /// Inspect or manage the `frameever` command on your PATH
    Desktop(DesktopArgs),
    #[command(about = "Print how to do one kind of task, or the whole contract for scripts")]
    Guide(GuideArgs),
    /// List the automation rules from FrameEver Settings
    Automations(AutomationsArgs),
    /// Generate shell completion scripts
    Completions(CompletionsArgs),
}

impl Commands {
    fn exit_after_success(&self) -> bool {
        // Selftest runs an export, so it shares export's teardown-crash
        // avoidance on Windows.
        matches!(
            self,
            Self::Export(_) | Self::ExportPreview(_) | Self::Selftest(_)
        )
    }
}

impl Cli {
    fn exit_after_success(&self) -> bool {
        self.command
            .as_ref()
            .is_some_and(Commands::exit_after_success)
    }
}

#[derive(Args)]
#[command(args_conflicts_with_subcommands = true)]
struct RecordArgs {
    #[command(subcommand)]
    command: Option<RecordCommands>,

    #[command(flatten)]
    args: RecordStart,
}

#[derive(Subcommand)]
enum RecordCommands {
    /// Start a recording (use --detach to run in the background and stop later)
    Start(RecordStart),
    /// Stop a detached recording started with `frameever record start --detach`
    Stop(record::RecordStopArgs),
    #[command(about = "End a detached recording and move it to the Recycle Bin")]
    Discard(record::RecordStopArgs),
    #[command(about = "Add a chapter mark to a detached Studio recording at this moment")]
    Mark(record::RecordMarkArgs),
    #[command(about = "Pause a detached recording")]
    Pause(record::RecordPauseArgs),
    #[command(about = "Continue a paused recording")]
    Resume(record::RecordPauseArgs),
    /// List active and recent detached recording sessions
    Status(FormatArgs),
    /// Internal: background worker for detached recordings (do not call directly)
    #[command(name = "__session-run", hide = true)]
    SessionRun(record::SessionRunArgs),
    /// List screens available for capturing
    Screens(FormatArgs),
    /// List windows available for capturing
    Windows(WindowArgs),
    /// List cameras available for capturing
    Cameras(FormatArgs),
    /// List microphones available for capturing
    Mics(FormatArgs),
}

#[derive(Args)]
#[command(args_conflicts_with_subcommands = true)]
struct TargetsArgs {
    #[command(subcommand)]
    command: Option<TargetCommands>,
    #[arg(long, value_name = "TEXT", help = targets::TITLE_HELP)]
    title: Option<String>,
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}

#[derive(Subcommand)]
enum TargetCommands {
    /// List screens available for capturing
    Screens(FormatArgs),
    /// List windows available for capturing
    Windows(WindowArgs),
    /// List cameras available for capturing
    Cameras(FormatArgs),
    /// List microphones available for capturing
    Mics(FormatArgs),
}

#[derive(Args)]
struct WindowArgs {
    #[arg(long, value_name = "TEXT", help = targets::TITLE_HELP)]
    title: Option<String>,
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}

#[derive(Args)]
struct PresetsArgs {
    #[command(subcommand)]
    command: PresetsCommands,
}

#[derive(Subcommand)]
enum PresetsCommands {
    #[command(about = "List the saved presets by name")]
    List(FormatArgs),
    #[command(about = "Save the look of a project as a preset")]
    Save(presets::SavePreset),
    #[command(about = "Rename a preset")]
    Rename(presets::RenamePreset),
    #[command(about = "Delete a preset")]
    Delete(presets::NamedPreset),
    #[command(about = "Choose the preset new recordings start with")]
    Default(presets::DefaultPreset),
}

#[derive(Args)]
struct GuideArgs {
    #[arg(
        value_enum,
        help = "The kind of task; leave it out for the whole contract"
    )]
    topic: Option<guide::Topic>,
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}

#[derive(Args)]
struct FormatArgs {
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum OutputFormat {
    Text,
    Json,
}

#[derive(Args)]
struct ProjectArgs {
    #[command(subcommand)]
    command: ProjectCommands,
}

#[derive(Subcommand)]
enum ProjectCommands {
    /// Print project metadata and editor configuration
    Inspect(ProjectTarget),
    /// Verify a project's metadata and expected media files exist
    Validate(ProjectTarget),
    /// Read or write a project's editor configuration (project-config.json)
    Config(ProjectConfigArgs),
    #[command(about = "Apply an editor preset saved in FrameEver to a project")]
    ApplyPreset(presets::ApplyPreset),
    #[command(about = "Zoom in on the recorded clicks, replacing the project's zooms")]
    AutoZoom(app::AutoZoom),
    #[command(about = "Add music, a picture, a background picture or a camera picture")]
    Add(app::AddMedia),
}

#[derive(Args)]
struct ProjectTarget {
    project_path: PathBuf,
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}

#[derive(Args)]
struct ProjectConfigArgs {
    #[command(subcommand)]
    command: ProjectConfigCommands,
}

#[derive(Subcommand)]
enum ProjectConfigCommands {
    /// Print the project's editor configuration as JSON
    Get(ProjectTarget),
    /// Replace the project's editor configuration from a full JSON document
    Set(ProjectConfigSet),
    #[command(about = "Change only the given fields of the project's editor configuration")]
    Patch(ProjectConfigPatch),
}

#[derive(Args)]
struct ProjectConfigPatch {
    project_path: PathBuf,
    #[arg(
        long,
        help = "JSON object with the fields to change, as a merge patch: objects merge, arrays and values replace, null resets a field"
    )]
    patch_json: String,
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}

#[derive(Args)]
struct ProjectConfigSet {
    project_path: PathBuf,
    /// Full ProjectConfiguration as a JSON string (camelCase keys); omitted fields reset to defaults
    #[arg(long)]
    settings_json: String,
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}

#[derive(Args)]
struct RecordingsArgs {
    #[command(subcommand)]
    command: RecordingsCommands,
}

#[derive(Subcommand)]
enum RecordingsCommands {
    /// List '.ever' recordings discovered on disk
    List(RecordingsListArgs),
    #[command(about = "Rename a recording")]
    Rename(app::Rename),
    #[command(about = "Move a recording to the Recycle Bin")]
    Delete(app::Delete),
    #[command(about = "Import a video, audio or image file into the library as a project")]
    Import(app::Import),
}

#[derive(Args)]
struct RecordingsListArgs {
    /// Directory to scan (defaults to every recordings folder the desktop app scans)
    #[arg(long)]
    dir: Option<PathBuf>,
    #[arg(long, help = "List the screenshots instead of the recordings")]
    screenshots: bool,
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}

#[derive(Args)]
struct DesktopArgs {
    #[command(subcommand)]
    command: DesktopCommands,
}

#[derive(Subcommand)]
enum DesktopCommands {
    /// Show whether the `frameever` command is installed and on PATH
    Status(FormatArgs),
    /// Install the `frameever` command onto your PATH
    InstallCli(FormatArgs),
    /// Remove the `frameever` command from your PATH
    UninstallCli(FormatArgs),
}

#[derive(Args)]
struct AutomationsArgs {
    #[command(subcommand)]
    command: AutomationsCommands,
}

#[derive(Subcommand)]
enum AutomationsCommands {
    /// List the automation rules configured in FrameEver
    List(FormatArgs),
}

#[derive(Args)]
struct CompletionsArgs {
    #[arg(value_enum)]
    shell: clap_complete::Shell,
}

fn main() {
    frameever_enc_ffmpeg::isolated_self_test::run_child_or_register_host();

    #[cfg(windows)]
    {
        use windows::Win32::UI::HiDpi::{PROCESS_PER_MONITOR_DPI_AWARE, SetProcessDpiAwareness};

        let _ = unsafe { SetProcessDpiAwareness(PROCESS_PER_MONITOR_DPI_AWARE) };
    }

    let cli = Cli::parse();
    let level_filter = cli.log_level.level_filter();

    let registry = tracing_subscriber::registry().with(tracing_subscriber::filter::filter_fn(
        // The binary crate is named `frameever`, so its own spans/events have target `frameever`/`frameever::…`,
        // which a bare `frameever_` prefix excludes — keep those alongside the `frameever_*` library crates.
        (|v| {
            let target = v.target();
            target == "frameever"
                || target.starts_with("frameever::")
                || target.starts_with("frameever_")
        }) as fn(&tracing::Metadata) -> bool,
    ));

    registry
        .with(level_filter)
        .with(
            tracing_subscriber::fmt::layer()
                .with_ansi(true)
                .with_target(true)
                .with_writer(stderr),
        )
        .init();

    let _diagnostic_guard = if std::env::var_os("FRAMEEVER_DIAGNOSTIC_PARENT").is_some() {
        let (writer, guard) = tracing_appender::non_blocking(std::io::stderr());
        let queue_errors = writer.error_counter();
        frameever_utils::operation_diagnostics::install_queue_loss_counter(move || {
            queue_errors.dropped_lines()
        });
        frameever_utils::operation_diagnostics::install_sink(
            frameever_utils::operation_diagnostics::AppInfo {
                flavor: "export_worker",
                version: env!("CARGO_PKG_VERSION"),
                source_revision: option_env!("FRAMEEVER_BUILD_REVISION"),
                debug_build: cfg!(debug_assertions),
                source_dirty: option_env!("FRAMEEVER_BUILD_DIRTY").map(|value| value == "true"),
            },
            move |bytes| {
                use std::io::Write;
                let _ = writer.clone().write_all(bytes);
            },
        );
        Some(guard)
    } else {
        None
    };

    let exit_after_success = cli.exit_after_success();

    // The self-test opens a window, which AppKit requires to live on the real
    // process main thread — so the main thread stays here to serve pattern
    // requests while the command itself runs on the runtime thread.
    let pattern_rx = matches!(cli.command, Some(Commands::Selftest(_)))
        .then(selftest::pattern::install_main_thread_runner);

    // Windows export exercises deep WGPU/MediaFoundation/FFmpeg stacks. Running the CLI runtime
    // on an explicitly large stack is what stopped the export worker from overflowing before
    // the first frame; keep the sidecar and desktop runtimes in sync.
    let runtime_thread = std::thread::Builder::new()
        .name("frameever-cli-runtime".to_string())
        .stack_size(TOKIO_WORKER_THREAD_STACK_SIZE)
        .spawn(move || -> Result<(), String> {
            // serve_main_thread blocks the main thread until this shutdown
            // runs; a drop guard keeps that true on every exit path, including
            // the runtime failing to build and panics unwinding out of run().
            struct PatternShutdown;
            impl Drop for PatternShutdown {
                fn drop(&mut self) {
                    selftest::pattern::shutdown_main_thread_runner();
                }
            }
            let _pattern_shutdown = PatternShutdown;

            let runtime = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .thread_stack_size(TOKIO_WORKER_THREAD_STACK_SIZE)
                .build()
                .map_err(|e| format!("Failed to build Tokio runtime: {e}"))?;

            if _diagnostic_guard.is_some() {
                drop(runtime.spawn(frameever_utils::operation_diagnostics::run_checkpoints()));
            }
            let result = runtime.block_on(run(cli));
            #[cfg(windows)]
            if let Err(message) = &result {
                record::terminate_if_studio_still_finishing(|| eprintln!("error: {message}"));
            }
            drop(_diagnostic_guard);
            if exit_after_success && result.is_ok() {
                std::mem::forget(runtime);
            }

            result
        });

    // A failed spawn means nothing will ever call shutdown_main_thread_runner, so the
    // pattern server below would block forever — bail out before serving.
    let runtime_thread = match runtime_thread {
        Ok(handle) => handle,
        Err(e) => {
            eprintln!("error: Failed to spawn CLI runtime thread: {e}");
            std::process::exit(1);
        }
    };

    if let Some(rx) = pattern_rx {
        selftest::pattern::serve_main_thread(rx);
    }

    // Surface failures as a clean, unquoted `error: ...` line on stderr (the default
    // `Result`-returning main prints `Error: "debug-quoted"`, which is noisy for humans and brittle
    // for agents scraping stderr). clap already exits 2 for usage/parse errors before we get here.
    let outcome = runtime_thread.join();

    match outcome {
        Ok(Ok(())) if exit_after_success => {
            let _ = stdout().flush();
            let _ = stderr().flush();
            std::process::exit(0);
        }
        Ok(Ok(())) => {}
        Ok(Err(message)) => {
            eprintln!("error: {message}");
            std::process::exit(record::failure_exit_code());
        }
        Err(_) => {
            eprintln!("error: CLI runtime thread panicked");
            std::process::exit(1);
        }
    }
}

async fn run(cli: Cli) -> Result<(), String> {
    let json = cli.json;
    let Some(command) = cli.command else {
        return print_welcome(json);
    };

    match command {
        Commands::Export(e) => e.run(json).await,
        Commands::ExportPreview(e) => e.run().await,
        Commands::Selftest(args) => args.run(json).await,
        Commands::Project(args) => args.run(json),
        Commands::Compress(args) => args.run(json),
        Commands::Captions(args) => args.run(json),
        Commands::Settings(args) => args.run(json),
        Commands::Presets(args) => match args.command {
            PresetsCommands::List(args) => {
                let format = resolve_format(json, args.format);
                finish_json(format, presets::list(format))
            }
            PresetsCommands::Save(args) => {
                let format = resolve_format(json, args.format);
                finish_json(format, args.run(format))
            }
            PresetsCommands::Rename(args) => {
                let format = resolve_format(json, args.format);
                finish_json(format, args.run(format))
            }
            PresetsCommands::Delete(args) => {
                let format = resolve_format(json, args.format);
                finish_json(format, args.delete(format))
            }
            PresetsCommands::Default(args) => {
                let format = resolve_format(json, args.format);
                finish_json(format, args.run(format))
            }
        },
        Commands::Record(RecordArgs { command, args }) => match command {
            Some(RecordCommands::Start(args)) => args.run(json).await,
            Some(RecordCommands::Stop(args)) => args.run(false, json).await,
            Some(RecordCommands::Discard(args)) => args.run(true, json).await,
            Some(RecordCommands::Mark(args)) => args.run(json),
            Some(RecordCommands::Pause(args)) => args.run(true, json).await,
            Some(RecordCommands::Resume(args)) => args.run(false, json).await,
            Some(RecordCommands::Status(args)) => {
                let format = resolve_format(json, args.format);
                finish_json(format, record::status(format))
            }
            Some(RecordCommands::SessionRun(args)) => args.run().await,
            Some(RecordCommands::Screens(args)) => {
                let format = resolve_format(json, args.format);
                finish_json(format, targets::print_screens(format))
            }
            Some(RecordCommands::Windows(args)) => {
                let format = resolve_format(json, args.format);
                finish_json(
                    format,
                    targets::print_windows(args.title.as_deref(), format),
                )
            }
            Some(RecordCommands::Cameras(args)) => {
                let format = resolve_format(json, args.format);
                finish_json(format, targets::print_cameras(format))
            }
            Some(RecordCommands::Mics(args)) => {
                let format = resolve_format(json, args.format);
                finish_json(format, targets::print_mics(format))
            }
            None => args.run(json).await,
        },
        Commands::Screenshot(s) => s.run(json).await,
        Commands::Recordings(args) => args.run(json),
        Commands::Open(args) => args.run(json),
        Commands::Update(args) => args.run(json),
        Commands::Agents(args) => args.run(json),
        Commands::Targets(args) => args.run(json),
        Commands::Doctor(args) => doctor::run_doctor(resolve_format(json, args.format)).await,
        Commands::Version(args) => {
            let format = resolve_format(json, args.format);
            finish_json(format, doctor::run_version(format))
        }
        Commands::Desktop(args) => args.run(json),
        Commands::Guide(args) => {
            let format = resolve_format(json, args.format);
            finish_json(
                format,
                match args.topic {
                    Some(topic) => guide::topic(topic, format),
                    None => guide::run(format),
                },
            )
        }
        Commands::Automations(args) => match args.command {
            AutomationsCommands::List(a) => {
                let format = resolve_format(json, a.format);
                finish_json(format, automation::list(format))
            }
        },
        Commands::Completions(args) => {
            args.run();
            Ok(())
        }
    }
}

fn print_welcome(json: bool) -> Result<(), String> {
    if json {
        return write_json(&serde_json::json!({
            "name": "frameever",
            "about": "FrameEver screen recording from the command line",
            "commands": ["record", "targets", "doctor", "guide", "export"],
        }));
    }

    let ansi = stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();
    let mut stdout = stdout();
    for line in WELCOME_LINES {
        for segment in *line {
            let (style, text) = *segment;
            if ansi && !text.is_empty() {
                write!(stdout, "{style}{text}{ANSI_RESET}").map_err(|e| e.to_string())?;
            } else {
                write!(stdout, "{text}").map_err(|e| e.to_string())?;
            }
        }
        writeln!(stdout).map_err(|e| e.to_string())?;
    }
    stdout.flush().map_err(|e| e.to_string())
}

/// `--json` is a global convenience that forces JSON regardless of a command's local `--format`
/// (which stays for back-compat). Either one selecting JSON wins.
pub fn resolve_format(global_json: bool, local: OutputFormat) -> OutputFormat {
    if global_json {
        OutputFormat::Json
    } else {
        local
    }
}

impl TargetsArgs {
    fn run(self, json: bool) -> Result<(), String> {
        let (format, result) = match self.command {
            Some(TargetCommands::Screens(args)) => {
                let format = resolve_format(json, args.format);
                (format, targets::print_screens(format))
            }
            Some(TargetCommands::Windows(args)) => {
                let format = resolve_format(json, args.format);
                (
                    format,
                    targets::print_windows(args.title.as_deref(), format),
                )
            }
            Some(TargetCommands::Cameras(args)) => {
                let format = resolve_format(json, args.format);
                (format, targets::print_cameras(format))
            }
            Some(TargetCommands::Mics(args)) => {
                let format = resolve_format(json, args.format);
                (format, targets::print_mics(format))
            }
            None => {
                let format = resolve_format(json, self.format);
                (format, targets::print_all(self.title.as_deref(), format))
            }
        };
        finish_json(format, result)
    }
}

impl ProjectArgs {
    fn run(self, json: bool) -> Result<(), String> {
        match self.command {
            // validate emits its own structured report (incl. JSON errors), so it is not wrapped.
            ProjectCommands::Validate(args) => {
                project::validate(args.project_path, resolve_format(json, args.format))
            }
            ProjectCommands::Inspect(args) => {
                let format = resolve_format(json, args.format);
                finish_json(format, project::inspect(args.project_path, format))
            }
            ProjectCommands::Config(ProjectConfigArgs { command }) => match command {
                ProjectConfigCommands::Get(args) => finish_json(
                    resolve_format(json, args.format),
                    project::config_get(args.project_path),
                ),
                ProjectConfigCommands::Set(args) => {
                    let format = resolve_format(json, args.format);
                    finish_json(
                        format,
                        project::config_set(args.project_path, &args.settings_json, format),
                    )
                }
                ProjectConfigCommands::Patch(args) => {
                    let format = resolve_format(json, args.format);
                    finish_json(
                        format,
                        project::config_patch(args.project_path, &args.patch_json, format),
                    )
                }
            },
            ProjectCommands::AutoZoom(args) => args.run(json),
            ProjectCommands::Add(args) => args.run(json),
            ProjectCommands::ApplyPreset(args) => {
                let format = resolve_format(json, args.format);
                finish_json(
                    format,
                    presets::apply(&args.project_path, &args.name, format),
                )
            }
        }
    }
}

impl RecordingsArgs {
    fn run(self, json: bool) -> Result<(), String> {
        match self.command {
            RecordingsCommands::List(args) => {
                let format = resolve_format(json, args.format);
                let listed = if args.screenshots {
                    recordings::list_screenshots(args.dir, format)
                } else {
                    recordings::list(args.dir, format)
                };
                finish_json(format, listed)
            }
            RecordingsCommands::Rename(args) => args.run(json),
            RecordingsCommands::Delete(args) => args.run(json),
            RecordingsCommands::Import(args) => args.run(json),
        }
    }
}

impl DesktopArgs {
    fn run(self, json: bool) -> Result<(), String> {
        let (format, result) = match self.command {
            DesktopCommands::Status(args) => {
                let format = resolve_format(json, args.format);
                (
                    format,
                    emit_install_status(frameever_cli_install::status(), format),
                )
            }
            DesktopCommands::InstallCli(args) => {
                let format = resolve_format(json, args.format);
                (
                    format,
                    emit_install_status(frameever_cli_install::install(), format),
                )
            }
            DesktopCommands::UninstallCli(args) => {
                let format = resolve_format(json, args.format);
                (
                    format,
                    emit_install_status(frameever_cli_install::uninstall(), format),
                )
            }
        };
        finish_json(format, result)
    }
}

/// When `--format json` is requested and a command fails before it could emit its own structured
/// output, write a machine-readable `{"error": "..."}` to stdout so agents do not have to scrape
/// the human-readable stderr line. The original `Err` still propagates for a non-zero exit code.
fn finish_json(format: OutputFormat, result: Result<(), String>) -> Result<(), String> {
    if format == OutputFormat::Json
        && let Err(message) = &result
    {
        let _ = write_json(&serde_json::json!({ "error": message }));
    }
    result
}

fn emit_install_status(
    status: Result<frameever_cli_install::CliInstallStatus, String>,
    format: OutputFormat,
) -> Result<(), String> {
    let status = status?;
    match format {
        OutputFormat::Json => write_json(&status),
        OutputFormat::Text => {
            println!("install dir: {}", status.install_dir);
            println!("shim: {}", status.shim_path);
            println!("target: {}", status.target_path);
            println!("installed: {}", status.installed);
            println!("on PATH: {}", status.on_path);
            if let Some(conflict) = &status.conflict {
                println!("conflict: {conflict}");
            }
            if !status.on_path {
                if status.path_configured {
                    println!(
                        "PATH updated; restart your terminal or run: {}",
                        status.shell_command
                    );
                } else {
                    println!("add to PATH: {}", status.shell_command);
                }
            }
            Ok(())
        }
    }
}

impl CompletionsArgs {
    fn run(self) {
        let mut cmd = Cli::command();
        let name = cmd.get_name().to_string();
        clap_complete::generate(self.shell, &mut cmd, name, &mut stdout());
    }
}

pub fn write_json<T: Serialize>(value: &T) -> Result<(), String> {
    let mut stdout = stdout();
    serde_json::to_writer_pretty(&mut stdout, value).map_err(|e| e.to_string())?;
    writeln!(&mut stdout).map_err(|e| e.to_string())?;
    stdout.flush().map_err(|e| e.to_string())
}

pub fn write_json_line<T: Serialize>(value: &T) -> Result<(), String> {
    let mut stdout = stdout();
    serde_json::to_writer(&mut stdout, value).map_err(|e| e.to_string())?;
    writeln!(&mut stdout).map_err(|e| e.to_string())?;
    stdout.flush().map_err(|e| e.to_string())
}
