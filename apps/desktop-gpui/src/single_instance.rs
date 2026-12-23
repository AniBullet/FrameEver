use std::path::{Path, PathBuf};

#[cfg(windows)]
static INSTANCE_MUTEX: std::sync::OnceLock<usize> = std::sync::OnceLock::new();

#[cfg(target_os = "macos")]
static INSTANCE_LOCK: std::sync::OnceLock<MacInstanceLock> = std::sync::OnceLock::new();

const MAX_FORWARDED_DEEP_LINK_BYTES: usize = 1024 * 1024;

#[cfg(any(windows, target_os = "macos", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ForwardingEndpoint {
    pid: u32,
    port: u16,
    secret: u64,
}

#[cfg(any(windows, target_os = "macos", test))]
#[derive(Debug, PartialEq, Eq)]
enum ForwardedRequest {
    DeepLink(String),
    #[cfg(any(windows, target_os = "macos"))]
    Reopen,
    #[cfg(any(windows, target_os = "macos"))]
    Control(crate::instance_control::Control),
    #[cfg(any(windows, target_os = "macos"))]
    Update(frameever_utils::update_request::UpdateRequest),
    #[cfg(any(windows, target_os = "macos"))]
    App(frameever_utils::app_request::AppRequest),
}

#[cfg(any(windows, target_os = "macos"))]
const REOPEN_ACK: u8 = 1;

fn pidfile() -> PathBuf {
    crate::store::app_data_dir().join(crate::instance_control::PIDFILE_NAME)
}

pub fn acquire() {
    let path = pidfile();
    #[cfg(target_os = "macos")]
    {
        let lock = match acquire_macos_instance(
            &path,
            std::env::args().skip(1),
            activate_macos_instance,
        ) {
            Ok(Some(lock)) => lock,
            Ok(None) => crate::startup::exit(0),
            Err(error) => crate::startup::fail(format!(
                "Could not acquire the FrameEver instance lock: {error}"
            )),
        };
        if INSTANCE_LOCK.set(lock).is_err() {
            crate::startup::fail("The FrameEver instance lock was initialized twice.");
        }
        if let Err(error) = publish_macos_pidfile(&path) {
            crate::startup::fail(format!(
                "Could not publish the FrameEver instance pidfile: {error}"
            ));
        }
    }
    #[cfg(windows)]
    let _launch_lock = acquire_windows_instance(&path);
    #[cfg(not(target_os = "macos"))]
    {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).ok();
        }
        if let Err(error) = std::fs::write(&path, std::process::id().to_string()) {
            tracing::warn!(%error, "could not write the instance pidfile");
        }
    }

    #[cfg(target_os = "macos")]
    if let Err(error) = start_deep_link_forwarding(&path) {
        crate::startup::fail(format!(
            "Could not start FrameEver deep-link forwarding: {error}"
        ));
    }
}

#[cfg(unix)]
fn is_cap_gpui(pid: i32) -> bool {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::ffi::OsStrExt;

        let mut buffer = [0_u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        let length =
            unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
        length > 0
            && buffer
                .split(|byte| *byte == 0)
                .next()
                .is_some_and(|path| is_gpui_image(Path::new(std::ffi::OsStr::from_bytes(path))))
    }
}

fn is_gpui_image(path: &Path) -> bool {
    #[cfg(windows)]
    const IMAGE_NAMES: [&str; 2] = [
        concat!(crate::brand::app_name!(), ".exe"),
        "frameever-gpui.exe",
    ];
    #[cfg(not(windows))]
    const IMAGE_NAMES: [&str; 2] = [crate::brand::app_name!(), "frameever-gpui"];

    let Some(name) = path.file_name().and_then(std::ffi::OsStr::to_str) else {
        return false;
    };
    IMAGE_NAMES
        .iter()
        .any(|image| name.eq_ignore_ascii_case(image))
}

#[cfg(target_os = "macos")]
struct MacInstanceLock {
    file: std::fs::File,
    owner_pid: libc::pid_t,
}

#[cfg(target_os = "macos")]
impl MacInstanceLock {
    fn acquire(path: &Path) -> std::io::Result<Option<Self>> {
        use std::os::{
            fd::AsRawFd,
            unix::fs::{MetadataExt, OpenOptionsExt},
        };

        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK)
            .open(path)?;
        let metadata = file.metadata()?;
        if !metadata.is_file()
            || metadata.nlink() != 1
            || metadata.uid() != unsafe { libc::geteuid() }
            || metadata.mode() & 0o077 != 0
        {
            return Err(std::io::Error::other(
                "The FrameEver instance lock is not a private file",
            ));
        }
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            let error = std::io::Error::last_os_error();
            return if error.kind() == std::io::ErrorKind::WouldBlock {
                Ok(None)
            } else {
                Err(error)
            };
        }
        let current = path.symlink_metadata()?;
        if !current.is_file() || current.dev() != metadata.dev() || current.ino() != metadata.ino()
        {
            return Err(std::io::Error::other("The FrameEver instance lock changed"));
        }
        Ok(Some(Self {
            file,
            owner_pid: unsafe { libc::getpid() },
        }))
    }
}

#[cfg(target_os = "macos")]
impl Drop for MacInstanceLock {
    fn drop(&mut self) {
        use std::os::fd::AsRawFd;

        // A fork child must not unlock its parent's shared file description.
        if self.owner_pid == unsafe { libc::getpid() }
            && unsafe { libc::flock(self.file.as_raw_fd(), libc::LOCK_UN) } != 0
        {
            tracing::warn!(error = %std::io::Error::last_os_error(), "Could not release the FrameEver instance lock");
        }
    }
}

#[cfg(target_os = "macos")]
fn read_macos_instance_file(path: &Path) -> std::io::Result<String> {
    use std::{io::Read, os::unix::fs::OpenOptionsExt};

    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > 128 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Invalid FrameEver instance metadata",
        ));
    }
    let mut bytes = Vec::new();
    file.take(129).read_to_end(&mut bytes)?;
    if bytes.len() > 128 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "FrameEver instance metadata changed",
        ));
    }
    String::from_utf8(bytes).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Invalid FrameEver instance metadata encoding",
        )
    })
}

#[cfg(target_os = "macos")]
fn macos_instance_pid(path: &Path) -> std::io::Result<Option<u32>> {
    let raw = match read_macos_instance_file(path) {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    Ok(raw
        .trim()
        .parse::<i32>()
        .ok()
        .filter(|pid| *pid > 0 && *pid != std::process::id() as i32 && is_cap_gpui(*pid))
        .map(|pid| pid as u32))
}

#[cfg(target_os = "macos")]
fn acquire_macos_instance(
    path: &Path,
    arguments: impl Iterator<Item = String>,
    activate: impl FnOnce(u32),
) -> std::io::Result<Option<MacInstanceLock>> {
    let lock = MacInstanceLock::acquire(&path.with_extension("lock"))?;
    let mut incumbent = macos_instance_pid(path)?;
    if lock.is_none() {
        for _ in 0..40 {
            if incumbent.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
            incumbent = macos_instance_pid(path)?;
        }
    }
    if let Some(pid) = incumbent {
        if let Err(error) = forward_macos_deep_links(path, pid, arguments) {
            tracing::warn!(pid, %error, "Could not forward to FrameEver; the existing instance remains unchanged");
        }
        if macos_instance_pid(path)? == Some(pid) {
            activate(pid);
        }
        return Ok(None);
    }
    if lock.is_none() {
        tracing::warn!("FrameEver is still starting; the existing instance remains unchanged");
    }
    Ok(lock)
}

#[cfg(target_os = "macos")]
fn publish_macos_pidfile(path: &Path) -> std::io::Result<()> {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};

    let temporary_path = path.with_extension(format!("pid.{}.tmp", crate::store::new_uuid_v4()));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temporary_path)?;
    let result = write!(file, "{}", std::process::id())
        .and_then(|()| std::fs::rename(&temporary_path, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary_path);
    }
    result
}

