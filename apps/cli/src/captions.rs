use std::path::{Path, PathBuf};

use clap::{Args, Subcommand};
use frameever_project::caption_export::{CaptionFormat, cues, format as format_cues};
use frameever_utils::app_request::AppRequest;

use crate::{OutputFormat, finish_json, resolve_format, write_json};

#[derive(Args)]
pub struct CaptionsArgs {
    #[command(subcommand)]
    command: CaptionsCommands,
}

#[derive(Subcommand)]
enum CaptionsCommands {
    #[command(about = "Transcribe a Studio recording on this computer and turn its captions on")]
    Create(Create),
    #[command(about = "Save the captions of a project as an .srt or .vtt file")]
    Export(ExportCaptions),
}

#[derive(Args)]
struct Create {
    #[arg(help = "The '.ever' project")]
    project_path: PathBuf,
    #[arg(
        long,
        help = "Spoken language, such as en, zh or ja; auto detects it. Defaults to the choice in the editor"
    )]
    language: Option<String>,
    #[arg(
        long,
        value_parser = ["best", "best-max", "small", "medium"],
        help = "Caption model: best and best-max for European languages, small and medium for all. Defaults to one that suits the language"
    )]
    model: Option<String>,
    #[arg(
        long,
        help = "Download the model first when it is missing (small 466 MB, best 870 MB, medium 1.5 GB, best-max 2.4 GB)"
    )]
    download_model: bool,
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}

#[derive(Args)]
struct ExportCaptions {
    #[arg(help = "The '.ever' project")]
    project_path: PathBuf,
    #[arg(
        long,
        help = "File to write; its extension, .srt or .vtt, picks the format"
    )]
    output: PathBuf,
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}

impl CaptionsArgs {
    pub fn run(self, json: bool) -> Result<(), String> {
        match self.command {
            CaptionsCommands::Create(args) => {
                let format = resolve_format(json, args.format);
                let request =
                    crate::app::existing(&args.project_path).map(|project| AppRequest::Captions {
                        project,
                        language: args.language,
                        model: args.model,
                        download_model: args.download_model,
                    });
                crate::app::run_job(request, "Captions created", format)
            }
            CaptionsCommands::Export(args) => {
                let format = resolve_format(json, args.format);
                finish_json(format, export(&args.project_path, &args.output, format))
            }
        }
    }
}

fn caption_format(output: &Path) -> Result<CaptionFormat, String> {
    let extension = output
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default();
    CaptionFormat::ALL
        .into_iter()
        .find(|format| format.extension().eq_ignore_ascii_case(extension))
        .ok_or_else(|| "--output must end in .srt or .vtt".to_string())
}

fn export(project_path: &Path, output: &Path, format: OutputFormat) -> Result<(), String> {
    let kind = caption_format(output)?;
    frameever_export::validate_output_path(output).map_err(|error| error.to_string())?;
    let _project = crate::project::open_project(project_path, crate::project::ProjectAccess::Read)?;
    let meta = frameever_project::RecordingMeta::load_for_project(project_path)
        .map_err(|error| format!("Failed to load recording meta: {error}"))?;
    let cues = cues(&meta.project_config());
    if cues.is_empty() {
        return Err(
            "This project has no captions. Run `frameever captions create` first".to_string(),
        );
    }
    std::fs::write(output, format_cues(&cues, kind))
        .map_err(|error| format!("Could not write {}: {error}", output.display()))?;
    match format {
        OutputFormat::Json => write_json(&serde_json::json!({
            "path": output,
            "captions": cues.len(),
        })),
        OutputFormat::Text => {
            println!("Saved {} captions: {}", cues.len(), output.display());
            Ok(())
        }
    }
}
