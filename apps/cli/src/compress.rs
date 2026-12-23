use std::path::{Path, PathBuf};

use clap::Args;
use frameever_export::{
    loose,
    versions::{self, CompressError},
};
use serde::Serialize;

use crate::{OutputFormat, resolve_format, write_json_line};

#[derive(Args)]
pub struct Compress {
    #[arg(required = true)]
    projects: Vec<PathBuf>,
    #[arg(long)]
    keep_only_compressed: bool,
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}

#[derive(Serialize, Debug, PartialEq, Eq)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Event {
    Progress {
        project: PathBuf,
        percent: u64,
    },
    Compressed {
        project: PathBuf,
        saved_bytes: u64,
        saved_percent: u64,
        kept_original: bool,
    },
    Skipped {
        project: PathBuf,
        reason: &'static str,
    },
    Failed {
        project: PathBuf,
        error: String,
    },
    Error {
        error: String,
    },
}

impl Compress {
    pub fn run(self, json: bool) -> Result<(), String> {
        let format = resolve_format(json, self.format);
        let mut failed = Vec::new();
        for project in &self.projects {
            match compress_one(project, self.keep_only_compressed, &mut |event| {
                emit(format, &event)
            }) {
                Ok(event) => emit(format, &event)?,
                Err(error) => {
                    emit(
                        format,
                        &Event::Failed {
                            project: project.clone(),
                            error,
                        },
                    )?;
                    failed.push(project.display().to_string());
                }
            }
        }
        if failed.is_empty() {
            Ok(())
        } else {
            let error = format!("Could not compress {}", failed.join(", "));
            if format == OutputFormat::Json {
                emit(
                    format,
                    &Event::Error {
                        error: error.clone(),
                    },
                )?;
            }
            Err(error)
        }
    }
}

fn replace_with_compressed(
    video: &Path,
    recycle: &mut dyn FnMut(&Path) -> Result<(), String>,
) -> Result<(), String> {
    recycle(video).map_err(|error| {
        format!("Could not move the original to the Recycle Bin, so it was kept: {error}")
    })?;
    loose::keep_only_compressed(video).map_err(|error| {
        format!("The original is in the Recycle Bin but the compressed copy could not take its place: {error}")
    })
}

fn compress_video_file(
    video: &Path,
    keep_only_compressed: bool,
    progress: &mut dyn FnMut(Event) -> Result<(), String>,
) -> Result<Event, String> {
    if !video.is_file() {
        return Err("It is not a video file".to_string());
    }
    let original = std::fs::metadata(video).map_or(0, |metadata| metadata.len());
    let mut shown = None;
    let compressed = match loose::compress(video, |done, total| {
        let percent = done * 100 / total.max(1);
        if shown != Some(percent / 10) {
            shown = Some(percent / 10);
            return progress(Event::Progress {
                project: video.to_path_buf(),
                percent,
            })
            .is_ok();
        }
        true
    }) {
        Err(CompressError::AlreadyCompressed) => {
            return Ok(Event::Skipped {
                project: video.to_path_buf(),
                reason: "alreadyCompressed",
            });
        }
        Err(CompressError::Failed(error)) => return Err(error),
        Ok(compressed) => compressed,
    };
    let saved_bytes = original
        .saturating_sub(std::fs::metadata(&compressed).map_or(original, |metadata| metadata.len()));
    let saved_percent = if original > 0 {
        saved_bytes * 100 / original
    } else {
        0
    };
    if keep_only_compressed {
        replace_with_compressed(video, &mut |original| {
            let original = original.to_path_buf();
            std::thread::spawn(move || trash::delete(&original).map_err(|error| error.to_string()))
                .join()
                .unwrap_or_else(|_| Err("the Recycle Bin call panicked".to_string()))
        })?;
    }
    Ok(Event::Compressed {
        project: video.to_path_buf(),
        saved_bytes,
        saved_percent,
        kept_original: !keep_only_compressed,
    })
}

fn compress_one(
    project: &Path,
    keep_only_compressed: bool,
    progress: &mut dyn FnMut(Event) -> Result<(), String>,
) -> Result<Event, String> {
    if frameever_utils::instant_file::has_video_extension(project) {
        return compress_video_file(project, keep_only_compressed, progress);
    }
    if versions::video_versions(project).is_none() {
        return Err("It is not an Instant recording with a video".to_string());
    }
    let mut shown = None;
    match versions::compress(project, |done, total| {
        let percent = done * 100 / total.max(1);
        if shown != Some(percent / 10) {
            shown = Some(percent / 10);
            return progress(Event::Progress {
                project: project.to_path_buf(),
                percent,
            })
            .is_ok();
        }
        true
    }) {
        Err(CompressError::AlreadyCompressed) => {
            return Ok(Event::Skipped {
                project: project.to_path_buf(),
                reason: "alreadyCompressed",
            });
        }
        Err(CompressError::Failed(error)) => return Err(error),
        Ok(_) => {}
    }
    let compressed = versions::video_versions(project);
    let saved_bytes = compressed.map_or(0, versions::VideoVersions::saved);
    let saved_percent = compressed.and_then(|v| v.saving_percent()).unwrap_or(0);
    if keep_only_compressed {
        versions::keep_only_compressed(project)
            .map_err(|error| format!("Could not remove the original: {error}"))?;
    }
    Ok(Event::Compressed {
        project: project.to_path_buf(),
        saved_bytes,
        saved_percent,
        kept_original: !keep_only_compressed,
    })
}