#[cfg(target_os = "macos")]
fn forward_macos_deep_links(
    path: &Path,
    pid: u32,
    arguments: impl Iterator<Item = String>,
) -> std::io::Result<()> {
    let urls = arguments
        .filter(|argument| is_forwardable_deep_link(argument))
        .take(33)
        .collect::<Vec<_>>();
    if urls.len() > 32 {
        return Err(std::io::Error::other(
            "Too many forwarded FrameEver deep links",
        ));
    }
    let started = std::time::Instant::now();
    let timeout = std::time::Duration::from_secs(2);
    let endpoint = loop {
        if let Some(endpoint) = read_macos_forwarding_endpoint(&path.with_extension("ipc"), pid)? {
            break endpoint;
        }
        let remaining = forwarding_time_remaining(started, timeout)?;
        std::thread::sleep(remaining.min(std::time::Duration::from_millis(50)));
    };
    for url in urls
        .iter()
        .map(|url| Some(url.as_str()))
        .chain(urls.is_empty().then_some(None))
    {
        if macos_instance_pid(path)? != Some(pid) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotConnected,
                "The FrameEver instance changed before forwarding",
            ));
        }
        send_macos_forwarded_request(endpoint, url, started, timeout)?;
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn read_macos_forwarding_endpoint(
    path: &Path,
    pid: u32,
) -> std::io::Result<Option<ForwardingEndpoint>> {
    use std::{
        io::Read,
        os::unix::fs::{MetadataExt, OpenOptionsExt},
    };

    let file = match std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let metadata = file.metadata()?;
    if !metadata.is_file()
        || metadata.len() > 128
        || metadata.nlink() != 1
        || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.mode() & 0o077 != 0
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "FrameEver endpoint is not private owner metadata",
        ));
    }
    let mut contents = String::new();
    file.take(129).read_to_string(&mut contents)?;
    if contents.len() > 128 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "FrameEver endpoint changed",
        ));
    }
    Ok(parse_forwarding_endpoint(&contents).filter(|endpoint| endpoint.pid == pid))
}

#[cfg(target_os = "macos")]
fn forwarding_time_remaining(
    started: std::time::Instant,
    timeout: std::time::Duration,
) -> std::io::Result<std::time::Duration> {
    timeout
        .checked_sub(started.elapsed())
        .filter(|remaining| !remaining.is_zero())
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "FrameEver forwarding timed out",
            )
        })
}

#[cfg(target_os = "macos")]
fn send_macos_forwarded_request(
    endpoint: ForwardingEndpoint,
    url: Option<&str>,
    started: std::time::Instant,
    timeout: std::time::Duration,
) -> std::io::Result<()> {
    use std::io::{Read, Write};

    let address = std::net::SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, endpoint.port));
    let mut stream = std::net::TcpStream::connect_timeout(
        &address,
        forwarding_time_remaining(started, timeout)?,
    )?;
    stream.set_nonblocking(true)?;
    let bytes = url.unwrap_or_default().as_bytes();
    let mut payload = Vec::with_capacity(12 + bytes.len());
    payload.extend_from_slice(&endpoint.secret.to_be_bytes());
    payload.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    payload.extend_from_slice(bytes);
    let mut pending = payload.as_slice();
    while !pending.is_empty() {
        let remaining = forwarding_time_remaining(started, timeout)?;
        match stream.write(pending) {
            Ok(0) => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::WriteZero,
                    "FrameEver closed its forwarding connection",
                ));
            }
            Ok(written) => pending = &pending[written..],
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(remaining.min(std::time::Duration::from_millis(5)))
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    if url.is_none() {
        let mut acknowledgment = [0_u8; 1];
        loop {
            let remaining = forwarding_time_remaining(started, timeout)?;
            match stream.read(&mut acknowledgment) {
                Ok(1) if acknowledgment[0] == REOPEN_ACK => break,
                Ok(_) => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "FrameEver did not acknowledge the reopen request",
                    ));
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(remaining.min(std::time::Duration::from_millis(5)))
                }
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
    }
    Ok(())
}

#[cfg(any(windows, target_os = "macos"))]
fn acknowledge_reopen(
    writer: &mut impl std::io::Write,
    enqueue: impl FnOnce() -> bool,
) -> std::io::Result<()> {
    if !enqueue() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::BrokenPipe,
            "FrameEver could not queue the reopen request",
        ));
    }
    writer.write_all(&[REOPEN_ACK])
}

#[cfg(target_os = "macos")]
fn activate_macos_instance(pid: u32) {
    use objc2::{class, msg_send, runtime::AnyObject};

    unsafe {
        let instance: *mut AnyObject = msg_send![class!(NSRunningApplication), runningApplicationWithProcessIdentifier: pid as i32];
        if !instance.is_null() {
            let _: bool = msg_send![instance, activateWithOptions: 1_usize << 1];
        }
    }
}

#[cfg(windows)]
fn acquire_windows_instance(path: &Path) -> WindowsLaunchLock {
    use std::hash::{Hash, Hasher};
    use windows_sys::Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError},
        System::Threading::CreateMutexW,
    };

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut hasher);
    let profile = format!("{:016x}", hasher.finish());
    let launch_lock = match lock_windows_launch(&format!("Local\\FrameEverLaunch-{profile}")) {
        Ok(lock) => lock,
        Err(error) => crate::startup::fail(format!(
            "Could not acquire the FrameEver launch lock: {error}"
        )),
    };
    let name = format!("Local\\FrameEver-{profile}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect::<Vec<_>>();

    let mut confirmed = None;
    let mut ended = None;
    let mutex = loop {
        let mutex = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        let last_error = unsafe { GetLastError() };
        if mutex.is_null() {
            crate::startup::fail(format!(
                "Could not create the FrameEver instance mutex (Windows error {last_error})."
            ));
        }
        if last_error != ERROR_ALREADY_EXISTS {
            break mutex;
        }

        let handed_off = hand_off_to_windows_instance(path);
        let _ = unsafe { CloseHandle(mutex) };
        let pid = match handed_off {
            Ok(()) => crate::startup::exit(0),
            Err(Some(pid)) => pid,
            Err(None) => crate::startup::fail(crate::i18n::t!(
                "Another copy of FrameEver is running but couldn't be reached. End FrameEver in Task Manager, then open it again."
            )),
        };
        match takeover_step(pid, confirmed, ended) {
            TakeoverStep::Ask => {
                tracing::warn!(pid, "the running FrameEver is not responding");
                if !crate::startup::confirm_quit_unresponsive() {
                    crate::startup::exit(0);
                }
                confirmed = Some(pid);
            }
            TakeoverStep::End => {
                match end_windows_process(pid) {
                    Ok(()) => tracing::info!(pid, "ended the unresponsive FrameEver"),
                    Err(error) => {
                        tracing::warn!(pid, %error, "could not end the unresponsive FrameEver")
                    }
                }
                ended = Some(pid);
            }
            TakeoverStep::GiveUp => crate::startup::fail(crate::i18n::t!(
                "Couldn't quit the FrameEver that isn't responding (process {pid}). Restart your computer, then open FrameEver again.",
                pid = pid
            )),
        }
    };

    if INSTANCE_MUTEX.set(mutex as usize).is_err() {
        let _ = unsafe { CloseHandle(mutex) };
        crate::startup::fail("The FrameEver instance mutex was initialized twice.");
    }

    if let Err(error) = start_deep_link_forwarding(path) {
        crate::startup::fail(format!(
            "Could not start FrameEver deep-link forwarding: {error}"
        ));
    }
    launch_lock
}

#[cfg(windows)]
struct WindowsLaunchLock(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl Drop for WindowsLaunchLock {
    fn drop(&mut self) {
        use windows_sys::Win32::{Foundation::CloseHandle, System::Threading::ReleaseMutex};

        unsafe {
            ReleaseMutex(self.0);
            CloseHandle(self.0);
        }
    }
}

#[cfg(windows)]
fn lock_windows_launch(name: &str) -> std::io::Result<WindowsLaunchLock> {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, WAIT_ABANDONED, WAIT_OBJECT_0},
        System::Threading::{CreateMutexW, INFINITE, WaitForSingleObject},
    };

    let name = name
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect::<Vec<_>>();
    let mutex = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if mutex.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    match unsafe { WaitForSingleObject(mutex, INFINITE) } {
        WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(WindowsLaunchLock(mutex)),
        _ => {
            let error = std::io::Error::last_os_error();
            let _ = unsafe { CloseHandle(mutex) };
            Err(error)
        }
    }
}

#[cfg(any(windows, test))]
#[derive(Debug, PartialEq, Eq)]
enum TakeoverStep {
    Ask,
    End,
    GiveUp,
}

#[cfg(any(windows, test))]
fn takeover_step(pid: u32, confirmed: Option<u32>, ended: Option<u32>) -> TakeoverStep {
    if ended == Some(pid) {
        TakeoverStep::GiveUp
    } else if confirmed == Some(pid) {
        TakeoverStep::End
    } else {
        TakeoverStep::Ask
    }
}

#[cfg(windows)]
const WINDOW_RESPONSE_TIMEOUT_MS: u32 = 5000;

