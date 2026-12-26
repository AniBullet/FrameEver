use std::{
    collections::HashSet,
    os::windows::fs::{MetadataExt as _, OpenOptionsExt as _},
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
};

use frameever_utils::{brand::PROJECT_EXTENSION, storage::FOLDER_LOOK_FILE_NAME};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM, SetFileAttributesW,
};

use super::url_scheme::{
    is_installed_executable, read_user_registry_string, wide_null, write_user_registry_string,
};
use crate::i18n::t;

const PROJECT_ICON: u32 = 2;
const STORAGE_ICON: u32 = 3;
const MENU_KEY: &str = r"Software\Classes\Directory\shell\FrameEver";

static DRESSED: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(Default::default);

pub fn dress<'a>(
    kept_in: impl IntoIterator<Item = &'a Path>,
    projects: impl IntoIterator<Item = &'a Path>,
) {
    let Some(executable) = std::env::current_exe()
        .ok()
        .filter(|executable| is_installed_executable(executable))
    else {
        return;
    };
    let executable = portable(&executable);
    let storage = kept_in
        .into_iter()
        .filter_map(storage_folder)
        .map(|folder| (folder, STORAGE_ICON));
    let projects = projects
        .into_iter()
        .filter(|project| project.extension() == Some(PROJECT_EXTENSION.as_ref()))
        .map(|project| (project, PROJECT_ICON));
    let mut dressed = DRESSED.lock().unwrap_or_else(|error| error.into_inner());
    for (folder, icon) in storage.chain(projects) {
        if dressed.insert(folder.to_path_buf())
            && let Err(error) = dress_one(folder, &look(&executable, icon))
        {
            tracing::debug!(%error, "could not give a folder its icon");
        }
    }
}

fn storage_folder(kept_in: &Path) -> Option<&Path> {
    kept_in
        .parent()
        .filter(|folder| folder.file_name().is_some())
}

fn portable(executable: &Path) -> String {
    ["LOCALAPPDATA", "ProgramFiles", "USERPROFILE"]
        .into_iter()
        .find_map(|name| {
            let root = std::env::var_os(name).filter(|root| !root.is_empty())?;
            let rest = executable.strip_prefix(root).ok()?;
            Some(format!("%{name}%\\{}", rest.display()))
        })
        .unwrap_or_else(|| executable.display().to_string())
}

fn look(executable: &str, icon: u32) -> String {
    format!("[.ShellClassInfo]\r\nIconResource={executable},-{icon}\r\n")
}

