use std::{
    io,
    path::{Path, PathBuf},
};

use crate::app_icon;

pub const EXTENSION: &str = "mp4";
pub const COMPRESSED_SUFFIX: &str = "_compressed";
const PUBLISH_MARKER: &str = ".publish-as-file";

pub fn mark_for_publishing(workspace: &Path) -> io::Result<()> {
    std::fs::write(workspace.join(PUBLISH_MARKER), b"")
}

pub fn is_marked_for_publishing(workspace: &Path) -> bool {
    workspace.join(PUBLISH_MARKER).is_file()
}

pub fn has_video_extension(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(EXTENSION))
}

fn stem(path: &Path) -> Option<&str> {
    path.file_stem().and_then(|stem| stem.to_str())
}

pub fn is_compressed_name(path: &Path) -> bool {
    has_video_extension(path)
        && stem(path).is_some_and(|stem| {
            stem.strip_suffix(COMPRESSED_SUFFIX)
                .is_some_and(|original| !original.is_empty())
        })
}

pub fn compressed_sibling(path: &Path) -> PathBuf {
    let stem = stem(path).unwrap_or_default();
    path.with_file_name(format!("{stem}{COMPRESSED_SUFFIX}.{EXTENSION}"))
}

pub fn original_of(compressed: &Path) -> Option<PathBuf> {
    let original = stem(compressed)?.strip_suffix(COMPRESSED_SUFFIX)?;
    (!original.is_empty()).then(|| compressed.with_file_name(format!("{original}.{EXTENSION}")))
}

fn is_hidden(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with('.'))
}

pub fn is_instant_file(path: &Path) -> bool {
    has_video_extension(path)
        && !is_hidden(path)
        && path
            .metadata()
            .is_ok_and(|meta| meta.is_file() && meta.len() > 0)
        && !original_of(path).is_some_and(|original| original.is_file())
}

pub fn files_in(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| is_instant_file(path))
        .collect()
}

pub fn unused_path(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(format!("{name}.{EXTENSION}"));
    if !first.exists() {
        return first;
    }
    (2..)
        .map(|attempt| dir.join(format!("{name} ({attempt}).{EXTENSION}")))
        .find(|candidate| !candidate.exists())
        .unwrap_or(first)
}

pub fn publish(workspace: &Path, video: &Path, name: &str) -> io::Result<PathBuf> {
    let parent = workspace
        .parent()
        .ok_or_else(|| io::Error::other("the recording has no folder to publish into"))?;
    let name = name.trim();
    let name = if name.is_empty() {
        crate::brand::DEFAULT_RECORDING_NAME
    } else {
        name
    };
    if let Ok(icon) = std::fs::read(workspace.join(app_icon::IN_PROJECT))
        && app_icon::attached(video).is_none()
        && let Err(error) = app_icon::attach(video, &icon)
    {
        tracing::debug!(%error, "could not keep the recorded app's icon in the video");
    }
    let mut published = unused_path(parent, name);
    loop {
        match claim(video, &published) {
            Ok(()) => break,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                published = unused_path(parent, name);
            }
            Err(error) => return Err(error),
        }
    }
    if let Err(error) = std::fs::remove_dir_all(workspace) {
        tracing::warn!(%error, workspace = %workspace.display(), "Could not remove the recording workspace after publishing it");
    }
    Ok(published)
}

fn claim(video: &Path, destination: &Path) -> io::Result<()> {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)?;
    std::fs::rename(video, destination).inspect_err(|_| {
        if let Err(error) = std::fs::remove_file(destination) {
            tracing::debug!(%error, "no placeholder to remove");
        }
    })
}