#[cfg(windows)]
fn hand_off_to_windows_instance(path: &Path) -> Result<(), Option<u32>> {
    let mut identified = None;
    for _ in 0..40 {
        identified = windows_instance_pid(path);
        if identified.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let Some(pid) = identified else {
        return Err(None);
    };
    tracing::info!(pid, "FrameEver is already running; bringing it forward");
    if forward_windows_deep_links(path, pid) {
        activate_windows_instance(pid);
        return Ok(());
    }
    let reopened = reopen_windows_instance(path, pid)
        .inspect_err(|error| tracing::warn!(%error, "could not reopen the running FrameEver"))
        .is_ok();
    match windows_instance_window(pid) {
        Some(window) if windows_window_responds(window) => {
            if !reopened {
                activate_windows_window(window);
            }
            Ok(())
        }
        Some(_) => Err(Some(pid)),
        None if reopened => Ok(()),
        None => Err(Some(pid)),
    }
}

#[cfg(windows)]
fn windows_window_responds(window: windows_sys::Win32::Foundation::HWND) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_NULL,
    };

    let mut result = 0;
    unsafe {
        SendMessageTimeoutW(
            window,
            WM_NULL,
            0,
            0,
            SMTO_ABORTIFHUNG,
            WINDOW_RESPONSE_TIMEOUT_MS,
            &mut result,
        ) != 0
    }
}

#[cfg(windows)]
fn end_windows_process(pid: u32) -> std::io::Result<()> {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, WAIT_OBJECT_0},
        System::Threading::{
            OpenProcess, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess,
            WaitForSingleObject,
        },
    };

    let process = unsafe { OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, 0, pid) };
    if process.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    if !windows_process_is_frameever(pid) {
        let _ = unsafe { CloseHandle(process) };
        return Ok(());
    }
    let result = if unsafe { TerminateProcess(process, 1) } == 0 {
        Err(std::io::Error::last_os_error())
    } else if unsafe { WaitForSingleObject(process, 5000) } != WAIT_OBJECT_0 {
        Err(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "the process did not exit after being ended",
        ))
    } else {
        Ok(())
    };
    let _ = unsafe { CloseHandle(process) };
    result
}

#[cfg(any(windows, target_os = "macos"))]
fn start_deep_link_forwarding(path: &Path) -> std::io::Result<()> {
    use std::hash::BuildHasher;

    let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
    let endpoint = ForwardingEndpoint {
        pid: std::process::id(),
        port: listener.local_addr()?.port(),
        secret: std::collections::hash_map::RandomState::new()
            .hash_one((std::process::id(), listener.local_addr()?.port())),
    };
    let endpoint_path = path.with_extension("ipc");
    let temporary_path =
        path.with_extension(format!("ipc.{}.{:016x}.tmp", endpoint.pid, endpoint.secret));

    if let Some(parent) = endpoint_path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    write_forwarding_endpoint(&temporary_path, endpoint)?;
    if let Err(error) = publish_forwarding_endpoint(&temporary_path, &endpoint_path) {
        let _ = std::fs::remove_file(&temporary_path);
        return Err(error);
    }

    std::thread::Builder::new()
        .name("frameever-gpui-deep-link".into())
        .spawn(move || {
            for connection in listener.incoming() {
                match connection {
                    Ok(mut stream) => {
                        let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
                        match read_forwarded_request(&mut stream, endpoint.secret) {
                            Ok(ForwardedRequest::DeepLink(url)) => crate::deeplink::submit_deep_link(&url),
                            Ok(ForwardedRequest::Reopen) => {
                                let result = stream.set_write_timeout(Some(std::time::Duration::from_secs(2)))
                                    .and_then(|()| acknowledge_reopen(&mut stream, crate::deeplink::submit_reopen));
                                if let Err(error) = result {
                                    tracing::warn!(%error, "could not acknowledge the FrameEver reopen request");
                                }
                            }
                            Ok(ForwardedRequest::Control(control)) => {
                                use std::io::Write;
                                let reply = crate::installer_control::answer(control);
                                let result = stream.set_write_timeout(Some(std::time::Duration::from_secs(2)))
                                    .and_then(|()| stream.write_all(&[reply.byte()]));
                                if let Err(error) = result {
                                    tracing::warn!(%error, "could not answer the installer");
                                }
                            }
                            Ok(ForwardedRequest::Update(request)) => {
                                if let Some(report) = crate::updates::requests::answer(request) {
                                    let result = stream.set_write_timeout(Some(std::time::Duration::from_secs(2)))
                                        .and_then(|()| Ok(serde_json::to_writer(&mut stream, &report)?));
                                    if let Err(error) = result {
                                        tracing::warn!(%error, "could not answer the command line");
                                    }
                                }
                            }
                            Ok(ForwardedRequest::App(request)) => {
                                let report = crate::agent_requests::answer(request);
                                let result = stream.set_write_timeout(Some(std::time::Duration::from_secs(2)))
                                    .and_then(|()| Ok(serde_json::to_writer(&mut stream, &report)?));
                                if let Err(error) = result {
                                    tracing::warn!(%error, "could not answer the command line");
                                }
                            }
                            Err(error) => {
                                tracing::warn!(%error, "rejected a forwarded FrameEver deep link");
                            }
                        }
                    }
                    Err(error) => {
                        tracing::warn!(%error, "could not accept a forwarded FrameEver deep link");
                    }
                }
            }
        })?;

    Ok(())
}

#[cfg(any(windows, target_os = "macos", test))]
fn write_forwarding_endpoint(path: &Path, endpoint: ForwardingEndpoint) -> std::io::Result<()> {
    use std::io::Write;

    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }

    let mut file = options.open(path)?;
    write!(
        file,
        "{}:{}:{:016x}",
        endpoint.pid, endpoint.port, endpoint.secret
    )
}

#[cfg(all(unix, target_os = "macos"))]
fn publish_forwarding_endpoint(temporary_path: &Path, endpoint_path: &Path) -> std::io::Result<()> {
    std::fs::rename(temporary_path, endpoint_path)
}

#[cfg(windows)]
fn publish_forwarding_endpoint(temporary_path: &Path, endpoint_path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(endpoint_path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    std::fs::rename(temporary_path, endpoint_path)
}

#[cfg(windows)]
fn forward_windows_deep_links(path: &Path, pid: u32) -> bool {
    use std::io::Write;

    let urls = std::env::args()
        .skip(1)
        .filter(|argument| is_forwardable_deep_link(argument))
        .collect::<Vec<_>>();
    if urls.is_empty() {
        return false;
    }

    let Some(endpoint) = windows_forwarding_endpoint(path, pid) else {
        tracing::warn!("could not find the running FrameEver deep-link endpoint");
        return true;
    };

    for url in urls {
        let result = std::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, endpoint.port))
            .and_then(|mut stream| {
                stream.set_write_timeout(Some(std::time::Duration::from_secs(2)))?;
                stream.write_all(&endpoint.secret.to_be_bytes())?;
                stream.write_all(&(url.len() as u32).to_be_bytes())?;
                stream.write_all(url.as_bytes())
            });
        if let Err(error) = result {
            tracing::warn!(%error, "could not forward a FrameEver deep link to the running instance");
        }
    }
    true
}

#[cfg(windows)]
fn windows_forwarding_endpoint(path: &Path, pid: u32) -> Option<ForwardingEndpoint> {
    let endpoint_path = path.with_extension("ipc");
    (0..40).find_map(|attempt| {
        let endpoint = std::fs::read_to_string(&endpoint_path)
            .ok()
            .and_then(|contents| parse_forwarding_endpoint(&contents))
            .filter(|endpoint| endpoint.pid == pid);
        if endpoint.is_none() && attempt < 39 {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        endpoint
    })
}

#[cfg(windows)]
fn reopen_windows_instance(path: &Path, pid: u32) -> std::io::Result<()> {
    use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

    let endpoint = windows_forwarding_endpoint(path, pid).ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "the running FrameEver has no forwarding endpoint",
        )
    })?;
    unsafe { AllowSetForegroundWindow(pid) };
    send_windows_reopen(endpoint)
}

#[cfg(windows)]
fn send_windows_reopen(endpoint: ForwardingEndpoint) -> std::io::Result<()> {
    use std::io::{Read, Write};

    let timeout = std::time::Duration::from_secs(2);
    let mut stream = std::net::TcpStream::connect_timeout(
        &(std::net::Ipv4Addr::LOCALHOST, endpoint.port).into(),
        timeout,
    )?;
    stream.set_write_timeout(Some(timeout))?;
    stream.set_read_timeout(Some(timeout))?;
    stream.write_all(&endpoint.secret.to_be_bytes())?;
    stream.write_all(&0_u32.to_be_bytes())?;
    let mut acknowledgment = [0_u8; 1];
    stream.read_exact(&mut acknowledgment)?;
    if acknowledgment[0] != REOPEN_ACK {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "FrameEver did not acknowledge the reopen request",
        ));
    }
    Ok(())
}

#[cfg(any(windows, target_os = "macos", test))]
fn parse_forwarding_endpoint(contents: &str) -> Option<ForwardingEndpoint> {
    let mut parts = contents.trim().split(':');
    let pid = parts.next()?.parse().ok()?;
    let port = parts.next()?.parse().ok()?;
    let secret = u64::from_str_radix(parts.next()?, 16).ok()?;
    (pid != 0 && port != 0 && parts.next().is_none()).then_some(ForwardingEndpoint {
        pid,
        port,
        secret,
    })
}

