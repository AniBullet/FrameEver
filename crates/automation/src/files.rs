use std::path::{Path, PathBuf};

use frameever_utils::instant_file::{compressed_sibling, has_video_extension};

use crate::{
    Action, ActionResult, AutomationExportCompression, ExportDestination, ExportFormat,
    ExportProfile, TriggerContext, apply_filename_template,
};

const MAX_NAME_ATTEMPTS: u32 = 10_000;

type BoxedRender<'a> = std::pin::Pin<Box<dyn Future<Output = Result<PathBuf, String>> + Send + 'a>>;

pub(crate) struct RecordingFiles<'a> {
    ctx: &'a TriggerContext,
    last_output: Option<Output>,
}

impl<'a> RecordingFiles<'a> {
    pub(crate) fn new(ctx: &'a TriggerContext) -> Self {
        Self {
            ctx,
            last_output: None,
        }
    }

    pub(crate) async fn save(
        &mut self,
        dir: &str,
        filename_template: Option<&str>,
    ) -> Result<(), String> {
        self.last_output = None;
        self.last_output = Some(save_to_location(self.ctx, dir, filename_template).await?);
        Ok(())
    }

    pub(crate) async fn export(
        &mut self,
        profile: &ExportProfile,
        destination: &ExportDestination,
        default_exports: &Path,
    ) -> Result<(), String> {
        self.last_output = None;
        let recording = existing_recording(self.ctx, "No project path available for export")?;
        let path = if has_video_extension(recording) {
            export_video_file(recording, profile, destination, default_exports).await?
        } else {
            let rendering: BoxedRender<'_> = Box::pin(render(recording, profile, destination));
            rendering.await?
        };
        self.last_output = Some(Output {
            path,
            written: None,
        });
        Ok(())
    }

    pub(crate) fn check_delete(&self, preceding: Option<&ActionResult>) -> Result<(), String> {
        let project = self
            .ctx
            .project_path
            .as_ref()
            .ok_or("No project path for deletion")?;
        let source = self
            .ctx
            .image_path
            .as_ref()
            .or(self.ctx.output_path.as_ref());
        let output = self.last_output.as_ref();
        verify_before_delete(
            project,
            preceding,
            output.map(|output| output.path.as_path()),
            source.map(PathBuf::as_path),
            output.and_then(|output| output.written.as_ref()),
        )
    }
}

fn video_name(video: &Path) -> String {
    video
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Recording".to_string())
}

fn save_whole_video_as_gif(video: &Path, output: &Path) -> Result<(), String> {
    let seconds = ffmpeg::format::input(video)
        .map_err(|error| format!("The video could not be read: {error}"))?
        .duration() as f64
        / f64::from(ffmpeg::ffi::AV_TIME_BASE);
    if seconds <= 0.0 {
        return Err("The video has no length".to_string());
    }
    frameever_export::instant_gif::save_gif(
        video,
        output,
        frameever_export::ExportRange {
            start: 0.0,
            end: seconds,
        },
        frameever_export::instant_gif::GifSize::Large,
        frameever_export::gif::GifQualityPreset::Medium,
        |_, _| true,
    )
    .map_err(|error| format!("Export failed: {error:?}"))
}

struct ReservedOutput(Option<PathBuf>);

impl ReservedOutput {
    fn keep(mut self) {
        self.0 = None;
    }

    fn keep_if_written(self, output: &Path) {
        if self.0.as_deref() == Some(output) {
            self.keep();
        }
    }
}

