use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::JoinHandle,
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND},
        UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, DispatchMessageW, LWA_ALPHA, MSG, PM_REMOVE,
            PeekMessageW, SW_SHOWNOACTIVATE, SetLayeredWindowAttributes,
            SetWindowDisplayAffinity, ShowWindow, TranslateMessage, WDA_EXCLUDEFROMCAPTURE,
            WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
            WS_EX_TRANSPARENT, WS_POPUP,
        },
    },
    core::w,
};

pub const TITLE: &str = "FrameEver keeps the desktop composing";
const POKE_INTERVAL: Duration = Duration::from_millis(8);

pub struct KeepComposing {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl KeepComposing {
    pub fn for_engine(
        engine: crate::capture_engine::CaptureEngine,
        position: (i32, i32),
    ) -> Option<Self> {
        match engine {
            crate::capture_engine::CaptureEngine::Smooth => Self::at(position),
            crate::capture_engine::CaptureEngine::Classic => None,
        }
    }

    pub fn at(position: (i32, i32)) -> Option<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let (opened, shown) = mpsc::sync_channel(1);
        let thread = std::thread::Builder::new()
            .name("keep-composing".into())
            .spawn({
                let stop = stop.clone();
                move || poke(position, &stop, opened)
            })
            .inspect_err(|error| tracing::warn!(%error, "The desktop is not kept composing"))
            .ok()?;
        if shown.recv() != Ok(true) {
            thread.join().ok();
            return None;
        }
        Some(Self {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for KeepComposing {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            thread.join().ok();
        }
    }
}

fn poke((x, y): (i32, i32), stop: &AtomicBool, opened: mpsc::SyncSender<bool>) {
    let Some(window) = open(x, y) else {
        opened.send(false).ok();
        return;
    };
    opened.send(true).ok();
    let mut alpha = 1u8;
    let mut message = MSG::default();
    while !stop.load(Ordering::SeqCst) {
        alpha = 3 - alpha;
        unsafe {
            SetLayeredWindowAttributes(window, COLORREF(0), alpha, LWA_ALPHA).ok();
            while PeekMessageW(&mut message, Some(window), 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        std::thread::sleep(POKE_INTERVAL);
    }
    unsafe { DestroyWindow(window) }.ok();
}

fn open(x: i32, y: i32) -> Option<HWND> {
    let title = windows::core::HSTRING::from(TITLE);
    let window = unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
            w!("Static"),
            &title,
            WS_POPUP,
            x,
            y,
            1,
            1,
            None,
            None,
            None,
            None,
        )
    }
    .inspect_err(|error| tracing::warn!(%error, "The desktop is not kept composing"))
    .ok()?;
    unsafe {
        SetWindowDisplayAffinity(window, WDA_EXCLUDEFROMCAPTURE).ok();
        SetLayeredWindowAttributes(window, COLORREF(0), 1, LWA_ALPHA).ok();
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
    }
    Some(window)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, IsWindowVisible};

    fn shown() -> bool {
        let title = windows::core::HSTRING::from(TITLE);
        unsafe { FindWindowW(w!("Static"), &title) }
            .is_ok_and(|window| unsafe { IsWindowVisible(window) }.as_bool())
    }

    #[test]
    fn a_recording_keeps_one_hidden_pixel_changing_so_the_desktop_is_composed_even_when_only_a_game_draws()
     {
        let keeping = KeepComposing::at((0, 0)).unwrap();
        assert!(shown());
        drop(keeping);
        assert!(!shown());
    }

    #[test]
    fn classic_capture_records_without_the_hidden_pixel_like_upstream() {
        assert!(
            KeepComposing::for_engine(crate::capture_engine::CaptureEngine::Classic, (0, 0))
                .is_none()
        );
        assert!(!shown());
    }
}