#[cfg(any(windows, target_os = "macos", test))]
fn is_forwardable_deep_link(url: &str) -> bool {
    !url.is_empty()
        && url.len() <= MAX_FORWARDED_DEEP_LINK_BYTES
        && url::Url::parse(url).is_ok_and(|parsed| parsed.scheme() == crate::brand::URL_SCHEME)
}

#[cfg(any(windows, target_os = "macos", test))]
fn read_forwarded_request(
    reader: &mut impl std::io::Read,
    expected_secret: u64,
) -> std::io::Result<ForwardedRequest> {
    let mut secret = [0_u8; 8];
    reader.read_exact(&mut secret)?;
    if u64::from_be_bytes(secret) != expected_secret {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "incorrect forwarding secret",
        ));
    }

    let mut size = [0_u8; 4];
    reader.read_exact(&mut size)?;
    let size = u32::from_be_bytes(size);
    #[cfg(any(windows, target_os = "macos"))]
    if let Some(control) = crate::instance_control::Control::from_size(size) {
        return Ok(ForwardedRequest::Control(control));
    }
    #[cfg(any(windows, target_os = "macos"))]
    if let Some(request) = frameever_utils::update_request::UpdateRequest::from_code(size) {
        return Ok(ForwardedRequest::Update(request));
    }
    #[cfg(any(windows, target_os = "macos"))]
    if size == frameever_utils::app_request::CODE {
        return frameever_utils::app_request::read(reader).map(ForwardedRequest::App);
    }
    let size = size as usize;
    #[cfg(any(windows, target_os = "macos"))]
    if size == 0 {
        return Ok(ForwardedRequest::Reopen);
    }
    if size == 0 || size > MAX_FORWARDED_DEEP_LINK_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "invalid forwarded deep-link size",
        ));
    }

    let mut bytes = vec![0_u8; size];
    reader.read_exact(&mut bytes)?;
    let url = String::from_utf8(bytes).map_err(|error| {
        std::io::Error::new(std::io::ErrorKind::InvalidData, error.utf8_error())
    })?;
    if !is_forwardable_deep_link(&url) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "invalid forwarded deep-link scheme",
        ));
    }

    Ok(ForwardedRequest::DeepLink(url))
}

#[cfg(windows)]
fn windows_instance_pid(path: &Path) -> Option<u32> {
    let from_pidfile = std::fs::read_to_string(path)
        .ok()
        .and_then(|contents| contents.trim().parse().ok());
    let from_endpoint = || {
        std::fs::read_to_string(path.with_extension("ipc"))
            .ok()
            .and_then(|contents| parse_forwarding_endpoint(&contents))
            .map(|endpoint| endpoint.pid)
    };
    from_pidfile
        .filter(|pid| windows_process_is_frameever(*pid))
        .or_else(|| from_endpoint().filter(|pid| windows_process_is_frameever(*pid)))
}

#[cfg(windows)]
fn windows_process_is_frameever(pid: u32) -> bool {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
        },
    };

    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return false;
    }

    let mut image = [0_u16; 1024];
    let mut len = image.len() as u32;
    let found =
        unsafe { QueryFullProcessImageNameW(process, 0, image.as_mut_ptr(), &mut len) } != 0;
    let _ = unsafe { CloseHandle(process) };
    found
        && is_gpui_image(&PathBuf::from(std::ffi::OsString::from_wide(
            &image[..len as usize],
        )))
}

#[cfg(windows)]
fn activate_windows_instance(pid: u32) {
    if let Some(window) = windows_instance_window(pid) {
        activate_windows_window(window);
    }
}

#[cfg(windows)]
fn activate_windows_window(window: windows_sys::Win32::Foundation::HWND) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SW_RESTORE, SetForegroundWindow, ShowWindow,
    };

    unsafe {
        ShowWindow(window, SW_RESTORE);
        SetForegroundWindow(window);
    }
}

#[cfg(windows)]
fn windows_instance_window(pid: u32) -> Option<windows_sys::Win32::Foundation::HWND> {
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, TRUE},
        UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible},
    };
    use windows_sys::core::BOOL;

    struct Activation {
        pid: u32,
        visible: Option<HWND>,
        fallback: Option<HWND>,
    }

    unsafe extern "system" fn find_window(window: HWND, data: LPARAM) -> BOOL {
        let activation = unsafe { &mut *(data as *mut Activation) };
        let mut owner = 0;
        unsafe { GetWindowThreadProcessId(window, &mut owner) };
        if owner == activation.pid {
            if activation.fallback.is_none() {
                activation.fallback = Some(window);
            }
            if activation.visible.is_none() && unsafe { IsWindowVisible(window) } != 0 {
                activation.visible = Some(window);
            }
        }
        TRUE
    }

    let mut activation = Activation {
        pid,
        visible: None,
        fallback: None,
    };
    unsafe {
        EnumWindows(
            Some(find_window),
            std::ptr::addr_of_mut!(activation) as isize,
        );
    }

    activation.visible.or(activation.fallback)
}

#[cfg(test)]
mod tests {
    use super::{
        ForwardedRequest, ForwardingEndpoint, MAX_FORWARDED_DEEP_LINK_BYTES,
        is_forwardable_deep_link, is_gpui_image, parse_forwarding_endpoint, read_forwarded_request,
    };
    use std::path::Path;

    #[test]
    fn gpui_process_image_must_match_exactly() {
        #[cfg(windows)]
        let names = ["frameever-gpui.exe", "FrameEver.exe"];
        #[cfg(not(windows))]
        let names = ["frameever-gpui", "FrameEver"];

        for name in names {
            assert!(is_gpui_image(Path::new(name)));
            assert!(is_gpui_image(Path::new(&name.to_ascii_uppercase())));
        }
        assert!(!is_gpui_image(Path::new("not-frameever-gpui")));
        assert!(!is_gpui_image(Path::new("frameever-gpui-helper")));
        assert!(!is_gpui_image(Path::new("FrameEver Helper")));
        assert!(!is_gpui_image(Path::new("Cap.exe")));
        assert!(!is_gpui_image(Path::new("cap-cli")));
    }

    #[test]
    fn forwarding_endpoint_requires_a_live_instance_shape() {
        assert_eq!(
            parse_forwarding_endpoint("4321:49152:0123456789abcdef"),
            Some(ForwardingEndpoint {
                pid: 4321,
                port: 49152,
                secret: 0x0123_4567_89ab_cdef,
            })
        );
        assert_eq!(parse_forwarding_endpoint("0:49152:0123"), None);
        assert_eq!(parse_forwarding_endpoint("4321:0:0123"), None);
        assert_eq!(parse_forwarding_endpoint("4321:49152:no-secret"), None);
        assert_eq!(parse_forwarding_endpoint("4321:49152:0123:extra"), None);
    }

    #[test]
    fn forwarded_deep_links_only_accept_our_scheme() {
        assert!(is_forwardable_deep_link("frameever://auth?token=test"));
        assert!(is_forwardable_deep_link("frameever://action?value=test"));
        assert!(!is_forwardable_deep_link("cap-desktop://action?value=test"));
        assert!(!is_forwardable_deep_link("https://example.com"));
        assert!(!is_forwardable_deep_link("frameever-evil://auth"));
        assert!(!is_forwardable_deep_link(&format!(
            "frameever://action?value={}",
            "x".repeat(MAX_FORWARDED_DEEP_LINK_BYTES)
        )));
    }

    #[test]
    fn forwarded_project_actions_use_the_existing_deep_link_protocol() {
        let action = serde_json::json!({
            "open_editor": {
                "project_path": "/tmp/Recording With Spaces.ever"
            }
        });
        let url =
            url::Url::parse_with_params("frameever://action", &[("value", action.to_string())])
                .unwrap();

        assert!(is_forwardable_deep_link(url.as_str()));
        let secret = 0x0123_4567_89ab_cdef_u64;
        let mut payload = secret.to_be_bytes().to_vec();
        payload.extend_from_slice(&(url.as_str().len() as u32).to_be_bytes());
        payload.extend_from_slice(url.as_str().as_bytes());
        let authenticated = match read_forwarded_request(&mut payload.as_slice(), secret).unwrap() {
            ForwardedRequest::DeepLink(url) => url,
            #[cfg(any(windows, target_os = "macos"))]
            ForwardedRequest::Reopen
            | ForwardedRequest::Control(_)
            | ForwardedRequest::Update(_)
            | ForwardedRequest::App(_) => {
                panic!("A project action must remain a deep link")
            }
        };
        let authenticated = url::Url::parse(&authenticated).unwrap();
        assert!(matches!(
            crate::deeplink::DeepLinkAction::try_from(&authenticated),
            Ok(crate::deeplink::DeepLinkAction::OpenEditor { project_path })
                if project_path == Path::new("/tmp/Recording With Spaces.ever")
        ));
    }