impl Drop for ReservedOutput {
    fn drop(&mut self) {
        if let Some(path) = self.0.take()
            && let Err(error) = std::fs::remove_file(&path)
        {
            tracing::debug!(path = %path.display(), %error, "no reserved export name to remove");
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Output {
    path: PathBuf,
    written: Option<FileFingerprint>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FileFingerprint {
    len: u64,
    modified: Option<std::time::SystemTime>,
    #[cfg(unix)]
    inode: (u64, u64),
    #[cfg(windows)]
    file_id: (u32, u64),
}

fn file_fingerprint(path: &Path) -> std::io::Result<FileFingerprint> {
    let metadata = std::fs::symlink_metadata(path)?;
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    Ok(FileFingerprint {
        len: metadata.len(),
        modified: metadata.modified().ok(),
        #[cfg(unix)]
        inode: (metadata.dev(), metadata.ino()),
        #[cfg(windows)]
        file_id: windows_file_id(path)?,
    })
}

#[cfg(windows)]
fn windows_file_id(path: &Path) -> std::io::Result<(u32, u64)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    let file = std::fs::File::open(path)?;
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok((
        info.dwVolumeSerialNumber,
        (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
    ))
}

pub fn existing_recording<'a>(
    ctx: &'a TriggerContext,
    missing: &str,
) -> Result<&'a PathBuf, String> {
    let project = ctx
        .project_path
        .as_ref()
        .ok_or_else(|| missing.to_string())?;
    let exists = if has_video_extension(project) {
        project.is_file()
    } else {
        project.is_dir()
    };
    if !exists {
        return Err("The recording no longer exists".to_string());
    }
    Ok(project)
}

pub fn can_delete(actions: &[Action]) -> bool {
    actions.windows(2).any(|pair| {
        matches!(pair[1], Action::DeleteLocalFiles)
            && matches!(
                pair[0],
                Action::Export {
                    destination: ExportDestination::CustomPath { .. },
                    ..
                } | Action::SaveToLocation { .. }
            )
    })
}

pub fn action_name(action: &Action) -> &'static str {
    match action {
        Action::CopyToClipboard { .. } => "copyToClipboard",
        Action::SaveToLocation { .. } => "saveToLocation",
        Action::Export { .. } => "export",
        Action::RevealInFileManager => "revealInFileManager",
        Action::OpenFile => "openFile",
        Action::RunCommand { .. } => "runCommand",
        Action::RecognizeTextToClipboard => "recognizeTextToClipboard",
        Action::Notify { .. } => "notify",
        Action::OpenEditor => "openEditor",
        Action::SkipEditor => "skipEditor",
        Action::ApplyPreset { .. } => "applyPreset",
        Action::DeleteLocalFiles => "deleteLocalFiles",
    }
}

async fn render(
    project_path: &Path,
    profile: &ExportProfile,
    destination: &ExportDestination,
) -> Result<PathBuf, String> {
    tracing::info!(project = %project_path.display(), format = ?profile.format, "automation: exporting");
    frameever_export::validate_output_path(project_path)?;
    let mut builder = frameever_export::ExporterBase::builder(project_path.to_path_buf());
    if let ExportDestination::CustomPath { dir } = destination {
        let folder = chosen_folder(dir)?;
        frameever_export::validate_output_path(&folder)?;
        tokio::fs::create_dir_all(&folder)
            .await
            .map_err(|error| format!("Failed to create directory: {error}"))?;
    }
    let reserved = match export_output_path(project_path, profile.format, destination) {
        Some(wanted) => Some(reserve_unused_path(&wanted).await?),
        None => None,
    };
    if let Some(output) = reserved.clone() {
        builder = builder.with_output_path(output);
    }
    let reservation = ReservedOutput(reserved);
    let base = builder.build().await.map_err(|error| format!("{error}"))?;
    let output = match profile.format {
        ExportFormat::Mp4 => {
            frameever_export::mp4::Mp4ExportSettings {
                codec: Default::default(),
                fps: profile.fps,
                resolution_base: profile.resolution_base,
                compression: export_compression(profile.compression),
                custom_bpp: None,
                force_ffmpeg_decoder: false,
                optimize_filesize: false,
            }
            .export(base, |_| true)
            .await
        }
        ExportFormat::Gif => {
            frameever_export::gif::GifExportSettings {
                fps: profile.fps,
                resolution_base: profile.resolution_base,
                quality: None,
            }
            .export(base, |_| true)
            .await
        }
        ExportFormat::Mov => {
            frameever_export::mov::MovExportSettings {
                fps: profile.fps,
                resolution_base: profile.resolution_base,
                cursor_only: false,
            }
            .export(base, |_| true)
            .await
        }
    }
    .map_err(|error| format!("Export failed: {error}"))?;
    reservation.keep_if_written(&output);
    tracing::info!(output = %output.display(), "automation: export complete");
    Ok(output)
}

async fn export_video_file(
    video: &Path,
    profile: &ExportProfile,
    destination: &ExportDestination,
    default_exports: &Path,
) -> Result<PathBuf, String> {
    tracing::info!(video = %video.display(), format = ?profile.format, "automation: exporting a plain video file");
    let folder = match destination {
        ExportDestination::CustomPath { dir } => {
            let folder = chosen_folder(dir)?;
            frameever_export::validate_output_path(&folder)?;
            tokio::fs::create_dir_all(&folder)
                .await
                .map_err(|error| format!("Failed to create directory: {error}"))?;
            Some(folder)
        }
        ExportDestination::ProjectFolder => None,
    };
    match profile.format {
        ExportFormat::Mp4 => {
            let Some(folder) = folder else {
                return Ok(video.to_path_buf());
            };
            let wanted = folder.join(format!("{}.mp4", video_name(video)));
            let reserved = reserve_unused_path(&wanted).await?;
            let reservation = ReservedOutput(Some(reserved.clone()));
            tokio::fs::copy(video, &reserved)
                .await
                .map_err(|error| format!("Export failed: {error}"))?;
            reservation.keep();
            Ok(reserved)
        }
        ExportFormat::Gif => {
            let folder = folder.unwrap_or_else(|| default_exports.to_path_buf());
            tokio::fs::create_dir_all(&folder)
                .await
                .map_err(|error| format!("Failed to create directory: {error}"))?;
            let wanted = folder.join(format!("{}.gif", video_name(video)));
            let reserved = reserve_unused_path(&wanted).await?;
            let reservation = ReservedOutput(Some(reserved.clone()));
            let (video, output) = (video.to_path_buf(), reserved.clone());
            tokio::task::spawn_blocking(move || save_whole_video_as_gif(&video, &output))
                .await
                .map_err(|error| format!("Export failed: {error}"))??;
            reservation.keep();
            Ok(reserved)
        }
        ExportFormat::Mov => {
            Err("A plain video file can be exported as MP4 or GIF, not MOV".to_string())
        }
    }
}

fn verify_before_delete(
    project: &Path,
    preceding: Option<&ActionResult>,
    last_output: Option<&Path>,
    source: Option<&Path>,
    written: Option<&FileFingerprint>,
) -> Result<(), String> {
    let preceding = preceding.ok_or(
        "Delete local files needs an Export or Save to location before it; local files kept",
    )?;
    if !matches!(
        &preceding.action,
        Action::Export { .. } | Action::SaveToLocation { .. }
    ) {
        return Err(format!(
            "Delete local files only follows an Export or Save to location, not {}; local files kept",
            action_name(&preceding.action)
        ));
    }
    if !preceding.success {
        return Err(format!(
            "{} did not succeed; local files kept",
            action_name(&preceding.action)
        ));
    }
    let output =
        last_output.ok_or("The previous action left no file to check; local files kept")?;
    verify_output(output, project)?;
    match &preceding.action {
        Action::SaveToLocation { .. } => verify_copy(output, source, written),
        _ => verify_playable(output),
    }
}

fn unchecked(path: &Path, error: impl std::fmt::Display) -> String {
    format!(
        "{} could not be checked ({error}); local files kept",
        path.display()
    )
}

fn verify_copy(
    output: &Path,
    source: Option<&Path>,
    written: Option<&FileFingerprint>,
) -> Result<(), String> {
    let source = source.ok_or("The saved file has no source to compare; local files kept")?;
    let written = written.ok_or_else(|| {
        format!(
            "{} was not written by this rule; local files kept",
            output.display()
        )
    })?;
    let current = file_fingerprint(output).map_err(|error| unchecked(output, error))?;
    if &current != written {
        return Err(format!(
            "{} changed after this rule saved it; local files kept",
            output.display()
        ));
    }
    let expected = std::fs::metadata(source)
        .map_err(|error| unchecked(source, error))?
        .len();
    let saved = std::fs::metadata(output)
        .map_err(|error| unchecked(output, error))?
        .len();
    if saved != expected {
        return Err(format!(
            "{} is {saved} bytes but the original is {expected}; local files kept",
            output.display()
        ));
    }
    Ok(())
}

fn verify_playable(output: &Path) -> Result<(), String> {
    let unreadable = |reason: String| {
        format!(
            "{} is not a playable video ({reason}); local files kept",
            output.display()
        )
    };
    let input = ffmpeg::format::input(output).map_err(|error| unreadable(error.to_string()))?;
    if input.streams().best(ffmpeg::media::Type::Video).is_none() {
        return Err(unreadable("no video track".to_string()));
    }
    if input.duration() <= 0 {
        return Err(unreadable("no duration".to_string()));
    }
    Ok(())
}

fn verify_output(output: &Path, project: &Path) -> Result<(), String> {
    let metadata = std::fs::metadata(output).map_err(|error| unchecked(output, error))?;
    if !metadata.is_file() || metadata.len() == 0 {
        return Err(format!(
            "{} is missing or empty; local files kept",
            output.display()
        ));
    }
    let resolve = |path: &Path| {
        path.canonicalize().map_err(|error| {
            format!(
                "{} could not be resolved ({error}); local files kept",
                path.display()
            )
        })
    };
    let (output, project) = (resolve(output)?, resolve(project)?);
    if output.starts_with(&project) {
        return Err(format!(
            "{} is inside the folder that would be deleted; local files kept",
            output.display()
        ));
    }
    let deleted_together = has_video_extension(&project)
        && match is_same_file(&output, &compressed_sibling(&project)) {
            Ok(same) => same,
            Err(error) => error.kind() != std::io::ErrorKind::NotFound,
        };
    if deleted_together {
        return Err(format!(
            "{} would be deleted together with the recording; local files kept",
            output.display()
        ));
    }
    Ok(())
}

async fn save_to_location(
    ctx: &TriggerContext,
    dir: &str,
    filename_template: Option<&str>,
) -> Result<Output, String> {
    let source = ctx
        .image_path
        .as_ref()
        .or(ctx.output_path.as_ref())
        .ok_or("No file path available for save")?;
    let filename = match filename_template {
        Some(template) => apply_filename_template(template, ctx),
        None => source
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "capture.png".to_string()),
    };
    let wanted = chosen_folder(dir)?.join(&filename);
    if let Some(parent) = wanted.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|error| format!("Failed to create directory: {error}"))?;
    }
    if wanted.exists()
        && is_same_file(source, &wanted)
            .map_err(|error| format!("Failed to compare source and destination: {error}"))?
    {
        tracing::info!(dst = %wanted.display(), "automation: the file is already there");
        return Ok(Output {
            path: wanted,
            written: None,
        });
    }
    let destination = reserve_unused_path(&wanted).await?;
    tracing::info!(src = %source.display(), dst = %destination.display(), "automation: saving to location");
    let copied = tokio::fs::copy(source, &destination)
        .await
        .map_err(|error| format!("Failed to copy file: {error}"))
        .and_then(|_| {
            file_fingerprint(&destination)
                .map_err(|error| format!("Failed to check the saved file: {error}"))
        });
    match copied {
        Ok(written) => Ok(Output {
            path: destination,
            written: Some(written),
        }),
        Err(error) => {
            if let Err(remove_error) = tokio::fs::remove_file(&destination).await {
                tracing::debug!(%remove_error, "the unfinished copy was already gone");
            }
            Err(error)
        }
    }
}

