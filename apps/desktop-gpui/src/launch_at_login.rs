pub const ARG: &str = "--launched-at-login";

pub fn launched() -> bool {
    launched_from(std::env::args())
}

fn launched_from(args: impl Iterator<Item = String>) -> bool {
    args.skip(1).any(|arg| arg == ARG)
}

pub fn enabled() -> bool {
    imp::enabled(&imp::Entry::user())
}

pub fn set(on: bool) -> Result<(), String> {
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    imp::set(&imp::Entry::user(), on, &executable)
}

pub fn sync() {
    let Ok(executable) = std::env::current_exe() else {
        return;
    };
    let entry = imp::Entry::user();
    if imp::enabled(&entry)
        && let Err(error) = imp::refresh(&entry, &executable)
    {
        tracing::warn!(%error, "could not refresh the launch at login entry");
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use std::path::Path;

    const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const APPROVED: &str =
        "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run";

    pub struct Entry {
        pub run: String,
        pub approved: String,
        pub name: String,
    }

    impl Entry {
        pub fn user() -> Self {
            Self {
                run: RUN.to_string(),
                approved: APPROVED.to_string(),
                name: crate::brand::APP_NAME.to_string(),
            }
        }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn command(executable: &Path) -> String {
        format!("\"{}\" {}", executable.display(), super::ARG)
    }

    fn read(key: &str, name: &str, flags: u32) -> Option<Vec<u8>> {
        use windows_sys::Win32::{
            Foundation::ERROR_SUCCESS,
            System::Registry::{HKEY_CURRENT_USER, RegGetValueW},
        };
        let key = wide(key);
        let name = wide(name);
        let mut buffer = vec![0_u8; 4096];
        let mut size = buffer.len() as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                flags,
                std::ptr::null_mut(),
                buffer.as_mut_ptr().cast(),
                &mut size,
            )
        };
        (status == ERROR_SUCCESS).then(|| {
            buffer.truncate(size as usize);
            buffer
        })
    }

    pub fn stored_command(entry: &Entry) -> Option<String> {
        use windows_sys::Win32::System::Registry::RRF_RT_REG_SZ;
        let bytes = read(&entry.run, &entry.name, RRF_RT_REG_SZ)?;
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .take_while(|unit| *unit != 0)
            .collect();
        Some(String::from_utf16_lossy(&units))
    }

    fn disabled_in_task_manager(entry: &Entry) -> bool {
        use windows_sys::Win32::System::Registry::RRF_RT_REG_BINARY;
        read(&entry.approved, &entry.name, RRF_RT_REG_BINARY)
            .and_then(|bytes| bytes.first().copied())
            .is_some_and(|state| state & 1 == 1)
    }

    pub fn enabled(entry: &Entry) -> bool {
        stored_command(entry).is_some() && !disabled_in_task_manager(entry)
    }

    fn delete(key: &str, name: &str) {
        use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteKeyValueW};
        let key = wide(key);
        let name = wide(name);
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) };
    }

    pub fn refresh(entry: &Entry, executable: &Path) -> Result<(), String> {
        let command = command(executable);
        if stored_command(entry).as_deref() == Some(command.as_str()) {
            return Ok(());
        }
        write(entry, &command)
    }

    fn write(entry: &Entry, command: &str) -> Result<(), String> {
        use windows_sys::Win32::{
            Foundation::ERROR_SUCCESS,
            System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW},
        };
        let key = wide(&entry.run);
        let name = wide(&entry.name);
        let value = wide(command);
        let status = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                REG_SZ,
                value.as_ptr().cast(),
                (value.len() * 2) as u32,
            )
        };
        if status == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!("registry write failed with code {status}"))
        }
    }

    pub fn set(entry: &Entry, on: bool, executable: &Path) -> Result<(), String> {
        delete(&entry.approved, &entry.name);
        if on {
            write(entry, &command(executable))
        } else {
            delete(&entry.run, &entry.name);
            Ok(())
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use std::path::{Path, PathBuf};

    pub struct Entry {
        pub plist: PathBuf,
        pub label: String,
    }

    impl Entry {
        pub fn user() -> Self {
            let home = std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default();
            let label = format!("{}.launch-at-login", crate::brand::APP_ID);
            Self {
                plist: home
                    .join("Library/LaunchAgents")
                    .join(format!("{label}.plist")),
                label,
            }
        }
    }

    fn escape(text: &str) -> String {
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    }

    pub fn contents(entry: &Entry, executable: &Path) -> String {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n\t<key>Label</key>\n\t<string>{}</string>\n\t<key>ProgramArguments</key>\n\t<array>\n\t\t<string>{}</string>\n\t\t<string>{}</string>\n\t</array>\n\t<key>RunAtLoad</key>\n\t<true/>\n</dict>\n</plist>\n",
            escape(&entry.label),
            escape(&executable.display().to_string()),
            super::ARG,
        )
    }

    pub fn enabled(entry: &Entry) -> bool {
        entry.plist.is_file()
    }

    pub fn refresh(entry: &Entry, executable: &Path) -> Result<(), String> {
        let wanted = contents(entry, executable);
        if std::fs::read_to_string(&entry.plist).is_ok_and(|current| current == wanted) {
            return Ok(());
        }
        set(entry, true, executable)
    }

    pub fn set(entry: &Entry, on: bool, executable: &Path) -> Result<(), String> {
        if !on {
            return match std::fs::remove_file(&entry.plist) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    Err(error.to_string())
                }
                _ => Ok(()),
            };
        }
        if let Some(dir) = entry.plist.parent() {
            std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
        }
        std::fs::write(&entry.plist, contents(entry, executable)).map_err(|error| error.to_string())
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
mod imp {
    use std::path::Path;