fn encoded(look: &str) -> Vec<u8> {
    std::iter::once(0xfeff)
        .chain(look.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect()
}

fn is_ours(bytes: &[u8]) -> bool {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect();
    String::from_utf16_lossy(&units).contains(concat!(crate::brand::app_name!(), ".exe,-"))
}

fn dress_one(target: &Path, look: &str) -> std::io::Result<()> {
    let folder = target.metadata()?;
    if !folder.is_dir() {
        return Ok(());
    }
    let path = target.join(FOLDER_LOOK_FILE_NAME);
    let wanted = encoded(look);
    let current = match std::fs::read(&path) {
        Ok(bytes) if !is_ours(&bytes) => return Ok(()),
        Ok(bytes) => bytes == wanted,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(error) => return Err(error),
    };
    if !current {
        use std::io::Write as _;
        std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .attributes(FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM)
            .open(&path)?
            .write_all(&wanted)?;
    }
    let attributes = folder.file_attributes();
    if attributes & FILE_ATTRIBUTE_SYSTEM == 0 {
        let wide = wide_null(target.as_os_str());
        if unsafe { SetFileAttributesW(wide.as_ptr(), attributes | FILE_ATTRIBUTE_SYSTEM) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
    } else if current {
        return Ok(());
    }
    refresh(target);
    Ok(())
}

fn refresh(target: &Path) {
    use windows_sys::Win32::UI::Shell::{SHCNE_UPDATEITEM, SHCNF_PATHW, SHChangeNotify};
    let wide = wide_null(target.as_os_str());
    unsafe {
        SHChangeNotify(
            SHCNE_UPDATEITEM as i32,
            SHCNF_PATHW,
            wide.as_ptr().cast(),
            std::ptr::null(),
        )
    };
}

pub(super) fn offer_opening(executable: &Path) -> Result<(), String> {
    let (key, label) = (MENU_KEY, t!("Open with FrameEver"));
    let executable = executable.display();
    let command_key = format!("{key}\\command");
    let command = format!("\"{executable}\" \"%1\"");
    if read_user_registry_string(&command_key).as_deref() == Some(command.as_str())
        && read_user_registry_string(key).as_deref() == Some(label)
    {
        return Ok(());
    }
    write_user_registry_string(
        key,
        Some("AppliesTo"),
        &format!("System.FileName:\"*.{PROJECT_EXTENSION}\""),
    )?;
    write_user_registry_string(key, Some("Icon"), &format!("\"{executable}\",0"))?;
    write_user_registry_string(key, None, label)?;
    write_user_registry_string(&command_key, None, &command)
}

#[cfg(test)]
pub fn give_test_folder_its_icon(project: &Path) {
    dress_one(project, &look("C:\\FrameEver.exe", PROJECT_ICON)).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(root: &Path) -> PathBuf {
        let project = root.join("演示.ever");
        std::fs::create_dir(&project).unwrap();
        std::fs::write(project.join("frameever.json"), "{}").unwrap();
        project
    }

    #[test]
    fn a_dressed_project_is_marked_for_the_shell_and_still_edited_renamed_and_deleted() {
        let root = tempfile::tempdir().unwrap();
        let project = project(root.path());
        dress_one(&project, &look("C:\\FrameEver.exe", PROJECT_ICON)).unwrap();
        dress_one(&project, &look("D:\\FrameEver.exe", PROJECT_ICON)).unwrap();

        let ini = project.join(FOLDER_LOOK_FILE_NAME);
        assert_eq!(
            std::fs::read(&ini).unwrap(),
            encoded(&look("D:\\FrameEver.exe", PROJECT_ICON))
        );
        let hidden = FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM;
        assert_eq!(ini.metadata().unwrap().file_attributes() & hidden, hidden);
        assert_ne!(
            project.metadata().unwrap().file_attributes() & FILE_ATTRIBUTE_SYSTEM,
            0
        );
        assert!(!project.metadata().unwrap().permissions().readonly());
        std::fs::write(project.join("frameever.json"), "{\"a\":1}").unwrap();
        std::fs::create_dir(project.join("content")).unwrap();
        let renamed = root.path().join("Renamed.ever");
        std::fs::rename(&project, &renamed).unwrap();
        std::fs::remove_dir_all(&renamed).unwrap();
        assert!(!renamed.exists());
    }

    #[test]
    fn a_look_someone_else_gave_the_folder_is_left_alone() {
        let root = tempfile::tempdir().unwrap();
        let project = project(root.path());
        let ini = project.join(FOLDER_LOOK_FILE_NAME);
        std::fs::write(&ini, "[.ShellClassInfo]\r\nIconResource=mine.ico,0\r\n").unwrap();
        let kept = std::fs::read(&ini).unwrap();

        dress_one(&project, &look("C:\\FrameEver.exe", PROJECT_ICON)).unwrap();

        assert_eq!(std::fs::read(&ini).unwrap(), kept);
    }

    #[test]
    fn the_storage_folder_gets_its_own_icon_over_the_app_icon_and_a_drive_gets_none() {
        let root = tempfile::tempdir().unwrap();
        let storage = root.path().join("FrameEver");
        let recordings = storage.join("Recordings");
        std::fs::create_dir_all(&recordings).unwrap();
        let kept = look("C:\\FrameEver.exe", STORAGE_ICON);

        assert_eq!(storage_folder(&recordings), Some(storage.as_path()));
        assert_eq!(storage_folder(Path::new("E:\\Recordings")), None);
        dress_one(&storage, &look("C:\\FrameEver.exe", 1)).unwrap();
        dress_one(&storage, &kept).unwrap();

        assert_eq!(
            std::fs::read(storage.join(FOLDER_LOOK_FILE_NAME)).unwrap(),
            encoded(&kept)
        );
        assert_ne!(kept, look("C:\\FrameEver.exe", PROJECT_ICON));
        std::fs::create_dir(storage.join("Exports")).unwrap();
    }

    #[test]
    fn the_icon_path_names_no_user() {
        let local = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap());
        assert_eq!(
            portable(&local.join("FrameEver\\FrameEver.exe")),
            "%LOCALAPPDATA%\\FrameEver\\FrameEver.exe"
        );
        assert_eq!(portable(Path::new("D:\\A\\F.exe")), "D:\\A\\F.exe");
    }
}