async fn reserve_unused_path(wanted: &Path) -> Result<PathBuf, String> {
    for attempt in 0..MAX_NAME_ATTEMPTS {
        let candidate = numbered_path(wanted, attempt);
        match tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
            .await
        {
            Ok(_) => return Ok(candidate),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) if tokio::fs::symlink_metadata(&candidate).await.is_ok() => continue,
            Err(error) => {
                return Err(format!("Failed to create {}: {error}", candidate.display()));
            }
        }
    }
    Err(format!(
        "No free file name left next to {}",
        wanted.display()
    ))
}

fn numbered_path(wanted: &Path, attempt: u32) -> PathBuf {
    if attempt == 0 {
        return wanted.to_path_buf();
    }
    let stem = wanted
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let suffix = frameever_utils::duplicate_suffix(attempt);
    let name = match wanted.extension() {
        Some(extension) => format!("{stem}{suffix}.{}", extension.to_string_lossy()),
        None => format!("{stem}{suffix}"),
    };
    wanted.with_file_name(name)
}

fn chosen_folder(dir: &str) -> Result<PathBuf, String> {
    let folder = PathBuf::from(dir.trim());
    if dir.trim().is_empty() || !folder.is_absolute() {
        return Err("Choose a folder for this action".to_string());
    }
    Ok(folder)
}