    #[cfg(unix)]
    #[test]
    fn forwarding_endpoint_is_private_and_never_follows_symlinks() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let root = std::env::temp_dir().join(format!(
            "frameever-gpui-forwarding-endpoint-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("endpoint.tmp");
        let endpoint = ForwardingEndpoint {
            pid: 4321,
            port: 49152,
            secret: 0x0123_4567_89ab_cdef,
        };

        super::write_forwarding_endpoint(&path, endpoint).unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            parse_forwarding_endpoint(&std::fs::read_to_string(&path).unwrap()),
            Some(endpoint)
        );
        assert_eq!(
            super::write_forwarding_endpoint(&path, endpoint)
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::AlreadyExists
        );

        let protected = root.join("protected");
        std::fs::write(&protected, "unchanged").unwrap();
        let link = root.join("endpoint-link.tmp");
        symlink(&protected, &link).unwrap();
        assert_eq!(
            super::write_forwarding_endpoint(&link, endpoint)
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::AlreadyExists
        );
        assert_eq!(std::fs::read_to_string(&protected).unwrap(), "unchanged");

        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn windows_reopen_waits_for_the_running_instance_to_queue_it() {
        for queued in [true, false] {
            let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
            let endpoint = ForwardingEndpoint {
                pid: 123,
                port: listener.local_addr().unwrap().port(),
                secret: 456,
            };
            let server = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                assert_eq!(
                    read_forwarded_request(&mut stream, endpoint.secret).unwrap(),
                    ForwardedRequest::Reopen
                );
                super::acknowledge_reopen(&mut stream, || queued).is_ok()
            });

            assert_eq!(super::send_windows_reopen(endpoint).is_ok(), queued);
            assert_eq!(server.join().unwrap(), queued);
        }
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn the_installer_asks_through_the_same_authenticated_endpoint() {
        use crate::instance_control::Control;
        let secret = 0x0123_4567_89ab_cdef_u64;
        for control in [Control::Busy, Control::Quit] {
            let mut payload = secret.to_be_bytes().to_vec();
            payload.extend_from_slice(&control.size().to_be_bytes());
            assert_eq!(
                read_forwarded_request(&mut payload.as_slice(), secret).unwrap(),
                ForwardedRequest::Control(control)
            );
            assert_eq!(
                read_forwarded_request(&mut payload.as_slice(), secret + 1)
                    .unwrap_err()
                    .kind(),
                std::io::ErrorKind::PermissionDenied
            );
        }
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn the_command_line_asks_for_updates_only_with_the_owner_secret() {
        use frameever_utils::update_request::{ENDPOINT_FILE_NAME, UpdateRequest};
        let secret = 0x0123_4567_89ab_cdef_u64;
        for request in UpdateRequest::ALL {
            let mut payload = secret.to_be_bytes().to_vec();
            payload.extend_from_slice(&request.code().to_be_bytes());
            assert_eq!(
                read_forwarded_request(&mut payload.as_slice(), secret).unwrap(),
                ForwardedRequest::Update(request)
            );
            assert_eq!(
                read_forwarded_request(&mut payload.as_slice(), secret + 1)
                    .unwrap_err()
                    .kind(),
                std::io::ErrorKind::PermissionDenied
            );
        }
        assert_eq!(
            Path::new(crate::instance_control::PIDFILE_NAME)
                .with_extension(crate::instance_control::ENDPOINT_EXTENSION),
            Path::new(ENDPOINT_FILE_NAME)
        );
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn the_command_line_asks_for_library_changes_only_with_the_owner_secret() {
        use frameever_utils::app_request::{AppRequest, CODE};
        let secret = 0x0123_4567_89ab_cdef_u64;
        let request = AppRequest::Delete {
            project: "C:\\录制\\a.ever".into(),
        };
        let body = serde_json::to_vec(&request).unwrap();
        let mut payload = secret.to_be_bytes().to_vec();
        payload.extend_from_slice(&CODE.to_be_bytes());
        payload.extend_from_slice(&(body.len() as u32).to_be_bytes());
        payload.extend_from_slice(&body);
        assert_eq!(
            read_forwarded_request(&mut payload.as_slice(), secret).unwrap(),
            ForwardedRequest::App(request)
        );
        assert_eq!(
            read_forwarded_request(&mut payload.as_slice(), secret + 1)
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::PermissionDenied
        );
    }

    #[test]
    fn forwarded_deep_links_require_the_owner_secret_and_bounded_payload() {
        let secret = 0x0123_4567_89ab_cdef_u64;
        let url = "frameever://auth?token=test";
        let mut payload = secret.to_be_bytes().to_vec();
        payload.extend_from_slice(&(url.len() as u32).to_be_bytes());
        payload.extend_from_slice(url.as_bytes());

        assert_eq!(
            read_forwarded_request(&mut payload.as_slice(), secret).unwrap(),
            ForwardedRequest::DeepLink(url.to_string())
        );
        assert_eq!(
            read_forwarded_request(&mut payload.as_slice(), secret + 1)
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::PermissionDenied
        );

        let mut oversized = secret.to_be_bytes().to_vec();
        oversized.extend_from_slice(&((MAX_FORWARDED_DEEP_LINK_BYTES + 1) as u32).to_be_bytes());
        assert_eq!(
            read_forwarded_request(&mut oversized.as_slice(), secret)
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::InvalidData
        );
    }
}

#[cfg(test)]
mod takeover_step_tests {
    use super::{TakeoverStep, takeover_step};

    #[test]
    fn only_the_confirmed_process_is_ended_and_only_once() {
        assert_eq!(takeover_step(7, None, None), TakeoverStep::Ask);
        assert_eq!(takeover_step(7, Some(7), None), TakeoverStep::End);
        assert_eq!(takeover_step(7, Some(7), Some(7)), TakeoverStep::GiveUp);
        assert_eq!(takeover_step(8, Some(7), Some(7)), TakeoverStep::Ask);
    }
}

#[cfg(all(test, windows))]
mod windows_takeover_tests {
    use super::*;
    use std::time::{Duration, Instant};

    struct FakeFrameEver {
        directory: tempfile::TempDir,
        child: std::process::Child,
    }

    impl FakeFrameEver {
        fn start() -> Self {
            let directory = tempfile::tempdir().unwrap();
            let system = std::env::var_os("SystemRoot").unwrap();
            let image = directory.path().join("frameever-gpui.exe");
            std::fs::copy(
                PathBuf::from(system).join("System32").join("PING.EXE"),
                &image,
            )
            .unwrap();
            let child = std::process::Command::new(&image)
                .args(["-n", "60", "127.0.0.1"])
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap();
            Self { directory, child }
        }

        fn pid(&self) -> u32 {
            self.child.id()
        }

        fn pidfile(&self) -> PathBuf {
            let path = self.directory.path().join("frameever-gpui.pid");
            std::fs::write(&path, self.pid().to_string()).unwrap();
            path
        }
    }

    impl Drop for FakeFrameEver {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    fn exited(child: &mut std::process::Child) -> bool {
        child.try_wait().unwrap().is_some()
    }

    #[test]
    fn a_pidfile_naming_a_process_that_is_not_frameever_identifies_no_instance() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("frameever-gpui.pid");
        std::fs::write(&path, std::process::id().to_string()).unwrap();
        assert_eq!(windows_instance_pid(&path), None);

        let mut gone = std::process::Command::new("cmd")
            .args(["/C", "exit"])
            .spawn()
            .unwrap();
        let gone_pid = gone.id();
        gone.wait().unwrap();
        std::fs::write(&path, gone_pid.to_string()).unwrap();
        assert_eq!(windows_instance_pid(&path), None);

        std::fs::write(&path, "not a pid").unwrap();
        assert_eq!(windows_instance_pid(&path), None);
    }

    #[test]
    fn a_held_lock_with_no_identifiable_instance_is_reported() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("frameever-gpui.pid");
        std::fs::write(&path, std::process::id().to_string()).unwrap();
        let started = Instant::now();
        assert_eq!(hand_off_to_windows_instance(&path), Err(None));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn an_instance_that_never_answers_reopen_is_reported_instead_of_silently_activated() {
        let fake = FakeFrameEver::start();
        let path = fake.pidfile();
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        write_forwarding_endpoint(
            &path.with_extension("ipc"),
            ForwardingEndpoint {
                pid: fake.pid(),
                port: listener.local_addr().unwrap().port(),
                secret: 7,
            },
        )
        .unwrap();
        let started = Instant::now();
        assert_eq!(hand_off_to_windows_instance(&path), Err(Some(fake.pid())));
        assert!(started.elapsed() < Duration::from_secs(8));
        drop(listener);
    }

    #[test]
    fn an_instance_without_a_reopen_endpoint_or_window_is_reported() {
        let fake = FakeFrameEver::start();
        let path = fake.pidfile();
        assert_eq!(hand_off_to_windows_instance(&path), Err(Some(fake.pid())));
    }

    #[test]
    fn an_instance_that_acknowledges_reopen_is_handed_off() {
        use std::io::{Read, Write};

        let fake = FakeFrameEver::start();
        let path = fake.pidfile();
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        let secret = 0x5eed;
        write_forwarding_endpoint(
            &path.with_extension("ipc"),
            ForwardingEndpoint {
                pid: fake.pid(),
                port: listener.local_addr().unwrap().port(),
                secret,
            },
        )
        .unwrap();
        let responder = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut header = [0_u8; 12];
            stream.read_exact(&mut header).unwrap();
            assert_eq!(&header[..8], &u64::to_be_bytes(secret));
            assert_eq!(&header[8..], &0_u32.to_be_bytes());
            stream.write_all(&[REOPEN_ACK]).unwrap();
        });
        assert_eq!(hand_off_to_windows_instance(&path), Ok(()));
        responder.join().unwrap();
    }

