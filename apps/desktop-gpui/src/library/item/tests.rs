#[cfg(windows)]
use std::cell::RefCell;

use super::*;
use crate::library::tests::{storage_in, write_studio_bundle};

struct Shelf {
    dir: tempfile::TempDir,
    storage: Storage,
    project: PathBuf,
}

impl Shelf {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        for folder in ["Recordings", "Screenshots", "Exports", "Desktop"] {
            std::fs::create_dir_all(dir.path().join(folder)).unwrap();
        }
        let project = write_studio_bundle(&dir.path().join("Recordings"), "Demo", 1);
        Self {
            storage: storage_in(dir.path()),
            project,
            dir,
        }
    }

    fn file(&self, relative: &str) -> PathBuf {
        let path = relative
            .split('/')
            .fold(self.dir.path().to_path_buf(), |path, part| path.join(part));
        std::fs::write(&path, b"video").unwrap();
        path
    }

    fn screenshot(&self) -> PathBuf {
        let shot = write_studio_bundle(&self.dir.path().join("Screenshots"), "Shot", 1);
        std::fs::write(shot.join("original.png"), b"png").unwrap();
        shot
    }

    fn exported(&self, relative: &str) -> PathBuf {
        let path = self.file(relative);
        frameever_utils::storage::record_export(
            &self.project,
            &ExportRecord {
                path: path.clone(),
                format: "mp4".into(),
                codec: None,
                exported_at: 1,
            },
        )
        .unwrap();
        path
    }

    fn recorded(&self) -> Vec<PathBuf> {
        export_records(&self.project)
            .into_iter()
            .map(|record| record.path)
            .collect()
    }

    fn item(&self, path: &Path) -> Item {
        Item::find(&self.storage, path)
    }
}

#[test]
fn every_kind_of_item_is_told_apart_by_where_it_is_and_what_names_it() {
    let shelf = Shelf::new();
    let cases = [
        (shelf.project.clone(), Form::Project),
        (shelf.screenshot(), Form::Screenshot),
        (shelf.file("Recordings/Quick.mp4"), Form::Video),
        (shelf.exported("Recordings/Both.mp4"), Form::Video),
        (shelf.file("Exports/Share.mp4"), Form::Export),
        (shelf.file("Exports/Share.gif"), Form::Export),
        (shelf.exported("Desktop/Sent.mp4"), Form::Export),
        (shelf.file("Desktop/Stray.mp4"), Form::Video),
    ];
    for (path, form) in cases {
        assert_eq!(shelf.item(&path).form, form, "{}", path.display());
    }
}

#[test]
fn renaming_keeps_pins_folders_and_export_records_on_every_form() {
    for (relative, recorded) in [
        ("Recordings/Quick.mp4", false),
        ("Recordings/Both.mp4", true),
        ("Exports/Share.mp4", true),
        ("Desktop/Sent.mp4", true),
    ] {
        let shelf = Shelf::new();
        let path = if recorded {
            shelf.exported(relative)
        } else {
            shelf.file(relative)
        };
        let held = instant_file::key(&path);
        folders::update(&shelf.storage.library_file(), |file| {
            file.toggle_pins(std::slice::from_ref(&held));
            file.new_folder("Launch", std::slice::from_ref(&held));
        })
        .unwrap();

        let renamed = shelf
            .item(&path)
            .rename_in(&shelf.storage, "New: take")
            .unwrap();

        assert_eq!(renamed, path.with_file_name("New take.mp4"), "{relative}");
        assert!(renamed.is_file() && !path.exists(), "{relative}");
        let library = folders::load(&shelf.storage.library_file()).file;
        let now = instant_file::key(&renamed);
        assert!(library.is_pinned(&now) && !library.is_pinned(&held));
        assert_eq!(library.folders[0].members, [now]);
        let expected = if recorded { vec![renamed] } else { Vec::new() };
        assert_eq!(shelf.recorded(), expected, "{relative}");
    }

    let shelf = Shelf::new();
    let renamed = shelf
        .item(&shelf.project)
        .rename_in(&shelf.storage, "New take")
        .unwrap();
    assert_eq!(renamed, shelf.project);
}

#[test]
fn renaming_a_recording_takes_its_compressed_copy_along() {
    let shelf = Shelf::new();
    let path = shelf.file("Recordings/Quick.mp4");
    shelf.file("Recordings/Quick_compressed.mp4");

    shelf
        .item(&path)
        .rename_in(&shelf.storage, "Launch")
        .unwrap();

    let recordings = shelf.dir.path().join("Recordings");
    assert!(recordings.join("Launch.mp4").is_file());
    assert!(recordings.join("Launch_compressed.mp4").is_file());
}

#[cfg(windows)]
fn forget(paths: &[PathBuf]) {
    let binned: Vec<_> = trash::os_limited::list()
        .unwrap()
        .into_iter()
        .filter(|item| {
            paths
                .iter()
                .any(|path| resolved(path.parent().unwrap()) == resolved(&item.original_parent))
        })
        .collect();
    trash::os_limited::purge_all(binned).unwrap();
}

#[cfg(windows)]
#[test]
fn deleting_a_recording_tells_automations_and_deleting_anything_else_does_not() {
    let shelf = Shelf::new();
    let cases = [
        (shelf.project.clone(), true),
        (shelf.file("Recordings/Quick.mp4"), true),
        (shelf.screenshot(), false),
        (shelf.file("Exports/Share.mp4"), false),
        (shelf.exported("Desktop/Sent.mp4"), false),
    ]
    .map(|(path, tells)| (shelf.item(&path), tells));
    let paths: Vec<PathBuf> = cases.iter().map(|(item, _)| item.path.clone()).collect();
    for (item, tells) in cases {
        let path = &item.path;
        let told = RefCell::new(Vec::new());

        let deleted = item
            .recycle_whole(&shelf.storage, &[], |path| told.borrow_mut().push(path))
            .unwrap();

        assert!(deleted.is_some() && !path.exists(), "{}", path.display());
        let told: Vec<PathBuf> = told.into_inner();
        assert_eq!(told.len(), usize::from(tells), "{}", path.display());
        assert!(told.iter().all(|told| told.file_name() == path.file_name()));
    }
    forget(&paths);
}

#[cfg(windows)]
#[test]
fn a_recording_in_use_keeps_its_compressed_copy_until_the_whole_pair_can_go() {
    use std::os::windows::fs::OpenOptionsExt;
    let shelf = Shelf::new();
    let path = shelf.file("Recordings/Quick.mp4");
    let copy = shelf.file("Recordings/Quick_compressed.mp4");
    let item = shelf.item(&path);
    let reader = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0x3)
        .open(&path)
        .unwrap();

    let refused = item.recycle_whole(&shelf.storage, &[], |_| panic!("nothing was deleted"));

    assert!(refused.is_err());
    assert!(path.is_file() && copy.is_file());
    drop(reader);
    let deleted = item
        .recycle_whole(&shelf.storage, &[], |_| {})
        .unwrap()
        .unwrap();
    recycle::undo(&[deleted]).unwrap();
    assert!(path.is_file() && copy.is_file());
}