fn is_same_file(source: &Path, destination: &Path) -> std::io::Result<bool> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let source = source.metadata()?;
        let destination = destination.metadata()?;
        Ok(source.dev() == destination.dev() && source.ino() == destination.ino())
    }
    #[cfg(windows)]
    {
        Ok(windows_file_id(source)? == windows_file_id(destination)?)
    }
}

fn export_output_path(
    project_path: &Path,
    format: ExportFormat,
    destination: &ExportDestination,
) -> Option<PathBuf> {
    match destination {
        ExportDestination::ProjectFolder => None,
        ExportDestination::CustomPath { dir } => {
            let extension = match format {
                ExportFormat::Mp4 => "mp4",
                ExportFormat::Gif => "gif",
                ExportFormat::Mov => "mov",
            };
            let name = project_path
                .file_stem()
                .map(|stem| stem.to_string_lossy().to_string())
                .unwrap_or_else(|| "export".to_string());
            Some(PathBuf::from(dir.trim()).join(format!("{name}.{extension}")))
        }
    }
}

fn export_compression(
    compression: Option<AutomationExportCompression>,
) -> frameever_export::mp4::ExportCompression {
    match compression {
        Some(AutomationExportCompression::Maximum) => {
            frameever_export::mp4::ExportCompression::Maximum
        }
        Some(AutomationExportCompression::Social) => {
            frameever_export::mp4::ExportCompression::Social
        }
        Some(AutomationExportCompression::Web) | None => {
            frameever_export::mp4::ExportCompression::Web
        }
        Some(AutomationExportCompression::Potato) => {
            frameever_export::mp4::ExportCompression::Potato
        }
    }
}

#[cfg(test)]
mod tests;