pub fn rename(path: &Path, name: &str) -> io::Result<PathBuf> {
    let renamed = path.with_file_name(format!("{name}.{EXTENSION}"));
    if renamed == path {
        return Ok(renamed);
    }
    let sibling = compressed_sibling(path);
    let renamed_sibling = compressed_sibling(&renamed);
    if renamed.exists() || (sibling.is_file() && renamed_sibling.exists()) {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{} already exists", renamed.display()),
        ));
    }
    std::fs::rename(path, &renamed)?;
    if sibling.is_file()
        && let Err(error) = std::fs::rename(&sibling, &renamed_sibling)
    {
        if let Err(undo) = std::fs::rename(&renamed, path) {
            tracing::warn!(%undo, "could not put a renamed recording back");
        }
        return Err(error);
    }
    Ok(renamed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn publishing_moves_the_video_out_and_removes_the_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = dir.path().join("Demo.ever");
        std::fs::create_dir_all(workspace.join("content")).unwrap();
        let muxed = video(&workspace.join("content"), "output.mp4", b"video");

        let published = publish(&workspace, &muxed, "Demo").unwrap();

        assert_eq!(published, dir.path().join("Demo.mp4"));
        assert_eq!(std::fs::read(&published).unwrap(), b"video");
        assert!(!workspace.exists());
    }

    #[test]
    fn publishing_keeps_the_recorded_apps_icon_through_a_rename() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = dir.path().join("Demo.ever");
        std::fs::create_dir_all(workspace.join("content")).unwrap();
        std::fs::create_dir_all(workspace.join("screenshots")).unwrap();
        std::fs::write(workspace.join(app_icon::IN_PROJECT), b"icon").unwrap();
        let muxed = video(&workspace.join("content"), "output.mp4", b"video");

        let published = publish(&workspace, &muxed, "Demo").unwrap();
        let renamed = rename(&published, "New").unwrap();

        assert_eq!(app_icon::attached(&renamed).as_deref(), Some(&b"icon"[..]));
    }

    #[test]
    fn a_taken_name_gets_a_numbered_suffix() {
        let dir = tempfile::tempdir().unwrap();
        video(dir.path(), "Demo.mp4", b"earlier");
        video(dir.path(), "Demo (2).mp4", b"earlier too");
        let workspace = dir.path().join("Demo.ever");
        std::fs::create_dir_all(workspace.join("content")).unwrap();
        let muxed = video(&workspace.join("content"), "output.mp4", b"new");

        let published = publish(&workspace, &muxed, "Demo").unwrap();

        assert_eq!(published, dir.path().join("Demo (3).mp4"));
        assert_eq!(
            std::fs::read(dir.path().join("Demo.mp4")).unwrap(),
            b"earlier"
        );
    }

    #[test]
    fn a_publish_that_cannot_move_the_video_keeps_the_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = dir.path().join("Demo.ever");
        std::fs::create_dir_all(&workspace).unwrap();

        assert!(publish(&workspace, &workspace.join("missing.mp4"), "Demo").is_err());

        assert!(workspace.is_dir());
        assert!(!dir.path().join("Demo.mp4").exists());
    }

    #[test]
    fn only_loose_videos_are_listed_and_a_compressed_copy_joins_its_original() {
        let dir = tempfile::tempdir().unwrap();
        video(dir.path(), "Pair.mp4", b"a");
        video(dir.path(), "Pair_compressed.mp4", b"b");
        video(dir.path(), "Alone_compressed.mp4", b"c");
        video(dir.path(), ".staging.mp4", b"d");
        video(dir.path(), "Empty.mp4", b"");
        video(dir.path(), "notes.txt", b"e");
        std::fs::create_dir(dir.path().join("Folder.mp4")).unwrap();

        let mut names: Vec<_> = files_in(dir.path())
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        names.sort();

        assert_eq!(names, ["Alone_compressed.mp4", "Pair.mp4"]);
    }

    #[test]
    fn renaming_moves_the_compressed_copy_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let original = video(dir.path(), "Old.mp4", b"a");
        video(dir.path(), "Old_compressed.mp4", b"b");

        let renamed = rename(&original, "New").unwrap();

        assert_eq!(renamed, dir.path().join("New.mp4"));
        assert_eq!(
            std::fs::read(dir.path().join("New_compressed.mp4")).unwrap(),
            b"b"
        );
        assert!(!dir.path().join("Old.mp4").exists());
        assert!(!dir.path().join("Old_compressed.mp4").exists());
    }

    #[test]
    fn renaming_onto_an_existing_file_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let original = video(dir.path(), "Old.mp4", b"a");
        video(dir.path(), "Taken.mp4", b"b");

        assert!(rename(&original, "Taken").is_err());

        assert_eq!(std::fs::read(&original).unwrap(), b"a");
        assert_eq!(std::fs::read(dir.path().join("Taken.mp4")).unwrap(), b"b");
    }

    #[test]
    fn compressed_names_map_back_to_their_original() {
        let compressed = Path::new("Recordings/Demo_compressed.mp4");
        assert!(is_compressed_name(compressed));
        assert_eq!(
            original_of(compressed),
            Some(PathBuf::from("Recordings/Demo.mp4"))
        );
        assert_eq!(
            compressed_sibling(Path::new("Recordings/Demo.mp4")),
            compressed
        );
        assert!(!is_compressed_name(Path::new("_compressed.mp4")));
    }
}