    pub struct Entry;

    impl Entry {
        pub fn user() -> Self {
            Self
        }
    }

    pub fn enabled(_: &Entry) -> bool {
        false
    }

    pub fn refresh(_: &Entry, _: &Path) -> Result<(), String> {
        Ok(())
    }

    pub fn set(_: &Entry, _: bool, _: &Path) -> Result<(), String> {
        Err("launch at login is not supported on this system".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_launch_at_login_argument_marks_a_login_launch() {
        let args = |list: &[&str]| list.iter().map(|arg| arg.to_string()).collect::<Vec<_>>();
        assert!(launched_from(args(&["FrameEver.exe", ARG]).into_iter()));
        assert!(!launched_from(args(&["FrameEver.exe"]).into_iter()));
        assert!(!launched_from(args(&[ARG]).into_iter()));
        assert!(!launched_from(
            args(&["FrameEver.exe", "frameever://record"]).into_iter()
        ));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn turning_it_on_writes_the_run_entry_and_off_removes_it() {
        use std::path::Path;
        let root = format!(
            "Software\\FrameEver-tests\\launch-at-login-{}",
            std::process::id()
        );
        let entry = imp::Entry {
            run: format!("{root}\\Run"),
            approved: format!("{root}\\Approved"),
            name: "FrameEver".to_string(),
        };
        let executable = Path::new("C:\\Program Files\\FrameEver\\FrameEver.exe");
        assert!(!imp::enabled(&entry));

        imp::set(&entry, true, executable).unwrap();
        assert!(imp::enabled(&entry));
        assert_eq!(
            imp::stored_command(&entry).as_deref(),
            Some("\"C:\\Program Files\\FrameEver\\FrameEver.exe\" --launched-at-login")
        );

        let moved = Path::new("D:\\Apps\\FrameEver\\FrameEver.exe");
        imp::refresh(&entry, moved).unwrap();
        assert_eq!(imp::stored_command(&entry), Some(imp::command(moved)));

        imp::set(&entry, false, executable).unwrap();
        assert!(!imp::enabled(&entry));
        assert_eq!(imp::stored_command(&entry), None);

        use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW};
        let key: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) };
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn an_entry_disabled_in_task_manager_reads_as_off() {
        use std::path::Path;
        use windows_sys::Win32::System::Registry::{
            HKEY_CURRENT_USER, REG_BINARY, RegDeleteTreeW, RegSetKeyValueW,
        };
        let root = format!(
            "Software\\FrameEver-tests\\launch-at-login-off-{}",
            std::process::id()
        );
        let entry = imp::Entry {
            run: format!("{root}\\Run"),
            approved: format!("{root}\\Approved"),
            name: "FrameEver".to_string(),
        };
        imp::set(&entry, true, Path::new("C:\\FrameEver.exe")).unwrap();
        let wide = |text: &str| {
            text.encode_utf16()
                .chain(std::iter::once(0))
                .collect::<Vec<u16>>()
        };
        let key = wide(&entry.approved);
        let name = wide(&entry.name);
        let disabled = [3_u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                REG_BINARY,
                disabled.as_ptr().cast(),
                disabled.len() as u32,
            )
        };
        assert!(!imp::enabled(&entry));

        imp::set(&entry, true, Path::new("C:\\FrameEver.exe")).unwrap();
        assert!(imp::enabled(&entry));

        let root = wide(&root);
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, root.as_ptr()) };
    }
}
