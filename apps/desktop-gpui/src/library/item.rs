use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use frameever_utils::storage::{ExportRecord, ProjectKind, Storage, export_records, projects_in};

use super::{
    Deleted, MediaKind, Version, VideoVersions, exports, folders, instant_file, recycle, versions,
    view::Entry,
};

const RECYCLE_RETRIES: u32 = 3;
const RECYCLE_RETRY_DELAY: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    Project,
    Screenshot,
    Video,
    Export,
}

impl Form {
    pub fn is_file(self) -> bool {
        matches!(self, Self::Video | Self::Export)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub path: PathBuf,
    pub form: Form,
}

pub fn is_video_file(path: &Path) -> bool {
    frameever_utils::instant_file::has_video_extension(path)
}

pub fn playable_file(path: &Path) -> PathBuf {
    if is_video_file(path) {
        path.to_path_buf()
    } else {
        path.join("content").join("output.mp4")
    }
}

pub fn video_name(path: &Path) -> String {
    instant_file::name(path)
}

fn resolved(path: &Path) -> PathBuf {
    dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn project_dirs(storage: &Storage) -> Vec<PathBuf> {
    let mut dirs = storage.known_dirs(ProjectKind::Recording);
    dirs.extend(storage.known_dirs(ProjectKind::Screenshot));
    dirs
}

fn is_export(storage: &Storage, path: &Path) -> bool {
    let path = resolved(path);
    let inside = |dir: &Path| path.parent() == Some(resolved(dir).as_path());
    if storage
        .known_dirs(ProjectKind::Recording)
        .iter()
        .any(|dir| inside(dir))
    {
        return false;
    }
    inside(&storage.exports_dir()) || !recorded_as(storage, &path).is_empty()
}

fn recorded_as(storage: &Storage, path: &Path) -> Vec<(PathBuf, PathBuf)> {
    let path = resolved(path);
    project_dirs(storage)
        .iter()
        .flat_map(|dir| projects_in(dir))
        .flat_map(|project| {
            export_records(&project)
                .into_iter()
                .map(move |record| (project.clone(), record.path))
        })
        .filter(|(_, recorded)| resolved(recorded) == path)
        .collect()
}

impl Item {
    pub fn just_recorded(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
            form: if is_video_file(path) {
                Form::Video
            } else {
                Form::Project
            },
        }
    }

    pub fn at(path: &Path) -> Self {
        Self::find(&super::storage(), path)
    }

    fn find(storage: &Storage, path: &Path) -> Self {
        let form = if path.is_dir() || !exports::has_export_extension(path) {
            if super::is_screenshot_project(path) {
                Form::Screenshot
            } else {
                Form::Project
            }
        } else if !is_video_file(path) || is_export(storage, path) {
            Form::Export
        } else {
            Form::Video
        };
        Self {
            path: path.to_path_buf(),
            form,
        }
    }

    pub fn of(entry: &Entry) -> Self {
        let form = match entry.kind {
            MediaKind::Export => Form::Export,
            MediaKind::Screenshot => Form::Screenshot,
            MediaKind::Instant if is_video_file(&entry.path) => Form::Video,
            MediaKind::Instant | MediaKind::Studio => Form::Project,
        };
        Self {
            path: entry.path.clone(),
            form,
        }
    }

    pub fn versions(&self) -> Option<VideoVersions> {
        match self.form {
            Form::Video => instant_file::versions(&self.path),
            Form::Project => versions::video_versions(&self.path),
            Form::Screenshot | Form::Export => None,
        }
    }

    pub fn record_export(&self, record: &ExportRecord, remember_folder: bool) {
        if !self.form.is_file() {
            super::record_export(&self.path, record, remember_folder);
        }
    }

    pub fn rename(&self, name: &str) -> Result<PathBuf, String> {
        self.rename_in(&super::storage(), name)
    }

    pub(super) fn rename_in(&self, storage: &Storage, name: &str) -> Result<PathBuf, String> {
        let recorded = if self.form.is_file() {
            recorded_as(storage, &self.path)
        } else {
            Vec::new()
        };
        let renamed = match self.form {
            Form::Project | Form::Screenshot => {
                super::rename_project(&self.path, name)?;
                return Ok(self.path.clone());
            }
            Form::Video => instant_file::rename(&self.path, name)?,
            Form::Export => exports::rename(&self.path, name)?,
        };
        if renamed != self.path {
            follow_rename(storage, recorded, &self.path, &renamed);
        }
        Ok(renamed)
    }

    pub async fn recycle(
        &self,
        part: Option<Version>,
        executor: &gpui::BackgroundExecutor,
    ) -> Result<Option<Deleted>, String> {
        match part {
            None => self.recycle_retrying(&[], executor).await,
            Some(version) => match self.form {
                Form::Video => instant_file::recycle_version(&self.path, version).map(Some),
                Form::Project => recycle::recycle_version(&self.path, version).map(Some),
                Form::Screenshot | Form::Export => {
                    Err("this item has no compressed version".to_string())
                }
            },
        }
    }

    pub async fn recycle_from_anywhere(
        &self,
        executor: &gpui::BackgroundExecutor,
    ) -> Result<Option<Deleted>, String> {
        let beside: Vec<PathBuf> = self
            .path
            .parent()
            .map(Path::to_path_buf)
            .into_iter()
            .collect();
        self.recycle_retrying(&beside, executor).await
    }

    async fn recycle_retrying(
        &self,
        extra_dirs: &[PathBuf],
        executor: &gpui::BackgroundExecutor,
    ) -> Result<Option<Deleted>, String> {
        let mut attempt = 0;
        loop {
            let deleted = self.recycle_whole(
                &super::storage(),
                extra_dirs,
                crate::automation::recording_deleted,
            );
            match deleted {
                Err(_) if attempt < RECYCLE_RETRIES => {
                    attempt += 1;
                    executor.timer(RECYCLE_RETRY_DELAY).await;
                }
                result => return result,
            }
        }
    }

    fn recycle_whole(
        &self,
        storage: &Storage,
        extra_dirs: &[PathBuf],
        recording_deleted: impl FnOnce(PathBuf),
    ) -> Result<Option<Deleted>, String> {
        let deleted = match self.form {
            Form::Video => instant_file::recycle_files(&self.path)?,
            Form::Export => return exports::recycle_file(&self.path).map(Some),
            Form::Project | Form::Screenshot => {
                let mut dirs = project_dirs(storage);
                dirs.extend_from_slice(extra_dirs);
                super::recycle_project_in(&dirs, &self.path)?
            }
        };
        if let Some(deleted) = &deleted
            && self.form != Form::Screenshot
        {
            recording_deleted(match deleted {
                Deleted::Project(project) => project.clone(),
                _ => self.path.clone(),
            });
        }
        Ok(deleted)
    }

    pub fn delete_for_good(&self) -> Result<(), String> {
        match self.form {
            Form::Video => instant_file::delete_files(&self.path),
            Form::Export => Err("exports are deleted from the library only".to_string()),
            Form::Project | Form::Screenshot => {
                super::delete_recording_directory_in(&super::known_recordings_dirs(), &self.path)
            }
        }
    }

    pub fn compress(
        &self,
        keep_only_compressed: impl FnOnce() -> bool,
        mut keep_going: impl FnMut(u64) -> bool,
    ) -> Result<u64, String> {
        let progress = |done: u64, total: u64| keep_going(done * 100 / total.max(1));
        if self.form.is_file() {
            return instant_file::compress(&self.path, keep_only_compressed, progress);
        }
        versions::compress(&self.path, progress)?;
        let saved = versions::video_versions(&self.path).map_or(0, VideoVersions::saved);
        if keep_only_compressed()
            && let Err(error) = versions::delete_original(&self.path)
        {
            tracing::warn!(path = %self.path.display(), "could not remove the original after compressing: {error}");
        }
        Ok(saved)
    }
}

fn follow_rename(storage: &Storage, recorded: Vec<(PathBuf, PathBuf)>, from: &Path, to: &Path) {
    let (old, new) = (instant_file::key(from), instant_file::key(to));
    if let Err(error) = folders::update(&storage.library_file(), |library| {
        library.retarget(&old, &new)
    }) {
        tracing::warn!(
            ?error,
            "Could not move the pins and folders to the new name"
        );
    }
    for (project, held) in recorded {
        if let Err(error) = frameever_utils::storage::retarget_export(&project, &held, to) {
            tracing::warn!(%error, project = %project.display(), "Could not update an export record");
        }
    }
}

#[cfg(test)]
mod tests;
