use std::{path::PathBuf, time::SystemTime};

use frameever_project::{RecordingMeta, RecordingMetaInner};
use frameever_utils::storage::{ProjectKind, Storage, projects_in};
use serde::Serialize;

use crate::{OutputFormat, write_json};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RecordingRow {
    path: PathBuf,
    name: String,
    recording_type: &'static str,
    output_path: PathBuf,
    output_exists: bool,
    created_at: Option<u64>,
}

fn unix_seconds(at: SystemTime) -> Option<u64> {
    at.duration_since(SystemTime::UNIX_EPOCH)
        .ok()
        .map(|since| since.as_secs())
        .filter(|seconds| *seconds > 0)
}

fn recording_type(meta: &RecordingMeta) -> &'static str {
    match meta.inner {
        RecordingMetaInner::Studio(_) => "studio",
        RecordingMetaInner::Instant(_) => "instant",
    }
}

fn created_at(path: &std::path::Path) -> SystemTime {
    path.metadata()
        .and_then(|m| m.created())
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

fn video_file_rows(dirs: &[PathBuf]) -> Vec<(SystemTime, RecordingRow)> {
    dirs.iter()
        .flat_map(|dir| frameever_utils::instant_file::files_in(dir))
        .map(|path| {
            let created = created_at(&path);
            (
                created,
                RecordingRow {
                    created_at: unix_seconds(created),
                    name: path
                        .file_stem()
                        .map(|stem| stem.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    recording_type: "instant",
                    output_path: path.clone(),
                    output_exists: true,
                    path,
                },
            )
        })
        .collect()
}

fn collect_rows(projects: Vec<PathBuf>, dirs: &[PathBuf]) -> Vec<RecordingRow> {
    let mut dated = video_file_rows(dirs);
    let mut entries: Vec<(PathBuf, SystemTime, RecordingMeta)> = projects
        .into_iter()
        .filter_map(|path| {
            let meta = RecordingMeta::load_for_project(&path).ok()?;
            let created = created_at(&path);
            Some((path, created, meta))
        })
        .collect();

    entries.sort_by(|a, b| b.1.cmp(&a.1));

    dated.extend(entries.into_iter().map(|(path, created, meta)| {
        let output_path = meta.output_path();
        (
            created,
            RecordingRow {
                created_at: unix_seconds(created),
                output_exists: output_path.exists(),
                recording_type: recording_type(&meta),
                name: meta.pretty_name,
                output_path,
                path,
            },
        )
    }));
    dated.sort_by(|a, b| b.0.cmp(&a.0));
    dated.into_iter().map(|(_, row)| row).collect()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ScreenshotRow {
    path: PathBuf,
    name: String,
    created_at: Option<u64>,
}

pub fn list_screenshots(dir: Option<PathBuf>, format: OutputFormat) -> Result<(), String> {
    let projects = match dir {
        Some(dir) => projects_in(&dir),
        None => Storage::from_environment().projects(ProjectKind::Screenshot),
    };
    let rows = screenshot_rows(projects);
    match format {
        OutputFormat::Json => write_json(&rows),
        OutputFormat::Text => {
            if rows.is_empty() {
                println!("No screenshots found");
            }
            for row in &rows {
                println!("{}  {}", row.name, row.path.display());
            }
            Ok(())
        }
    }
}

fn screenshot_rows(projects: Vec<PathBuf>) -> Vec<ScreenshotRow> {
    let mut rows: Vec<_> = projects
        .into_iter()
        .filter(|path| path.join(crate::export::SCREENSHOT_IMAGE).is_file())
        .filter_map(|path| {
            let meta = RecordingMeta::load_for_project(&path).ok()?;
            Some(ScreenshotRow {
                created_at: unix_seconds(created_at(&path)),
                name: meta.pretty_name,
                path,
            })
        })
        .collect();
    rows.sort_by_key(|row| std::cmp::Reverse(row.created_at));
    rows
}

pub fn list(dir: Option<PathBuf>, format: OutputFormat) -> Result<(), String> {
    let (dirs, projects) = match dir {
        Some(dir) => {
            let projects = projects_in(&dir);
            (vec![dir], projects)
        }
        None => {
            let storage = Storage::from_environment();
            (
                storage.known_dirs(ProjectKind::Recording),
                storage.projects(ProjectKind::Recording),
            )
        }
    };

    let rows = collect_rows(projects, &dirs);

    match format {
        OutputFormat::Json => write_json(&rows),
        OutputFormat::Text => {
            if rows.is_empty() {
                let searched = dirs
                    .iter()
                    .map(|dir| dir.display().to_string())
                    .collect::<Vec<_>>();
                if searched.is_empty() {
                    println!("No recordings found");
                } else {
                    println!("No recordings found in {}", searched.join(", "));
                }
                return Ok(());
            }
            for row in &rows {
                println!(
                    "{}  [{}]  {}",
                    row.name,
                    row.recording_type,
                    row.path.display()
                );
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_files_in_the_folder_are_listed_as_instant_recordings_with_themselves_as_output() {
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("Quick take.mp4");
        std::fs::write(&video, b"video").unwrap();
        std::fs::write(dir.path().join("Quick take_compressed.mp4"), b"small").unwrap();
        std::fs::write(dir.path().join("notes.txt"), b"notes").unwrap();

        let rows = collect_rows(Vec::new(), &[dir.path().to_path_buf()]);

        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].path, video);
        assert_eq!(rows[0].output_path, video);
        assert_eq!(rows[0].name, "Quick take");
        assert_eq!(rows[0].recording_type, "instant");
        assert!(rows[0].output_exists);
    }
}