fn emit(format: OutputFormat, event: &Event) -> Result<(), String> {
    match format {
        OutputFormat::Json => write_json_line(event),
        OutputFormat::Text => {
            match event {
                Event::Progress { project, percent } => {
                    eprintln!("{}: {percent}%", project.display());
                }
                Event::Compressed {
                    project,
                    saved_percent,
                    kept_original,
                    ..
                } => println!(
                    "{}: compressed, {saved_percent}% smaller{}",
                    project.display(),
                    if *kept_original {
                        ", original kept"
                    } else {
                        ", original removed"
                    }
                ),
                Event::Skipped { project, .. } => {
                    println!("{}: already has a compressed version", project.display());
                }
                Event::Failed { project, error } => eprintln!("{}: {error}", project.display()),
                Event::Error { .. } => {}
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_without_a_recorded_video_is_refused() {
        let empty = tempfile::tempdir().unwrap();
        assert!(compress_one(empty.path(), false, &mut |_| Ok(())).is_err());
    }

    #[test]
    fn a_video_file_that_already_has_a_compressed_copy_is_skipped_and_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("Quick take.mp4");
        let copy = dir.path().join("Quick take_compressed.mp4");
        std::fs::write(&video, b"original").unwrap();
        std::fs::write(&copy, b"small").unwrap();

        assert_eq!(
            compress_one(&video, true, &mut |_| Ok(())),
            Ok(Event::Skipped {
                project: video.clone(),
                reason: "alreadyCompressed",
            })
        );
        assert_eq!(std::fs::read(&video).unwrap(), b"original");
        assert_eq!(std::fs::read(&copy).unwrap(), b"small");
    }

    #[test]
    fn keeping_only_the_compressed_copy_recycles_the_original_and_never_deletes_it_itself() {
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("Quick take.mp4");
        let copy = dir.path().join("Quick take_compressed.mp4");
        std::fs::write(&video, b"original").unwrap();
        std::fs::write(&copy, b"small").unwrap();
        let mut recycled = Vec::new();
        let binned = dir.path().join("bin");
        std::fs::create_dir(&binned).unwrap();

        replace_with_compressed(&video, &mut |path| {
            recycled.push(path.to_path_buf());
            std::fs::rename(path, binned.join("Quick take.mp4")).map_err(|e| e.to_string())
        })
        .unwrap();

        assert_eq!(recycled, vec![video.clone()]);
        assert_eq!(std::fs::read(&video).unwrap(), b"small");
        assert!(!copy.exists());
        assert_eq!(
            std::fs::read(binned.join("Quick take.mp4")).unwrap(),
            b"original"
        );
    }

    #[test]
    fn when_the_recycle_bin_refuses_the_original_and_its_copy_are_both_kept() {
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("Quick take.mp4");
        let copy = dir.path().join("Quick take_compressed.mp4");
        std::fs::write(&video, b"original").unwrap();
        std::fs::write(&copy, b"small").unwrap();

        let error =
            replace_with_compressed(&video, &mut |_| Err("no bin".to_string())).unwrap_err();

        assert!(error.contains("kept"), "{error}");
        assert_eq!(std::fs::read(&video).unwrap(), b"original");
        assert_eq!(std::fs::read(&copy).unwrap(), b"small");
    }

    #[test]
    fn a_missing_video_file_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        assert!(compress_one(&dir.path().join("gone.mp4"), false, &mut |_| Ok(())).is_err());
    }

    #[test]
    fn a_recording_that_already_has_a_compressed_version_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("content")).unwrap();
        std::fs::write(dir.path().join(versions::OUTPUT), b"original").unwrap();
        std::fs::write(dir.path().join(versions::COMPRESSED), b"small").unwrap();
        assert_eq!(
            compress_one(dir.path(), false, &mut |_| Ok(())),
            Ok(Event::Skipped {
                project: dir.path().to_path_buf(),
                reason: "alreadyCompressed",
            })
        );
    }
}