    #[test]
    fn the_endpoint_identifies_an_instance_whose_pidfile_is_missing() {
        let fake = FakeFrameEver::start();
        let path = fake.directory.path().join("frameever-gpui.pid");
        assert_eq!(windows_instance_pid(&path), None);
        write_forwarding_endpoint(
            &path.with_extension("ipc"),
            ForwardingEndpoint {
                pid: fake.pid(),
                port: 1,
                secret: 1,
            },
        )
        .unwrap();
        assert_eq!(windows_instance_pid(&path), Some(fake.pid()));
        std::fs::write(&path, std::process::id().to_string()).unwrap();
        assert_eq!(windows_instance_pid(&path), Some(fake.pid()));
    }

    #[test]
    fn ending_an_unresponsive_instance_waits_for_it_to_exit() {
        let mut fake = FakeFrameEver::start();
        assert!(windows_process_is_frameever(fake.pid()));
        end_windows_process(fake.pid()).unwrap();
        assert!(exited(&mut fake.child));
        assert!(!windows_process_is_frameever(fake.pid()));
    }

    fn launch_lock_name() -> String {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        format!(
            "Local\\FrameEverLaunchTest-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        )
    }

    #[test]
    fn a_second_launch_waits_until_the_first_releases_the_lock() {
        let name = launch_lock_name();
        let first = lock_windows_launch(&name).unwrap();
        let (acquired, waiting) = std::sync::mpsc::channel();
        let second = std::thread::spawn({
            let name = name.clone();
            move || {
                let lock = lock_windows_launch(&name).unwrap();
                acquired.send(()).unwrap();
                drop(lock);
            }
        });
        assert!(waiting.recv_timeout(Duration::from_millis(300)).is_err());
        drop(first);
        waiting.recv_timeout(Duration::from_secs(5)).unwrap();
        second.join().unwrap();
    }

    #[test]
    fn a_launch_that_died_holding_the_lock_does_not_block_the_next() {
        let name = launch_lock_name();
        std::thread::spawn({
            let name = name.clone();
            move || std::mem::forget(lock_windows_launch(&name).unwrap())
        })
        .join()
        .unwrap();
        let (acquired, waiting) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let lock = lock_windows_launch(&name).unwrap();
            acquired.send(()).unwrap();
            drop(lock);
        });
        waiting.recv_timeout(Duration::from_secs(5)).unwrap();
    }

    #[test]
    fn a_launch_of_another_profile_never_waits() {
        let held = lock_windows_launch(&launch_lock_name()).unwrap();
        let other = launch_lock_name();
        let (acquired, waiting) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let lock = lock_windows_launch(&other).unwrap();
            acquired.send(()).unwrap();
            drop(lock);
        });
        waiting.recv_timeout(Duration::from_secs(5)).unwrap();
        drop(held);
    }

    #[test]
    fn ending_never_touches_a_process_that_is_not_frameever() {
        let mut other = std::process::Command::new("ping")
            .args(["-n", "60", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        end_windows_process(other.id()).unwrap();
        assert!(!exited(&mut other));
        other.kill().unwrap();
        other.wait().unwrap();
    }
}

#[cfg(all(test, target_os = "macos"))]
mod macos_tests {
    use super::*;
    use std::{
        os::{
            fd::AsRawFd,
            unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt, symlink},
        },
        process::{Child, Command, Stdio},
        time::{Duration, Instant},
    };

    struct Fixture {
        directory: PathBuf,
        children: Vec<Child>,
    }

    impl Fixture {
        fn new() -> Self {
            let directory = std::env::temp_dir().join(format!(
                "frameever-gpui-macos-instance-{}",
                crate::store::new_uuid_v4()
            ));
            std::fs::DirBuilder::new()
                .mode(0o700)
                .create(&directory)
                .unwrap();
            Self {
                directory,
                children: Vec::new(),
            }
        }

        fn pidfile(&self) -> PathBuf {
            self.directory.join("frameever-gpui.pid")
        }

        fn incumbent(&mut self) -> u32 {
            let binary = self.directory.join("frameever-gpui");
            let source = self.directory.join("incumbent.c");
            let ready = self.directory.join("incumbent.ready");
            std::fs::write(
                &source,
                r#"#include <stdio.h>

int main(int argc, char **argv) {
    if (argc != 2) return 1;
    FILE *ready = fopen(argv[1], "wx");
    if (ready == NULL) return 2;
    if (fputs("ready", ready) == EOF) {
        fclose(ready);
        return 3;
    }
    if (fclose(ready) != 0) return 4;
    return getchar() == EOF ? 0 : 5;
}
"#,
            )
            .unwrap();
            let compiled = Command::new("/usr/bin/cc")
                .args(["-std=c11", "-Wall", "-Wextra", "-Werror"])
                .arg(&source)
                .arg("-o")
                .arg(&binary)
                .output()
                .unwrap();
            assert!(
                compiled.status.success(),
                "Could not compile instance fixture: {}",
                String::from_utf8_lossy(&compiled.stderr)
            );
            self.children.push(
                Command::new(binary)
                    .arg(&ready)
                    .stdin(Stdio::piped())
                    .spawn()
                    .unwrap(),
            );
            let child = self.children.last_mut().unwrap();
            let pid = child.id();
            wait_until(|| {
                assert_eq!(child.try_wait().unwrap(), None, "Instance fixture exited");
                std::fs::read(&ready).is_ok_and(|contents| contents == b"ready")
                    && is_cap_gpui(pid as i32)
            });
            pid
        }

        fn contender(&mut self, label: &str) {
            self.children.push(
                Command::new(std::env::current_exe().unwrap())
                    .args([
                        "--exact",
                        "single_instance::macos_tests::acquire_child_probe",
                        "--test-threads=1",
                    ])
                    .env("FRAMEEVER_GPUI_MACOS_INSTANCE_PROBE", &self.directory)
                    .env("FRAMEEVER_GPUI_MACOS_INSTANCE_LABEL", label)
                    .env("FRAMEEVER_GPUI_APP_DATA_DIR", &self.directory)
                    .stdout(Stdio::null())
                    .spawn()
                    .unwrap(),
            );
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            for child in &mut self.children {
                let _ = child.kill();
                let _ = child.wait();
            }
            let _ = std::fs::remove_dir_all(&self.directory);
        }
    }

    fn wait_until(mut ready: impl FnMut() -> bool) {
        let started = Instant::now();
        while !ready() {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "Instance fixture timed out"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn identity(path: &Path) -> (u64, u64, Vec<u8>) {
        let metadata = path.symlink_metadata().unwrap();
        (metadata.dev(), metadata.ino(), std::fs::read(path).unwrap())
    }

    #[test]
    fn lock_is_private_exclusive_and_released_without_removing_metadata() {
        let fixture = Fixture::new();
        let path = fixture.pidfile().with_extension("lock");
        let first = MacInstanceLock::acquire(&path).unwrap().unwrap();
        assert_eq!(
            first.file.metadata().unwrap().permissions().mode() & 0o777,
            0o600
        );
        let flags = unsafe { libc::fcntl(first.file.as_raw_fd(), libc::F_GETFD) };
        assert!(flags >= 0);
        assert_ne!(flags & libc::FD_CLOEXEC, 0);
        assert!(MacInstanceLock::acquire(&path).unwrap().is_none());
        std::fs::write(fixture.pidfile(), "owner-pid").unwrap();
        std::fs::write(fixture.pidfile().with_extension("ipc"), "owner-endpoint").unwrap();
        let before = identity(&path);
        let pid_before = identity(&fixture.pidfile());
        let ipc_before = identity(&fixture.pidfile().with_extension("ipc"));
        let inherited = first.file.try_clone().unwrap();
        drop(first);
        let second = MacInstanceLock::acquire(&path).unwrap().unwrap();
        drop(inherited);
        assert!(MacInstanceLock::acquire(&path).unwrap().is_none());
        drop(second);
        assert_eq!(identity(&path), before);
        assert_eq!(identity(&fixture.pidfile()), pid_before);
        assert_eq!(
            identity(&fixture.pidfile().with_extension("ipc")),
            ipc_before
        );
    }

    #[test]
    fn lock_rejects_symlinks_and_hardlinks_without_touching_target() {
        let fixture = Fixture::new();
        let target = fixture.directory.join("protected");
        std::fs::write(&target, "unchanged").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600)).unwrap();
        let before = identity(&target);
        let path = fixture.pidfile().with_extension("lock");
        symlink(&target, &path).unwrap();
        assert!(MacInstanceLock::acquire(&path).is_err());
        assert_eq!(identity(&target), before);
        std::fs::remove_file(&path).unwrap();
        std::fs::hard_link(&target, &path).unwrap();
        assert!(MacInstanceLock::acquire(&path).is_err());
        assert_eq!(identity(&target), before);
    }

    #[test]
    fn live_legacy_instance_survives_failed_forwarding_without_metadata_changes() {
        let mut fixture = Fixture::new();
        let pid = fixture.incumbent();
        let path = fixture.pidfile();
        std::fs::write(&path, pid.to_string()).unwrap();
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        let endpoint = ForwardingEndpoint {
            pid,
            port: listener.local_addr().unwrap().port(),
            secret: 123,
        };
        write_forwarding_endpoint(&path.with_extension("ipc"), endpoint).unwrap();
        drop(listener);
        let before = identity(&path);
        let ipc_before = identity(&path.with_extension("ipc"));
        let mut activated = None;
        let result = acquire_macos_instance(
            &path,
            ["frameever://action?value=\"stop_recording\"".into()].into_iter(),
            |pid| activated = Some(pid),
        )
        .unwrap();
        assert!(result.is_none());
        assert_eq!(activated, Some(pid));
        assert!(fixture.children[0].try_wait().unwrap().is_none());
        assert_eq!(identity(&path), before);
        assert_eq!(identity(&path.with_extension("ipc")), ipc_before);
        assert!(
            MacInstanceLock::acquire(&path.with_extension("lock"))
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn busy_startup_waits_for_legacy_pid_without_claiming_its_files() {
        let mut fixture = Fixture::new();
        let pid = fixture.incumbent();
        let path = fixture.pidfile();
        let _owner = MacInstanceLock::acquire(&path.with_extension("lock"))
            .unwrap()
            .unwrap();
        let publishing_path = path.clone();
        let publisher = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            std::fs::write(publishing_path, pid.to_string()).unwrap();
        });
        let mut activated = None;
        let result = acquire_macos_instance(&path, std::iter::empty(), |pid| activated = Some(pid));
        publisher.join().unwrap();
        assert!(result.unwrap().is_none());
        assert_eq!(activated, Some(pid));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), pid.to_string());
        assert!(fixture.children[0].try_wait().unwrap().is_none());
        assert!(
            MacInstanceLock::acquire(&path.with_extension("lock"))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn unreadable_owner_metadata_never_admits_a_duplicate() {
        let mut fixture = Fixture::new();
        let pid = fixture.incumbent();
        let path = fixture.pidfile();
        let owner = MacInstanceLock::acquire(&path.with_extension("lock"))
            .unwrap()
            .unwrap();
        std::fs::create_dir(&path).unwrap();
        let before = path.symlink_metadata().unwrap().ino();
        assert!(
            acquire_macos_instance(&path, std::iter::empty(), |_| panic!(
                "Unreadable PID must not activate"
            ))
            .is_err()
        );
        assert_eq!(path.symlink_metadata().unwrap().ino(), before);
        assert!(
            MacInstanceLock::acquire(&path.with_extension("lock"))
                .unwrap()
                .is_none()
        );
        std::fs::remove_dir(&path).unwrap();
        std::fs::write(&path, pid.to_string()).unwrap();
        let pid_before = identity(&path);
        let endpoint_path = path.with_extension("ipc");
        std::fs::create_dir(&endpoint_path).unwrap();
        let endpoint_before = endpoint_path.symlink_metadata().unwrap().ino();
        drop(owner);
        let mut activated = None;
        assert!(
            acquire_macos_instance(
                &path,
                ["frameever://auth?token=fixture".into()].into_iter(),
                |pid| activated = Some(pid)
            )
            .unwrap()
            .is_none()
        );
        assert_eq!(activated, Some(pid));
        assert!(fixture.children[0].try_wait().unwrap().is_none());
        assert_eq!(identity(&path), pid_before);
        assert_eq!(
            endpoint_path.symlink_metadata().unwrap().ino(),
            endpoint_before
        );
    }

    #[test]
    fn forwarding_refuses_a_different_pid_and_excessive_arguments() {
        let fixture = Fixture::new();
        let path = fixture.pidfile();
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let endpoint = ForwardingEndpoint {
            pid: 123,
            port: listener.local_addr().unwrap().port(),
            secret: 456,
        };
        write_forwarding_endpoint(&path.with_extension("ipc"), endpoint).unwrap();
        let before = identity(&path.with_extension("ipc"));
        let url = "frameever://auth?token=fixture".to_string();
        let error = forward_macos_deep_links(&path, 789, [url.clone()].into_iter()).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
        assert!(forward_macos_deep_links(&path, 123, std::iter::repeat_n(url, 33)).is_err());
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        assert_eq!(identity(&path.with_extension("ipc")), before);
    }

    #[test]
    fn reopen_authentication_precedes_dispatch_and_ack_requires_queue_success() {
        let secret = 123_u64;
        let mut payload = secret.to_be_bytes().to_vec();
        payload.extend_from_slice(&0_u32.to_be_bytes());
        assert_eq!(
            read_forwarded_request(&mut payload.as_slice(), secret).unwrap(),
            ForwardedRequest::Reopen
        );
        assert_eq!(
            read_forwarded_request(&mut payload.as_slice(), secret + 1)
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::PermissionDenied
        );
        for length in [0, 7, 8, 11] {
            assert_eq!(
                read_forwarded_request(&mut &payload[..length], secret)
                    .unwrap_err()
                    .kind(),
                std::io::ErrorKind::UnexpectedEof
            );
        }
        let mut reply = Vec::new();
        assert_eq!(
            acknowledge_reopen(&mut reply, || false).unwrap_err().kind(),
            std::io::ErrorKind::BrokenPipe
        );
        assert!(reply.is_empty());
        let (queued, requests) = flume::bounded(1);
        acknowledge_reopen(&mut reply, || queued.send(()).is_ok()).unwrap();
        assert_eq!(requests.try_recv(), Ok(()));
        assert_eq!(reply, [REOPEN_ACK]);
    }

    #[test]
    fn reopen_uses_real_tcp_and_waits_for_queue_acknowledgment() {
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let endpoint = ForwardingEndpoint {
            pid: 123,
            port: listener.local_addr().unwrap().port(),
            secret: 456,
        };
        let (queued, requests) = flume::bounded(1);
        let server = std::thread::spawn(move || {
            use std::io::Read;

            for reopen in [true, false] {
                let mut connection = None;
                wait_until(|| match listener.accept() {
                    Ok((stream, _)) => {
                        connection = Some(stream);
                        true
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => false,
                    Err(error) => panic!("Reopen listener failed: {error}"),
                });
                let mut stream = connection.unwrap();
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                stream
                    .set_write_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                if reopen {
                    assert_eq!(
                        read_forwarded_request(&mut stream, endpoint.secret).unwrap(),
                        ForwardedRequest::Reopen
                    );
                    acknowledge_reopen(&mut stream, || queued.send(()).is_ok()).unwrap();
                } else {
                    let url = "frameever://auth?token=fixture";
                    let mut expected = endpoint.secret.to_be_bytes().to_vec();
                    expected.extend_from_slice(&(url.len() as u32).to_be_bytes());
                    expected.extend_from_slice(url.as_bytes());
                    let mut received = Vec::new();
                    stream.read_to_end(&mut received).unwrap();
                    assert_eq!(received, expected);
                }
            }
            listener
        });
        let result =
            send_macos_forwarded_request(endpoint, None, Instant::now(), Duration::from_secs(2));
        let deep_link = send_macos_forwarded_request(
            endpoint,
            Some("frameever://auth?token=fixture"),
            Instant::now(),
            Duration::from_secs(2),
        );
        let listener = server.join().unwrap();
        result.unwrap();
        deep_link.unwrap();
        assert_eq!(requests.try_recv(), Ok(()));
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }

    #[test]
    fn reopen_without_ack_expires_without_changing_endpoint_metadata() {
        let fixture = Fixture::new();
        let path = fixture.pidfile().with_extension("ipc");
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        let endpoint = ForwardingEndpoint {
            pid: 123,
            port: listener.local_addr().unwrap().port(),
            secret: 456,
        };
        write_forwarding_endpoint(&path, endpoint).unwrap();
        let before = identity(&path);
        let result = send_macos_forwarded_request(
            endpoint,
            None,
            Instant::now(),
            Duration::from_millis(100),
        );
        assert_eq!(result.unwrap_err().kind(), std::io::ErrorKind::TimedOut);
        assert_eq!(identity(&path), before);
        let expired = Instant::now().checked_sub(Duration::from_secs(2)).unwrap();
        assert_eq!(
            send_macos_forwarded_request(endpoint, None, expired, Duration::from_secs(2))
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::TimedOut
        );
    }

    #[test]
    fn reopen_endpoint_requires_private_unlinked_owner_file() {
        let fixture = Fixture::new();
        let path = fixture.pidfile().with_extension("ipc");
        let endpoint = ForwardingEndpoint {
            pid: 123,
            port: 456,
            secret: 789,
        };
        write_forwarding_endpoint(&path, endpoint).unwrap();
        let before = identity(&path);
        assert_eq!(
            read_macos_forwarding_endpoint(&path, 123).unwrap(),
            Some(endpoint)
        );
        assert_eq!(read_macos_forwarding_endpoint(&path, 321).unwrap(), None);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(
            read_macos_forwarding_endpoint(&path, 123)
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::PermissionDenied
        );
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        let linked = fixture.directory.join("linked.ipc");
        symlink(&path, &linked).unwrap();
        assert!(read_macos_forwarding_endpoint(&linked, 123).is_err());
        std::fs::remove_file(&linked).unwrap();
        std::fs::hard_link(&path, &linked).unwrap();
        assert!(read_macos_forwarding_endpoint(&path, 123).is_err());
        assert_eq!(identity(&path), before);
    }

    #[test]
    fn duplicate_forwards_auth_and_actions_with_the_existing_protocol() {
        let mut fixture = Fixture::new();
        let pid = fixture.incumbent();
        let path = fixture.pidfile();
        std::fs::write(&path, pid.to_string()).unwrap();
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let endpoint = ForwardingEndpoint {
            pid,
            port: listener.local_addr().unwrap().port(),
            secret: 123,
        };
        write_forwarding_endpoint(&path.with_extension("ipc"), endpoint).unwrap();
        let before = identity(&path.with_extension("ipc"));
        let receiver = std::thread::spawn(move || {
            let mut urls = Vec::new();
            wait_until(|| {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        stream.set_nonblocking(false).unwrap();
                        stream
                            .set_read_timeout(Some(Duration::from_secs(2)))
                            .unwrap();
                        let ForwardedRequest::DeepLink(url) =
                            read_forwarded_request(&mut stream, endpoint.secret).unwrap()
                        else {
                            panic!("Forwarded URLs must not request reopening");
                        };
                        urls.push(url);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(error) => panic!("Forwarding listener failed: {error}"),
                }
                urls.len() == 2
            });
            urls
        });
        let urls = [
            "frameever://auth?token=fixture".to_string(),
            "frameever://action?value=\"stop_recording\"".to_string(),
        ];
        let mut activated = None;
        let result = acquire_macos_instance(
            &path,
            std::iter::once("https://example.invalid".into()).chain(urls.clone()),
            |pid| activated = Some(pid),
        );
        let forwarded = receiver.join().unwrap();
        assert!(result.unwrap().is_none());
        assert_eq!(forwarded, urls);
        assert_eq!(activated, Some(pid));
        assert_eq!(identity(&path.with_extension("ipc")), before);
        assert!(fixture.children[0].try_wait().unwrap().is_none());
    }

    #[test]
    fn stale_owner_can_be_replaced_without_following_pidfile_symlink() {
        let fixture = Fixture::new();
        let path = fixture.pidfile();
        let target = fixture.directory.join("stale-pid");
        std::fs::write(&target, "not-a-pid").unwrap();
        let before = identity(&target);
        symlink(&target, &path).unwrap();
        let _owner = acquire_macos_instance(&path, std::iter::empty(), |_| {
            panic!("No incumbent should activate")
        })
        .unwrap()
        .unwrap();
        publish_macos_pidfile(&path).unwrap();
        assert!(!path.symlink_metadata().unwrap().file_type().is_symlink());
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            std::process::id().to_string()
        );
        assert_eq!(identity(&target), before);
    }

    #[test]
    fn oversized_and_fifo_metadata_fail_without_blocking_startup() {
        use std::os::unix::ffi::OsStrExt;

        let mut fixture = Fixture::new();
        let path = fixture.pidfile();
        std::fs::write(&path, [b'1'; 129]).unwrap();
        let before = identity(&path);
        assert!(
            acquire_macos_instance(&path, std::iter::empty(), |_| panic!(
                "Invalid metadata must not activate"
            ))
            .is_err()
        );
        assert_eq!(identity(&path), before);
        std::fs::remove_file(&path).unwrap();
        let fifo = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        fixture.contender("metadata");
        wait_until(|| fixture.children[0].try_wait().unwrap().is_some());
        assert!(fixture.children[0].wait().unwrap().success());
    }

    #[test]
    fn acquire_child_probe() {
        let Some(directory) =
            std::env::var_os("FRAMEEVER_GPUI_MACOS_INSTANCE_PROBE").map(PathBuf::from)
        else {
            return;
        };
        let label = std::env::var("FRAMEEVER_GPUI_MACOS_INSTANCE_LABEL").unwrap();
        assert!(matches!(label.as_str(), "a" | "b" | "metadata"));
        if label == "metadata" {
            assert!(read_macos_instance_file(&directory.join("frameever-gpui.pid")).is_err());
            return;
        }
        std::fs::write(directory.join(format!("ready-{label}")), "ready").unwrap();
        wait_until(|| directory.join("go").exists());
        let path = directory.join("frameever-gpui.pid");
        let owner = acquire_macos_instance(&path, std::iter::empty(), |_| {}).unwrap();
        if owner.is_some() {
            publish_macos_pidfile(&path).unwrap();
            start_deep_link_forwarding(&path).unwrap();
            std::fs::write(
                directory.join(format!("owner-{label}")),
                std::process::id().to_string(),
            )
            .unwrap();
            wait_until(|| directory.join("release").exists());
        } else {
            std::fs::write(
                directory.join(format!("duplicate-{label}")),
                std::process::id().to_string(),
            )
            .unwrap();
        }
    }

    #[test]
    fn concurrent_processes_publish_exactly_one_owner_and_preserve_its_metadata_on_exit() {
        let mut fixture = Fixture::new();
        fixture.contender("a");
        fixture.contender("b");
        wait_until(|| {
            ["a", "b"]
                .iter()
                .all(|label| fixture.directory.join(format!("ready-{label}")).exists())
        });
        std::fs::write(fixture.directory.join("go"), "go").unwrap();
        wait_until(|| {
            ["owner", "duplicate"].iter().all(|role| {
                ["a", "b"]
                    .iter()
                    .any(|label| fixture.directory.join(format!("{role}-{label}")).exists())
            })
        });
        let owners = ["a", "b"]
            .into_iter()
            .filter(|label| fixture.directory.join(format!("owner-{label}")).exists())
            .collect::<Vec<_>>();
        assert_eq!(owners.len(), 1);
        let owner = std::fs::read_to_string(fixture.directory.join(format!("owner-{}", owners[0])))
            .unwrap();
        let path = fixture.pidfile();
        let pid_before = identity(&path);
        let ipc_before = identity(&path.with_extension("ipc"));
        let lock_before = identity(&path.with_extension("lock"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), owner);
        assert_eq!(
            parse_forwarding_endpoint(
                &std::fs::read_to_string(path.with_extension("ipc")).unwrap()
            )
            .unwrap()
            .pid
            .to_string(),
            owner
        );
        assert!(
            MacInstanceLock::acquire(&path.with_extension("lock"))
                .unwrap()
                .is_none()
        );
        std::fs::write(fixture.directory.join("release"), "release").unwrap();
        for child in &mut fixture.children {
            wait_until(|| child.try_wait().unwrap().is_some());
            assert!(child.wait().unwrap().success());
        }
        assert_eq!(identity(&path), pid_before);
        assert_eq!(identity(&path.with_extension("ipc")), ipc_before);
        assert_eq!(identity(&path.with_extension("lock")), lock_before);
        let _replacement = acquire_macos_instance(&path, std::iter::empty(), |_| {
            panic!("Exited instance must not activate")
        })
        .unwrap()
        .unwrap();
        publish_macos_pidfile(&path).unwrap();
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            std::process::id().to_string()
        );
    }
}
