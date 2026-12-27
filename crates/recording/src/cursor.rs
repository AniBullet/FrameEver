use crate::{
    RecordingStartGate,
    input_reader::{Click, ClickTrack, InputCapture, InputReader, InputTake},
    mouse_hub::{MouseTake, Subscription},
};
use frameever_cursor_capture::CursorCropBounds;
use frameever_cursor_info::CursorShape;
use frameever_project::{
    CursorClickEvent, CursorEvents, CursorMoveEvent, KeyPressEvent, KeyboardEvents, XY,
    input_display::{InputEvent, InputEvents},
};
use frameever_timestamp::Timestamps;
use futures::{FutureExt, future::Shared};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};
use tokio::sync::oneshot;
use tokio_util::sync::{CancellationToken, DropGuard};

#[derive(Clone)]
pub struct Cursor {
    pub file_name: String,
    pub id: u32,
    pub hotspot: XY<f64>,
    pub shape: Option<CursorShape>,
}

pub type Cursors = HashMap<u64, Cursor>;

#[derive(Clone)]
pub struct CursorActorResponse {
    pub cursors: Cursors,
    pub next_cursor_id: u32,
    pub moves: Vec<CursorMoveEvent>,
    pub clicks: Vec<CursorClickEvent>,
    pub keyboard_presses: Vec<KeyPressEvent>,
    pub input_events: Vec<InputEvent>,
}

pub struct CursorActor {
    stop: Option<DropGuard>,
    stop_wakeup: Option<std::sync::mpsc::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
    pub rx: Shared<oneshot::Receiver<CursorActorResponse>>,
}

#[derive(Clone)]
pub struct IncrementalCaptureOutputs {
    pub cursor: Option<PathBuf>,
    pub keyboard: Option<PathBuf>,
    pub input: Option<PathBuf>,
}

pub struct CursorCaptureTarget {
    pub crop_bounds: CursorCropBounds,
    pub display: scap_targets::Display,
    pub window: Option<scap_targets::WindowId>,
    #[cfg(windows)]
    pub client_area: bool,
    pub frame_size: Option<(u32, u32)>,
}

#[cfg(target_os = "macos")]
fn window_cursor_crop(
    window: &scap_targets::WindowId,
    display: &scap_targets::Display,
    frame_aspect: Option<f64>,
) -> Option<CursorCropBounds> {
    use crate::sources::screen_capture::window_frame_bounds;
    use scap_targets::bounds::{LogicalBounds, LogicalPosition};

    let window_bounds = scap_targets::Window::from_id_direct(window)?
        .raw_handle()
        .logical_bounds()?;
    let display_position = display.raw_handle().logical_position();
    let bounds = LogicalBounds::new(
        LogicalPosition::new(
            window_bounds.position().x() - display_position.x(),
            window_bounds.position().y() - display_position.y(),
        ),
        window_bounds.size(),
    );
    let frame = match frame_aspect {
        Some(aspect) => window_frame_bounds(bounds, aspect),
        None => bounds,
    };
    Some(CursorCropBounds::new_macos(frame))
}

#[cfg(windows)]
fn window_cursor_crop(
    window: &scap_targets::WindowId,
    display: &scap_targets::Display,
    recorded: Option<RecordedWindow>,
    client_area: bool,
) -> Option<CursorCropBounds> {
    let window = scap_targets::Window::from_id_direct(window)?;
    if window.raw_handle().is_minimized() {
        return None;
    }
    let window_bounds = window.raw_handle().physical_bounds()?;
    let display_bounds = display.raw_handle().physical_bounds()?;
    if client_area {
        let visible = crate::screen_capture::window_client_bounds(
            window_bounds,
            window.raw_handle().physical_client_bounds(),
        )?;
        let frame = recorded.map_or(visible, |r| frame_around(visible, r.frame));
        return Some(window_crop_on_display(frame, display_bounds));
    }
    if let Some(recorded) = recorded.filter(|recorded| recorded.size != window_bounds.size())
        && let Some(shown_on) = window.display()
        && let Some((bounds, shown_size)) =
            crate::sources::screen_capture::window_on_display(&window, &shown_on)
        && let Some(visible) =
            crate::sources::screen_capture::window_crop_on_display(bounds, shown_size)
    {
        let offset = |visible: f64, bounds: f64, window: f64| window + visible - bounds;
        let visible = scap_targets::bounds::PhysicalBounds::new(
            scap_targets::bounds::PhysicalPosition::new(
                offset(
                    visible.position().x(),
                    bounds.position().x(),
                    window_bounds.position().x(),
                ),
                offset(
                    visible.position().y(),
                    bounds.position().y(),
                    window_bounds.position().y(),
                ),
            ),
            visible.size(),
        );
        return Some(window_crop_on_display(
            frame_around(visible, recorded.frame),
            display_bounds,
        ));
    }
    Some(window_crop_on_display(window_bounds, display_bounds))
}

#[cfg(windows)]
#[derive(Clone, Copy)]
struct RecordedWindow {
    size: scap_targets::bounds::PhysicalSize,
    frame: (u32, u32),
}

#[cfg(windows)]
fn frame_around(
    visible: scap_targets::bounds::PhysicalBounds,
    frame: (u32, u32),
) -> scap_targets::bounds::PhysicalBounds {
    use scap_targets::bounds::{PhysicalBounds, PhysicalPosition, PhysicalSize};

    let size = visible.size();
    let place = scap_direct3d::fitted((size.width() as u32, size.height() as u32), frame);
    let scale_x = size.width() / f64::from(place.width);
    let scale_y = size.height() / f64::from(place.height);
    PhysicalBounds::new(
        PhysicalPosition::new(
            visible.position().x() - f64::from(place.x) * scale_x,
            visible.position().y() - f64::from(place.y) * scale_y,
        ),
        PhysicalSize::new(f64::from(frame.0) * scale_x, f64::from(frame.1) * scale_y),
    )
}

#[cfg(windows)]
fn window_crop_on_display(
    window_bounds: scap_targets::bounds::PhysicalBounds,
    display_bounds: scap_targets::bounds::PhysicalBounds,
) -> CursorCropBounds {
    use scap_targets::bounds::{PhysicalBounds, PhysicalPosition};

    CursorCropBounds::new_windows(PhysicalBounds::new(
        PhysicalPosition::new(
            window_bounds.position().x() - display_bounds.position().x(),
            window_bounds.position().y() - display_bounds.position().y(),
        ),
        window_bounds.size(),
    ))
}

#[cfg(all(test, windows))]
#[test]
fn the_cursor_follows_a_resized_window_through_its_black_bars() {
    use scap_targets::bounds::{PhysicalBounds, PhysicalPosition, PhysicalSize};

    let window = PhysicalBounds::new(
        PhysicalPosition::new(100.0, 50.0),
        PhysicalSize::new(1000.0, 1000.0),
    );
    let frame = frame_around(window, (1920, 1080));
    let across = |x: f64| (x - frame.position().x()) / frame.size().width() * 1920.0;
    let down = |y: f64| (y - frame.position().y()) / frame.size().height() * 1080.0;
    assert!((across(100.0) - 420.0).abs() < 0.01);
    assert!((across(1100.0) - 1500.0).abs() < 0.01);
    assert!(down(50.0).abs() < 0.01);
    assert!((down(1050.0) - 1080.0).abs() < 0.01);
}

#[cfg(test)]
impl CursorActor {
    pub(crate) fn reporting_stop() -> (Self, std::sync::mpsc::Receiver<Instant>) {
        let (tx, rx) = oneshot::channel();
        let (stop_wakeup_tx, stop_wakeup_rx) = std::sync::mpsc::channel::<()>();
        let (stopped_tx, stopped_rx) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            stop_wakeup_rx.recv().ok();
            stopped_tx.send(Instant::now()).ok();
            let _ = tx.send(CursorActorResponse {
                cursors: Cursors::new(),
                next_cursor_id: 0,
                moves: Vec::new(),
                clicks: Vec::new(),
                keyboard_presses: Vec::new(),
                input_events: Vec::new(),
            });
        });
        let actor = Self {
            stop: Some(CancellationToken::new().drop_guard()),
            stop_wakeup: Some(stop_wakeup_tx),
            thread: Some(thread),
            rx: rx.shared(),
        };
        (actor, stopped_rx)
    }
}

impl CursorActor {
    pub fn stop(&mut self) {
        drop(self.stop.take());
        if let Some(stop_wakeup) = self.stop_wakeup.take() {
            let _ = stop_wakeup.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

const CURSOR_FLUSH_INTERVAL_SECS: u64 = 5;
#[cfg(windows)]
const STOP_CUT_INPUT_TOLERANCE: std::time::Duration = std::time::Duration::from_millis(16);

#[cfg(windows)]
fn input_stop_instant(
    stop_cut: Option<&crate::output_pipeline::StopCut>,
    stopped_at: Instant,
) -> Instant {
    stop_cut.map_or(stopped_at, |cut| {
        cut.limit(stopped_at, STOP_CUT_INPUT_TOLERANCE)
    })
}

const STATIONARY_SHAPE_CHECK_INTERVAL: std::time::Duration = std::time::Duration::from_millis(33);
const STATIONARY_SHAPE_SETTLE: std::time::Duration = std::time::Duration::from_secs(2);
const SETTLED_SHAPE_CHECK_INTERVAL: std::time::Duration = std::time::Duration::from_millis(250);

fn flush_cursor_data(output_path: &Path, moves: &[CursorMoveEvent], clicks: &[CursorClickEvent]) {
    let events = CursorEvents {
        clicks: clicks.to_vec(),
        moves: moves.to_vec(),
    };
    if let Ok(json) = serde_json::to_string_pretty(&events)
        && let Err(e) = std::fs::write(output_path, json)
    {
        tracing::error!(
            "Failed to write cursor data to {}: {}",
            output_path.display(),
            e
        );
    }
}

struct IncrementalSnapshot {
    cursor: Option<(Vec<CursorMoveEvent>, Vec<CursorClickEvent>)>,
    keyboard: Option<Vec<KeyPressEvent>>,
    input: Option<Vec<InputEvent>>,
}

impl IncrementalSnapshot {
    fn capture(outputs: &IncrementalCaptureOutputs, response: &CursorActorResponse) -> Self {
        Self {
            cursor: outputs
                .cursor
                .as_ref()
                .map(|_| (response.moves.clone(), response.clicks.clone())),
            keyboard: outputs
                .keyboard
                .as_ref()
                .map(|_| response.keyboard_presses.clone()),
            input: outputs
                .input
                .as_ref()
                .map(|_| response.input_events.clone()),
        }
    }

    fn write(self, outputs: &IncrementalCaptureOutputs) {
        if let (Some(path), Some((moves, clicks))) = (&outputs.cursor, &self.cursor) {
            flush_cursor_data(path, moves, clicks);
        }
        if let (Some(path), Some(presses)) = (&outputs.keyboard, &self.keyboard)
            && !presses.is_empty()
        {
            flush_keyboard_data(path, presses);
        }
        if let (Some(path), Some(events)) = (&outputs.input, self.input)
            && !events.is_empty()
        {
            flush_input_data(path, events);
        }
    }
}

enum WriterMessage {
    Image {
        path: PathBuf,
        image: image::RgbaImage,
    },
    Snapshot(IncrementalSnapshot),
}

/// Writes cursor images and the incremental cursor and keyboard files on a
/// separate thread so a slow or stalled output volume cannot pause input
/// sampling. At most one periodic snapshot waits while another is written; a
/// flush that finds one already waiting is skipped, since the next one carries
/// every event. Cursor images that fail to save are retried, and any still
/// missing at the end are reported so the recorder can drop them, matching the
/// old inline behaviour of only registering images that reached disk.
struct CursorFileWriter {
    tx: std::sync::mpsc::Sender<WriterMessage>,
    snapshot_queued: Arc<AtomicBool>,
    thread: std::thread::JoinHandle<Vec<PathBuf>>,
}

const CURSOR_IMAGE_RETRY_INTERVAL: std::time::Duration = std::time::Duration::from_secs(1);

impl CursorFileWriter {
    fn spawn(outputs: IncrementalCaptureOutputs) -> std::io::Result<Self> {
        let (tx, rx) = std::sync::mpsc::channel::<WriterMessage>();
        let snapshot_queued = Arc::new(AtomicBool::new(false));
        let queued = snapshot_queued.clone();
        let thread = std::thread::Builder::new()
            .name("cursor-writer".to_string())
            .spawn(move || {
                let mut failed_images: Vec<(PathBuf, image::RgbaImage)> = Vec::new();
                loop {
                    let message = if failed_images.is_empty() {
                        rx.recv().ok()
                    } else {
                        match rx.recv_timeout(CURSOR_IMAGE_RETRY_INTERVAL) {
                            Ok(message) => Some(message),
                            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
                            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                        }
                    };
                    let had_failures = !failed_images.is_empty();
                    match message {
                        Some(WriterMessage::Image { path, image }) => {
                            if !save_cursor_image(&path, &image) {
                                failed_images.push((path, image));
                            }
                        }
                        Some(WriterMessage::Snapshot(snapshot)) => {
                            queued.store(false, Ordering::Release);
                            snapshot.write(&outputs);
                        }
                        None if !had_failures => break,
                        None => {}
                    }
                    if had_failures {
                        failed_images.retain(|(path, image)| !save_cursor_image(path, image));
                    }
                }
                failed_images.retain(|(path, image)| !save_cursor_image(path, image));
                failed_images.into_iter().map(|(path, _)| path).collect()
            })?;
        Ok(Self {
            tx,
            snapshot_queued,
            thread,
        })
    }

    fn save_image(&self, path: PathBuf, image: image::RgbaImage) -> bool {
        match self.tx.send(WriterMessage::Image { path, image }) {
            Ok(()) => true,
            Err(std::sync::mpsc::SendError(WriterMessage::Image { path, image })) => {
                save_cursor_image(&path, &image)
            }
            Err(_) => false,
        }
    }

    fn flush(&self, snapshot: impl FnOnce() -> IncrementalSnapshot) {
        if !self.snapshot_queued.swap(true, Ordering::AcqRel) {
            let _ = self.tx.send(WriterMessage::Snapshot(snapshot()));
        }
    }

    fn finish(self, snapshot: Option<IncrementalSnapshot>) -> Vec<PathBuf> {
        if let Some(snapshot) = snapshot {
            let _ = self.tx.send(WriterMessage::Snapshot(snapshot));
        }
        drop(self.tx);
        self.thread.join().unwrap_or_else(|_| {
            tracing::error!("Cursor writer thread panicked");
            Vec::new()
        })
    }
}

fn save_cursor_image(path: &Path, image: &image::RgbaImage) -> bool {
    match image.save(path) {
        Ok(()) => {
            tracing::info!(path = %path.display(), "Saved cursor image");
            true
        }
        Err(e) => {
            tracing::error!("Failed to save cursor image: {}", e);
            false
        }
    }
}

fn flush_keyboard_data(output_path: &Path, presses: &[KeyPressEvent]) {
    let events = KeyboardEvents {
        presses: presses.to_vec(),
    };
    if let Err(e) = events.write_to_file(output_path) {
        tracing::error!(
            "Failed to write keyboard data to {}: {}",
            output_path.display(),
            e
        );
    }
}

fn flush_input_data(output_path: &Path, events: Vec<InputEvent>) {
    if let Err(e) = (InputEvents { events }).write_to_file(output_path) {
        tracing::error!(
            "Failed to write input data to {}: {}",
            output_path.display(),
            e
        );
    }
}

pub(crate) fn keycode_to_string(key: &device_query::Keycode) -> (String, String) {
    use device_query::Keycode;
    let (display, code) = match key {
        Keycode::Key0 => ("0", "Key0"),
        Keycode::Key1 => ("1", "Key1"),
        Keycode::Key2 => ("2", "Key2"),
        Keycode::Key3 => ("3", "Key3"),
        Keycode::Key4 => ("4", "Key4"),
        Keycode::Key5 => ("5", "Key5"),
        Keycode::Key6 => ("6", "Key6"),
        Keycode::Key7 => ("7", "Key7"),
        Keycode::Key8 => ("8", "Key8"),
        Keycode::Key9 => ("9", "Key9"),
        Keycode::A => ("a", "A"),
        Keycode::B => ("b", "B"),
        Keycode::C => ("c", "C"),
        Keycode::D => ("d", "D"),
        Keycode::E => ("e", "E"),
        Keycode::F => ("f", "F"),
        Keycode::G => ("g", "G"),
        Keycode::H => ("h", "H"),
        Keycode::I => ("i", "I"),
        Keycode::J => ("j", "J"),
        Keycode::K => ("k", "K"),
        Keycode::L => ("l", "L"),
        Keycode::M => ("m", "M"),
        Keycode::N => ("n", "N"),
        Keycode::O => ("o", "O"),
        Keycode::P => ("p", "P"),
        Keycode::Q => ("q", "Q"),
        Keycode::R => ("r", "R"),
        Keycode::S => ("s", "S"),
        Keycode::T => ("t", "T"),
        Keycode::U => ("u", "U"),
        Keycode::V => ("v", "V"),
        Keycode::W => ("w", "W"),
        Keycode::X => ("x", "X"),
        Keycode::Y => ("y", "Y"),
        Keycode::Z => ("z", "Z"),
        Keycode::F1 => ("F1", "F1"),
        Keycode::F2 => ("F2", "F2"),
        Keycode::F3 => ("F3", "F3"),
        Keycode::F4 => ("F4", "F4"),
        Keycode::F5 => ("F5", "F5"),
        Keycode::F6 => ("F6", "F6"),
        Keycode::F7 => ("F7", "F7"),
        Keycode::F8 => ("F8", "F8"),
        Keycode::F9 => ("F9", "F9"),
        Keycode::F10 => ("F10", "F10"),
        Keycode::F11 => ("F11", "F11"),
        Keycode::F12 => ("F12", "F12"),
        Keycode::Escape => ("Escape", "Escape"),
        Keycode::Space => ("Space", "Space"),
        Keycode::LControl => ("LControl", "LControl"),
        Keycode::RControl => ("RControl", "RControl"),
        Keycode::LShift => ("LShift", "LShift"),
        Keycode::RShift => ("RShift", "RShift"),
        Keycode::LAlt => ("LAlt", "LAlt"),
        Keycode::RAlt => ("RAlt", "RAlt"),
        Keycode::LMeta => ("Meta", "Meta"),
        Keycode::Enter => ("Enter", "Enter"),
        Keycode::Up => ("Up", "Up"),
        Keycode::Down => ("Down", "Down"),
        Keycode::Left => ("Left", "Left"),
        Keycode::Right => ("Right", "Right"),
        Keycode::Backspace => ("Backspace", "Backspace"),
        Keycode::CapsLock => ("CapsLock", "CapsLock"),
        Keycode::Tab => ("Tab", "Tab"),
        Keycode::Home => ("Home", "Home"),
        Keycode::End => ("End", "End"),
        Keycode::PageUp => ("PageUp", "PageUp"),
        Keycode::PageDown => ("PageDown", "PageDown"),
        Keycode::Insert => ("Insert", "Insert"),
        Keycode::Delete => ("Delete", "Delete"),
        Keycode::Numpad0 => ("0", "Numpad0"),
        Keycode::Numpad1 => ("1", "Numpad1"),
        Keycode::Numpad2 => ("2", "Numpad2"),
        Keycode::Numpad3 => ("3", "Numpad3"),
        Keycode::Numpad4 => ("4", "Numpad4"),
        Keycode::Numpad5 => ("5", "Numpad5"),
        Keycode::Numpad6 => ("6", "Numpad6"),
        Keycode::Numpad7 => ("7", "Numpad7"),
        Keycode::Numpad8 => ("8", "Numpad8"),
        Keycode::Numpad9 => ("9", "Numpad9"),
        Keycode::NumpadSubtract => ("-", "NumpadSubtract"),
        Keycode::NumpadAdd => ("+", "NumpadAdd"),
        Keycode::NumpadDivide => ("/", "NumpadDivide"),
        Keycode::NumpadMultiply => ("*", "NumpadMultiply"),
        Keycode::Grave => ("`", "Grave"),
        Keycode::Minus => ("-", "Minus"),
        Keycode::Equal => ("=", "Equal"),
        Keycode::LeftBracket => ("[", "LeftBracket"),
        Keycode::RightBracket => ("]", "RightBracket"),
        Keycode::BackSlash => ("\\", "BackSlash"),
        Keycode::Semicolon => (";", "Semicolon"),
        Keycode::Apostrophe => ("'", "Apostrophe"),
        Keycode::Comma => (",", "Comma"),
        Keycode::Dot => (".", "Dot"),
        Keycode::Slash => ("/", "Slash"),
        _ => {
            let s = format!("{key:?}");
            return (s.clone(), s);
        }
    };
    (display.to_string(), code.to_string())
}

/// Time zero for cursor, click and key events: the start gate's arm point
/// when the pipeline was primed ahead of the recording, else the pipeline
/// epoch. `None` while a primed recording is still waiting for its cue.
fn input_epoch(start_gate: Option<&RecordingStartGate>, start_time: Timestamps) -> Option<Instant> {
    match start_gate {
        Some(gate) => gate
            .armed_instant()
            .map(|armed| armed.max(start_time.instant())),
        None => Some(start_time.instant()),
    }
}

#[tracing::instrument(name = "cursor", skip_all)]
#[allow(clippy::too_many_arguments)]
pub fn spawn_cursor_recorder(
    target: CursorCaptureTarget,
    cursors_dir: PathBuf,
    prev_cursors: Cursors,
    next_cursor_id: u32,
    start_time: Timestamps,
    start_gate: Option<RecordingStartGate>,
    incremental_outputs: IncrementalCaptureOutputs,
    input: InputCapture,
) -> CursorActor {
    use device_query::{DeviceQuery, DeviceState};
    use std::time::Duration;
    use tracing::{error, info};

    let stop_token = CancellationToken::new();
    let (tx, rx) = oneshot::channel();
    let (stop_wakeup_tx, stop_wakeup_rx) = std::sync::mpsc::channel();

    let scope = crate::output_pipeline::PipelineBuildScope::current();
    if let Some(scope) = &scope {
        scope.register_token(stop_token.clone());
    }
    let completion = scope.map(|scope| scope.task_completion());
    let stop_token_child = stop_token.child_token();
    #[cfg(windows)]
    let stop_cut = crate::output_pipeline::StopCut::current();
    let thread = std::thread::spawn(move || {
        let _completion = completion;
        let crop_bounds = target.crop_bounds;
        let display = target.display;
        let mut last_window_crop: Option<CursorCropBounds> = None;
        #[cfg(target_os = "macos")]
        let window_frame_aspect = target
            .frame_size
            .filter(|(width, height)| *width > 0 && *height > 0)
            .map(|(width, height)| f64::from(width) / f64::from(height));
        #[cfg(windows)]
        let recorded_window = target
            .window
            .as_ref()
            .and_then(scap_targets::Window::from_id_direct)
            .and_then(|window| window.raw_handle().physical_size())
            .zip(
                target
                    .frame_size
                    .filter(|(width, height)| *width > 0 && *height > 0),
            )
            .map(|(size, frame)| RecordedWindow { size, frame });
        #[cfg(target_os = "macos")]
        let device_state = DeviceState;
        #[cfg(not(target_os = "macos"))]
        let device_state = DeviceState::new();
        let mut input_take: Option<Option<InputTake>> = None;
        let mut mouse_events = Subscription::device();
        let mut clicks = CursorClicks::default();
        let initial_take = mouse_events.take();
        let initial_mouse = device_state.get_mouse();
        clicks.keep_up(initial_take, &initial_mouse.button_pressed);

        let mut last_position =
            frameever_cursor_capture::RawCursorPosition::from_coords(initial_mouse.coords);

        std::fs::create_dir_all(&cursors_dir).unwrap();

        let mut response = CursorActorResponse {
            cursors: prev_cursors,
            next_cursor_id,
            moves: vec![],
            clicks: vec![],
            keyboard_presses: vec![],
            input_events: vec![],
        };

        let has_incremental_outputs = incremental_outputs.cursor.is_some()
            || incremental_outputs.keyboard.is_some()
            || incremental_outputs.input.is_some();
        let writer = CursorFileWriter::spawn(incremental_outputs.clone())
            .inspect_err(|e| error!("Failed to start cursor writer, writing inline: {e}"))
            .ok();
        let mut last_flush = Instant::now();
        let flush_interval = Duration::from_secs(CURSOR_FLUSH_INTERVAL_SECS);
        let mut last_cursor_id: Option<String> = None;
        let mut last_cursor_image = None;
        let mut last_cursor_fingerprint: Option<CursorFingerprint> = None;
        let mut last_shape_check = Instant::now();
        let mut last_cursor_activity = Instant::now();
        let mut awaiting_start = start_gate.is_some();

        loop {
            if stop_token_child.is_cancelled() {
                break;
            }

            if stop_wakeup_rx
                .recv_timeout(Duration::from_millis(16))
                .is_ok()
            {
                break;
            }

            #[cfg(windows)]
            let tick = Instant::now();
            #[cfg(windows)]
            if stop_cut
                .as_ref()
                .is_some_and(|cut| cut.excludes(tick, STOP_CUT_INPUT_TOLERANCE))
            {
                break;
            }

            let Some(epoch) = input_epoch(start_gate.as_ref(), start_time) else {
                let take = mouse_events.take();
                let waiting_mouse = device_state.get_mouse();
                clicks.keep_up(take, &waiting_mouse.button_pressed);
                last_position =
                    frameever_cursor_capture::RawCursorPosition::from_coords(waiting_mouse.coords);
                continue;
            };
            #[cfg(windows)]
            let elapsed = tick.saturating_duration_since(epoch).as_secs_f64() * 1000.0;
            #[cfg(not(windows))]
            let elapsed = epoch.elapsed().as_secs_f64() * 1000.0;
            let mouse_take = mouse_events.take();
            let mouse_state = device_state.get_mouse();

            if let Some(take) = input_take.get_or_insert_with(|| {
                InputReader::new(&input).map(|reader| InputTake::gated(reader, input.gate.clone()))
            }) {
                take.tick(
                    elapsed,
                    device_state.get_keys(),
                    &mouse_state.button_pressed,
                    &mut response.input_events,
                    &mut response.keyboard_presses,
                );
            }

            let position =
                frameever_cursor_capture::RawCursorPosition::from_coords(mouse_state.coords);
            // The first sample after the gate opens is always recorded so the
            // cursor has a known position at the recording's time zero.
            let position_changed = position != last_position || std::mem::take(&mut awaiting_start);

            if position_changed {
                last_position = position;
            }

            #[cfg(target_os = "macos")]
            let window_crop = target
                .window
                .as_ref()
                .and_then(|window| window_cursor_crop(window, &display, window_frame_aspect));
            #[cfg(windows)]
            let window_crop = target.window.as_ref().and_then(|window| {
                window_cursor_crop(window, &display, recorded_window, target.client_area)
            });
            let window_moved = window_crop.is_some() && window_crop != last_window_crop;
            if window_crop.is_some() {
                last_window_crop = window_crop;
            }
            let position_changed = position_changed || window_moved;
            let crop_bounds = last_window_crop.unwrap_or(crop_bounds);

            // The cursor image only labels this tick's move and click events,
            // and reading it builds a full TIFF of every representation
            // (~0.5 ms, ~580 KB on a Retina Mac), so skip it on ticks that
            // record neither.
            let buttons_changed = clicks.follow(mouse_take, &mouse_state.button_pressed);
            let previous_cursor_id = last_cursor_id.clone();
            let sample_image = should_sample_cursor_image(
                position_changed,
                buttons_changed,
                previous_cursor_id.is_some(),
                last_shape_check.elapsed()
                    >= stationary_shape_check_interval(last_cursor_activity.elapsed()),
            );
            if position_changed || buttons_changed {
                last_cursor_activity = Instant::now();
            }
            if sample_image {
                last_shape_check = Instant::now();
            }
            let cursor_id = if !sample_image {
                last_cursor_id.clone()
            } else {
                // While the pointer moves the shape rarely changes, so compare
                // the raw bitmap first and build the TIFF only for a new shape.
                let known = last_cursor_id
                    .is_some()
                    .then_some(last_cursor_fingerprint.as_ref())
                    .flatten();
                match sample_cursor(known) {
                    CursorSample::Unchanged => last_cursor_id.clone(),
                    CursorSample::Read {
                        fingerprint,
                        data: Some(data),
                    } => {
                        let cursor_id = cursor_id_for_image(
                            data,
                            &mut response,
                            &cursors_dir,
                            writer.as_ref(),
                            &mut last_cursor_image,
                        );
                        last_cursor_id = Some(cursor_id.clone());
                        // Only a registered image may short-circuit later ticks;
                        // a failed decode or save keeps retrying.
                        last_cursor_fingerprint = last_cursor_image.as_ref().and(fingerprint);
                        Some(cursor_id)
                    }
                    CursorSample::Read { data: None, .. } => last_cursor_id.clone(),
                }
            };

            if let Some(cursor_id) = cursor_id {
                if previous_cursor_id
                    .as_deref()
                    .is_some_and(|previous| previous != cursor_id)
                {
                    last_cursor_activity = Instant::now();
                }

                if records_cursor_move(position_changed, previous_cursor_id.as_deref(), &cursor_id)
                {
                    let cropped_norm_pos = position
                        .relative_to_display(display)
                        .and_then(|p| p.normalize())
                        .map(|p| p.with_crop(crop_bounds))
                        .map(|p| (p.x(), p.y()));

                    if let Some((x, y)) = cropped_norm_pos {
                        let mouse_event = CursorMoveEvent {
                            active_modifiers: vec![],
                            cursor_id: cursor_id.clone(),
                            time_ms: elapsed,
                            x,
                            y,
                        };
                        response.moves.push(mouse_event);
                    }
                }

                clicks.record(epoch, elapsed, &cursor_id, &mut response.clicks);
            }

            if has_incremental_outputs && last_flush.elapsed() >= flush_interval {
                let snapshot = || IncrementalSnapshot::capture(&incremental_outputs, &response);
                match &writer {
                    Some(writer) => writer.flush(snapshot),
                    None => snapshot().write(&incremental_outputs),
                }
                last_flush = Instant::now();
            }
        }

        info!("cursor recorder done");

        let stopped_at = Instant::now();
        #[cfg(windows)]
        let stopped_at = input_stop_instant(stop_cut.as_ref(), stopped_at);
        if let Some(epoch) = input_epoch(start_gate.as_ref(), start_time)
            && let Some(confirmation) = still_shape_confirmation(
                &response.moves,
                stopped_at.saturating_duration_since(epoch).as_secs_f64() * 1000.0,
            )
        {
            response.moves.push(confirmation);
        }

        let snapshot = has_incremental_outputs
            .then(|| IncrementalSnapshot::capture(&incremental_outputs, &response));
        match writer {
            Some(writer) => {
                let unsaved = writer.finish(snapshot);
                response.cursors.retain(|_, cursor| {
                    !unsaved.iter().any(|path| path.ends_with(&cursor.file_name))
                });
            }
            None => {
                if let Some(snapshot) = snapshot {
                    snapshot.write(&incremental_outputs);
                }
            }
        }

        let _ = tx.send(response);
    });

    CursorActor {
        stop: Some(stop_token.drop_guard()),
        stop_wakeup: Some(stop_wakeup_tx),
        thread: Some(thread),
        rx: rx.shared(),
    }
}

fn should_sample_cursor_image(
    position_changed: bool,
    buttons_changed: bool,
    has_cursor_id: bool,
    stationary_check_due: bool,
) -> bool {
    position_changed || buttons_changed || !has_cursor_id || stationary_check_due
}

fn records_cursor_move(
    position_changed: bool,
    previous_cursor_id: Option<&str>,
    cursor_id: &str,
) -> bool {
    position_changed || previous_cursor_id.is_some_and(|previous| previous != cursor_id)
}

fn still_shape_confirmation(moves: &[CursorMoveEvent], stop_ms: f64) -> Option<CursorMoveEvent> {
    let [.., previous, last] = moves else {
        return None;
    };
    let shape_only =
        previous.x == last.x && previous.y == last.y && previous.cursor_id != last.cursor_id;
    (shape_only && stop_ms > last.time_ms).then(|| CursorMoveEvent {
        time_ms: stop_ms,
        ..last.clone()
    })
}

#[derive(Default)]
struct CursorClicks {
    track: ClickTrack,
    pending: Vec<Click>,
    last_ms: f64,
}

impl CursorClicks {
    fn keep_up(&mut self, take: MouseTake, polled: &[bool]) {
        self.track.follow(take, polled);
        self.pending.clear();
    }

    fn follow(&mut self, take: MouseTake, polled: &[bool]) -> bool {
        self.pending.extend(self.track.follow(take, polled));
        !self.pending.is_empty()
    }

    fn record(
        &mut self,
        epoch: Instant,
        elapsed_ms: f64,
        cursor_id: &str,
        clicks: &mut Vec<CursorClickEvent>,
    ) {
        for click in self.pending.drain(..) {
            let at_ms = click.at.map_or(elapsed_ms, |at| {
                at.saturating_duration_since(epoch).as_secs_f64() * 1000.0
            });
            let time_ms = at_ms.clamp(self.last_ms.min(elapsed_ms), elapsed_ms);
            self.last_ms = time_ms;
            clicks.push(CursorClickEvent {
                down: click.down,
                active_modifiers: vec![],
                cursor_num: click.button,
                cursor_id: cursor_id.to_string(),
                time_ms,
            });
        }
    }
}

fn cursor_id_for_image(
    data: CursorData,
    response: &mut CursorActorResponse,
    cursors_dir: &Path,
    writer: Option<&CursorFileWriter>,
    last_cursor_image: &mut Option<(Vec<u8>, [u64; 2], String)>,
) -> String {
    use sha2::{Digest, Sha256};

    // Hashing a large macOS cursor TIFF costs milliseconds, and the image
    // rarely changes between ticks.
    let hotspot = [data.hotspot.x.to_bits(), data.hotspot.y.to_bits()];
    if let Some((image, cached_hotspot, cursor_id)) = last_cursor_image
        && *image == data.image
        && *cached_hotspot == hotspot
    {
        return cursor_id.clone();
    }

    let hash_bytes = Sha256::digest(&data.image);
    let cursor_hash = Sha256::new()
        .chain_update(hash_bytes)
        .chain_update(hotspot[0].to_le_bytes())
        .chain_update(hotspot[1].to_le_bytes())
        .finalize();
    let id = u64::from_le_bytes(
        cursor_hash[..8]
            .try_into()
            .expect("sha256 produces at least 8 bytes"),
    );

    let cursor_id = if let Some(existing_id) = response.cursors.get(&id) {
        existing_id.id.to_string()
    } else {
        let cursor_id = response.next_cursor_id.to_string();
        let file_name = format!("cursor_{cursor_id}.png");
        let cursor_path = cursors_dir.join(&file_name);

        if let Ok(image) = image::load_from_memory(&data.image) {
            let rgba_image = image.into_rgba8();

            let saved = match writer {
                Some(writer) => writer.save_image(cursor_path, rgba_image),
                None => save_cursor_image(&cursor_path, &rgba_image),
            };
            if saved {
                #[cfg(target_os = "macos")]
                let shape =
                    frameever_cursor_info::CursorShapeMacOS::from_hash(&hex::encode(hash_bytes))
                        .map(Into::into);
                #[cfg(not(target_os = "macos"))]
                let shape = data.shape;
                response.cursors.insert(
                    id,
                    Cursor {
                        file_name,
                        id: response.next_cursor_id,
                        hotspot: data.hotspot,
                        shape,
                    },
                );
                response.next_cursor_id += 1;
            }
        }

        cursor_id
    };

    *last_cursor_image = response
        .cursors
        .contains_key(&id)
        .then(|| (data.image, hotspot, cursor_id.clone()));
    cursor_id
}

#[derive(Debug, Clone)]
struct CursorData {
    image: Vec<u8>,
    hotspot: XY<f64>,
    #[cfg(not(target_os = "macos"))]
    shape: Option<CursorShape>,
}

/// Cheap enough to take every tick (~0.1 ms against ~0.4 ms for the TIFF),
/// and changes whenever the TIFF would, since both come from the same image.
#[cfg(target_os = "macos")]
#[derive(PartialEq)]
struct CursorFingerprint {
    pixels: Vec<u8>,
    bitmap: (usize, usize, usize),
    size: (u64, u64),
    hotspot: (u64, u64),
}

#[cfg(not(target_os = "macos"))]
#[derive(PartialEq)]
struct CursorFingerprint;

enum CursorSample {
    /// The cursor still matches the fingerprint of the last registered image.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Unchanged,
    Read {
        fingerprint: Option<CursorFingerprint>,
        data: Option<CursorData>,
    },
}

#[cfg(not(target_os = "macos"))]
fn sample_cursor(_known: Option<&CursorFingerprint>) -> CursorSample {
    CursorSample::Read {
        fingerprint: None,
        data: get_cursor_data(),
    }
}

/// One read of the current cursor per tick: its fingerprint, and its encoded
/// image only when that fingerprint differs from `known`, both from the same
/// `NSCursor` so a shape change between two reads can't pair them wrongly.
#[cfg(target_os = "macos")]
fn sample_cursor(known: Option<&CursorFingerprint>) -> CursorSample {
    use objc::rc::autoreleasepool;
    use objc2::{ClassType, msg_send, rc::Retained};
    use objc2_app_kit::NSCursor;

    autoreleasepool(|| unsafe {
        #[allow(deprecated)]
        let Some(cursor) = NSCursor::currentSystemCursor().or_else(|| {
            let cursor: Option<Retained<NSCursor>> = msg_send![NSCursor::class(), currentCursor];
            cursor
        }) else {
            return CursorSample::Read {
                fingerprint: None,
                data: None,
            };
        };
        let fingerprint = macos_cursor_fingerprint(&cursor);
        if fingerprint.is_some() && fingerprint.as_ref() == known {
            return CursorSample::Unchanged;
        }
        CursorSample::Read {
            data: macos_cursor_data(&cursor),
            fingerprint,
        }
    })
}

#[cfg(target_os = "macos")]
fn macos_cursor_fingerprint(cursor: &objc2_app_kit::NSCursor) -> Option<CursorFingerprint> {
    use core_graphics::image::CGImageRef;
    use foreign_types_shared::ForeignTypeRef;
    use objc::{sel, sel_impl};
    use objc2::{msg_send, rc::Retained};
    use objc2_app_kit::NSImage;

    unsafe {
        let image: Option<Retained<NSImage>> = msg_send![cursor, image];
        let image = image?;
        let size = image.size();
        let hotspot = cursor.hotSpot();
        let image_ptr = Retained::as_ptr(&image) as *mut objc::runtime::Object;
        let nil = std::ptr::null_mut::<objc::runtime::Object>();
        // `CGImageForProposedRect:context:hints:` returns an autoreleased
        // CGImageRef, valid for the caller's autorelease pool.
        let cg_image: *mut std::ffi::c_void = objc::msg_send![
            image_ptr,
            CGImageForProposedRect: std::ptr::null_mut::<std::ffi::c_void>()
            context: nil
            hints: nil
        ];
        if cg_image.is_null() {
            return None;
        }
        let cg_image = CGImageRef::from_ptr(cg_image.cast());
        Some(CursorFingerprint {
            pixels: cg_image.data().bytes().to_vec(),
            bitmap: (
                cg_image.width(),
                cg_image.height(),
                cg_image.bytes_per_row(),
            ),
            size: (size.width.to_bits(), size.height.to_bits()),
            hotspot: (hotspot.x.to_bits(), hotspot.y.to_bits()),
        })
    }
}

#[cfg(target_os = "macos")]
fn macos_cursor_data(cursor: &objc2_app_kit::NSCursor) -> Option<CursorData> {
    use objc2::{msg_send, rc::Retained};
    use objc2_app_kit::NSImage;

    unsafe {
        // AppKit can return nil for transient system cursors despite NSCursor.image's nonnull annotation.
        let image: Option<Retained<NSImage>> = msg_send![cursor, image];
        let image = image?;
        let size = image.size();
        let hotspot = cursor.hotSpot();
        if !size.width.is_finite()
            || !size.height.is_finite()
            || size.width <= 0.0
            || size.height <= 0.0
            || !hotspot.x.is_finite()
            || !hotspot.y.is_finite()
        {
            return None;
        }

        let image_data = image.TIFFRepresentation()?;
        let image = image_data.as_bytes_unchecked().to_vec();

        Some(CursorData {
            image,
            hotspot: XY::new(hotspot.x / size.width, hotspot.y / size.height),
        })
    }
}

#[cfg(all(test, target_os = "macos"))]
mod macos_cursor_tests {
    use super::{macos_cursor_data, macos_cursor_fingerprint};
    use objc2::{AllocAnyThread, class, msg_send, rc::Retained, runtime::AnyObject};
    use objc2_app_kit::{NSCursor, NSImage};

    #[test]
    fn cursor_without_image_is_skipped() {
        let cursor = unsafe { NSCursor::new() };
        assert!(macos_cursor_data(&cursor).is_none());
    }

    #[test]
    fn zero_sized_cursor_is_skipped() {
        let image = unsafe { NSImage::initWithSize(NSImage::alloc(), Default::default()) };
        let cursor = NSCursor::initWithImage_hotSpot(NSCursor::alloc(), &image, Default::default());
        assert!(macos_cursor_data(&cursor).is_none());
    }

    fn cursor_with(color: [u8; 4]) -> Retained<NSCursor> {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(8, 8, image::Rgba(color))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let png = png.into_inner();
        let data: Retained<AnyObject> = unsafe {
            msg_send![class!(NSData), dataWithBytes: png.as_ptr().cast::<std::ffi::c_void>(), length: png.len()]
        };
        let image: Retained<NSImage> = unsafe { msg_send![NSImage::alloc(), initWithData: &*data] };
        NSCursor::initWithImage_hotSpot(NSCursor::alloc(), &image, Default::default())
    }

    #[test]
    fn the_fingerprint_tells_cursor_shapes_apart_without_encoding_them() {
        let arrow = macos_cursor_fingerprint(&cursor_with([20, 40, 80, 255])).unwrap();
        let same = macos_cursor_fingerprint(&cursor_with([20, 40, 80, 255])).unwrap();
        let recolored = macos_cursor_fingerprint(&cursor_with([200, 40, 80, 255])).unwrap();
        assert!(arrow == same);
        assert!(arrow != recolored);
        assert!(!arrow.pixels.is_empty());
    }

    #[test]
    fn a_cursor_without_an_image_has_no_fingerprint() {
        let cursor = unsafe { NSCursor::new() };
        assert!(macos_cursor_fingerprint(&cursor).is_none());
    }

    #[test]
    fn valid_cursor_keeps_image_and_hotspot() {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(8, 8, image::Rgba([20, 40, 80, 255]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let png = png.into_inner();
        let data: Retained<AnyObject> = unsafe {
            msg_send![class!(NSData), dataWithBytes: png.as_ptr().cast::<std::ffi::c_void>(), length: png.len()]
        };
        let image: Retained<NSImage> = unsafe { msg_send![NSImage::alloc(), initWithData: &*data] };
        let cursor = NSCursor::initWithImage_hotSpot(NSCursor::alloc(), &image, Default::default());
        let image = unsafe { cursor.image() };
        let expected_image = unsafe {
            image
                .TIFFRepresentation()
                .unwrap()
                .as_bytes_unchecked()
                .to_vec()
        };
        let size = unsafe { image.size() };
        let hotspot = unsafe { cursor.hotSpot() };
        let actual = macos_cursor_data(&cursor).unwrap();

        assert_eq!(actual.image, expected_image);
        assert_eq!(actual.hotspot.x, hotspot.x / size.width);
        assert_eq!(actual.hotspot.y, hotspot.y / size.height);
    }
}

#[cfg(windows)]
fn get_cursor_data() -> Option<CursorData> {
    use windows::Win32::Foundation::{HWND, POINT};
    use windows::Win32::Graphics::Gdi::{
        BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
        DeleteDC, DeleteObject, GetDC, GetObjectA, ReleaseDC, SelectObject,
    };
    use windows::Win32::UI::WindowsAndMessaging::{CURSORINFO, CURSORINFO_FLAGS, GetCursorInfo};
    use windows::Win32::UI::WindowsAndMessaging::{DI_NORMAL, DrawIconEx, GetIconInfo, ICONINFO};

    unsafe {
        // Get cursor info
        let mut cursor_info = CURSORINFO {
            cbSize: std::mem::size_of::<CURSORINFO>() as u32,
            flags: CURSORINFO_FLAGS(0),
            hCursor: Default::default(),
            ptScreenPos: POINT::default(),
        };

        if GetCursorInfo(&mut cursor_info).is_err() {
            return None;
        }

        if cursor_info.hCursor.is_invalid() {
            return None;
        }

        // Rendering, trimming and PNG-encoding the cursor every tick only to hash it is wasted
        // while the shape is unchanged. Keyed on the handle, so a cursor scheme change that keeps
        // the system cursor handles shows the old image until the shape changes; key on the
        // bitmap contents instead if that ever matters.
        thread_local! {
            static LAST_CURSOR: std::cell::RefCell<Option<(usize, CursorData)>> =
                const { std::cell::RefCell::new(None) };
        }
        let handle = cursor_info.hCursor.0 as usize;
        if let Some(cached) = LAST_CURSOR.with_borrow(|last| {
            last.as_ref()
                .filter(|(last_handle, _)| *last_handle == handle)
                .map(|(_, data)| data.clone())
        }) {
            return Some(cached);
        }

        // Get icon info
        let mut icon_info = ICONINFO::default();
        if GetIconInfo(cursor_info.hCursor.into(), &mut icon_info).is_err() {
            return None;
        }

        // Get bitmap info for the cursor
        let mut bitmap = BITMAP::default();
        let bitmap_handle = if !icon_info.hbmColor.is_invalid() {
            icon_info.hbmColor
        } else {
            icon_info.hbmMask
        };

        if GetObjectA(
            bitmap_handle.into(),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bitmap as *mut _ as *mut _),
        ) == 0
        {
            // Clean up handles
            if !icon_info.hbmColor.is_invalid() {
                let _ = DeleteObject(icon_info.hbmColor.into());
            }
            if !icon_info.hbmMask.is_invalid() {
                let _ = DeleteObject(icon_info.hbmMask.into());
            }
            return None;
        }

        // Create DCs
        let screen_dc = GetDC(Some(HWND::default()));
        let mem_dc = CreateCompatibleDC(Some(screen_dc));

        // Get cursor dimensions
        let width = bitmap.bmWidth;
        let height = if icon_info.hbmColor.is_invalid() && bitmap.bmHeight > 0 {
            // For mask cursors, the height is doubled (AND mask + XOR mask)
            bitmap.bmHeight / 2
        } else {
            bitmap.bmHeight
        };

        // Create bitmap info header for 32-bit RGBA
        let bi = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height, // Negative for top-down DIB
            biPlanes: 1,
            biBitCount: 32, // 32-bit RGBA
            biCompression: 0,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        };

        let bitmap_info = BITMAPINFO {
            bmiHeader: bi,
            bmiColors: [Default::default()],
        };

        // Create DIB section
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let dib = CreateDIBSection(
            Some(mem_dc),
            &bitmap_info,
            DIB_RGB_COLORS,
            &mut bits,
            None,
            0,
        );

        if dib.is_err() {
            // Clean up
            let _ = DeleteDC(mem_dc);
            ReleaseDC(Some(HWND::default()), screen_dc);
            if !icon_info.hbmColor.is_invalid() {
                let _ = DeleteObject(icon_info.hbmColor.into());
            }
            if !icon_info.hbmMask.is_invalid() {
                let _ = DeleteObject(icon_info.hbmMask.into());
            }
            return None;
        }

        let dib = dib.unwrap();

        // Select DIB into DC
        let old_bitmap = SelectObject(mem_dc, dib.into());

        // Draw the cursor onto our bitmap with transparency
        if DrawIconEx(
            mem_dc,
            0,
            0,
            cursor_info.hCursor.into(),
            0, // Use actual size
            0, // Use actual size
            0,
            None,
            DI_NORMAL,
        )
        .is_err()
        {
            // Clean up
            SelectObject(mem_dc, old_bitmap);
            let _ = DeleteObject(dib.into());
            let _ = DeleteDC(mem_dc);
            ReleaseDC(Some(HWND::default()), screen_dc);
            if !icon_info.hbmColor.is_invalid() {
                let _ = DeleteObject(icon_info.hbmColor.into());
            }
            if !icon_info.hbmMask.is_invalid() {
                let _ = DeleteObject(icon_info.hbmMask.into());
            }
            return None;
        }

        // Get image data
        let size = (width * height * 4) as usize;
        let mut image_data = vec![0u8; size];
        std::ptr::copy_nonoverlapping(bits, image_data.as_mut_ptr() as *mut _, size);

        // Calculate hotspot
        let mut hotspot_x = if !icon_info.fIcon.as_bool() {
            icon_info.xHotspot as f64 / width as f64
        } else {
            0.5
        };

        let mut hotspot_y = if !icon_info.fIcon.as_bool() {
            icon_info.yHotspot as f64 / height as f64
        } else {
            0.5
        };

        // Cleanup
        SelectObject(mem_dc, old_bitmap);
        let _ = DeleteObject(dib.into());
        let _ = DeleteDC(mem_dc);
        ReleaseDC(Some(HWND::default()), screen_dc);
        if !icon_info.hbmColor.is_invalid() {
            let _ = DeleteObject(icon_info.hbmColor.into());
        }
        if !icon_info.hbmMask.is_invalid() {
            let _ = DeleteObject(icon_info.hbmMask.into());
        }

        // Process the image data to ensure proper alpha channel
        for i in (0..size).step_by(4) {
            // Windows DIB format is BGRA, we need to:
            // 1. Swap B and R channels
            image_data.swap(i, i + 2); // R <- B

            // 2. Pre-multiply alpha if needed
            // This is already handled by DrawIconEx
        }

        // Convert to RGBA image
        let mut rgba_image = image::RgbaImage::from_raw(width as u32, height as u32, image_data)?;

        // For text cursor (I-beam), enhance visibility by adding a shadow/outline
        // Check if this is likely a text cursor by examining dimensions and pixels
        let is_text_cursor = width <= 20 && height >= 20 && width <= height / 2;

        if is_text_cursor {
            // Add a subtle shadow/outline to make it visible on white backgrounds
            for y in 0..height as u32 {
                for x in 0..width as u32 {
                    let pixel = rgba_image.get_pixel(x, y);
                    // If this is a solid pixel of the cursor
                    if pixel[3] > 200 {
                        // If alpha is high (visible pixel)
                        // Add shadow pixels around it
                        for dx in [-1, 0, 1].iter() {
                            for dy in [-1, 0, 1].iter() {
                                let nx = x as i32 + dx;
                                let ny = y as i32 + dy;

                                // Skip if out of bounds or same pixel
                                if nx < 0
                                    || ny < 0
                                    || nx >= width
                                    || ny >= height
                                    || (*dx == 0 && *dy == 0)
                                {
                                    continue;
                                }

                                let nx = nx as u32;
                                let ny = ny as u32;

                                let shadow_pixel = rgba_image.get_pixel(nx, ny);
                                // Only add shadow where there isn't already content
                                if shadow_pixel[3] < 100 {
                                    rgba_image.put_pixel(nx, ny, image::Rgba([0, 0, 0, 100]));
                                }
                            }
                        }
                    }
                }
            }
        }

        // Find the bounds of non-transparent pixels to trim whitespace
        let mut min_x = width as u32;
        let mut min_y = height as u32;
        let mut max_x = 0u32;
        let mut max_y = 0u32;

        let mut has_content = false;

        for y in 0..height as u32 {
            for x in 0..width as u32 {
                let pixel = rgba_image.get_pixel(x, y);
                if pixel[3] > 0 {
                    // If pixel has any opacity
                    has_content = true;
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
        }

        // Only trim if we found content and there's actually whitespace to trim
        let trimmed_image = if has_content
            && (min_x > 0 || min_y > 0 || max_x < width as u32 - 1 || max_y < height as u32 - 1)
        {
            // Add a small padding (2 pixels) around the content
            let padding = 2u32;
            let trim_min_x = min_x.saturating_sub(padding);
            let trim_min_y = min_y.saturating_sub(padding);
            let trim_max_x = (max_x + padding).min(width as u32 - 1);
            let trim_max_y = (max_y + padding).min(height as u32 - 1);

            let trim_width = trim_max_x - trim_min_x + 1;
            let trim_height = trim_max_y - trim_min_y + 1;

            // Create a new image with the trimmed dimensions
            let mut trimmed = image::RgbaImage::new(trim_width, trim_height);

            // Copy the content to the new image
            for y in 0..trim_height {
                for x in 0..trim_width {
                    let src_x = trim_min_x + x;
                    let src_y = trim_min_y + y;
                    let pixel = rgba_image.get_pixel(src_x, src_y);
                    trimmed.put_pixel(x, y, *pixel);
                }
            }

            // Adjust hotspot coordinates for the trimmed image
            hotspot_x = (hotspot_x * width as f64 - trim_min_x as f64) / trim_width as f64;
            hotspot_y = (hotspot_y * height as f64 - trim_min_y as f64) / trim_height as f64;

            trimmed
        } else {
            rgba_image
        };

        // Convert to PNG format
        let mut png_data = Vec::new();
        trimmed_image
            .write_to(
                &mut std::io::Cursor::new(&mut png_data),
                image::ImageFormat::Png,
            )
            .ok()?;

        let data = CursorData {
            image: png_data,
            hotspot: XY::new(hotspot_x, hotspot_y),
            shape: CursorShape::try_from(&cursor_info.hCursor).ok(),
        };
        LAST_CURSOR.set(Some((handle, data.clone())));
        Some(data)
    }
}

#[cfg(test)]
mod input_epoch_tests {
    use super::*;

    #[test]
    fn primed_input_waits_for_the_gate_and_then_starts_at_the_arm_point() {
        let start_time = Timestamps::now();
        assert_eq!(input_epoch(None, start_time), Some(start_time.instant()));

        let gate = RecordingStartGate::new();
        assert_eq!(input_epoch(Some(&gate), start_time), None);

        let armed = Timestamps::now() + std::time::Duration::from_millis(250);
        gate.arm_at(armed);
        assert_eq!(input_epoch(Some(&gate), start_time), Some(armed.instant()));
    }

    #[test]
    fn an_arm_point_before_the_pipeline_epoch_is_clamped_to_it() {
        let gate = RecordingStartGate::new();
        gate.arm();
        let start_time = Timestamps::now() + std::time::Duration::from_millis(250);
        assert_eq!(
            input_epoch(Some(&gate), start_time),
            Some(start_time.instant())
        );
    }
}

#[cfg(test)]
mod incremental_writer_tests {
    use super::*;
    use std::time::Duration;

    fn response(events: usize) -> CursorActorResponse {
        CursorActorResponse {
            cursors: Cursors::default(),
            next_cursor_id: 1,
            moves: (0..events)
                .map(|i| CursorMoveEvent {
                    active_modifiers: vec![],
                    cursor_id: "0".to_string(),
                    time_ms: i as f64 * 16.0,
                    x: i as f64 / events as f64,
                    y: 0.5,
                })
                .collect(),
            clicks: (0..events / 10)
                .map(|i| CursorClickEvent {
                    active_modifiers: vec![],
                    cursor_num: 0,
                    cursor_id: "0".to_string(),
                    time_ms: i as f64 * 160.0,
                    down: i % 2 == 0,
                })
                .collect(),
            keyboard_presses: (0..events / 10)
                .map(|i| KeyPressEvent {
                    key: "a".to_string(),
                    key_code: "KeyA".to_string(),
                    time_ms: i as f64 * 160.0,
                    down: i % 2 == 0,
                })
                .collect(),
            input_events: (0..events / 10)
                .map(|i| InputEvent {
                    time_ms: i as f64 * 160.0,
                    kind: frameever_project::input_display::InputEventKind::Wheel {
                        up: i % 2 == 0,
                    },
                })
                .collect(),
        }
    }

    fn outputs(dir: &Path, name: &str) -> IncrementalCaptureOutputs {
        IncrementalCaptureOutputs {
            cursor: Some(dir.join(format!("{name}-cursor.json"))),
            keyboard: Some(dir.join(format!("{name}-keyboard.bin"))),
            input: Some(dir.join(format!("{name}-input.bin"))),
        }
    }

    #[test]
    fn writer_thread_produces_the_same_files_as_inline_flushes() {
        let dir = tempfile::tempdir().unwrap();
        let full = response(500);

        let inline = outputs(dir.path(), "inline");
        IncrementalSnapshot::capture(&inline, &full).write(&inline);

        let threaded = outputs(dir.path(), "threaded");
        let writer = CursorFileWriter::spawn(threaded.clone()).unwrap();
        writer.flush(|| IncrementalSnapshot::capture(&threaded, &response(10)));
        writer.finish(Some(IncrementalSnapshot::capture(&threaded, &full)));

        for (a, b) in [
            (&inline.cursor, &threaded.cursor),
            (&inline.keyboard, &threaded.keyboard),
            (&inline.input, &threaded.input),
        ] {
            let (a, b) = (a.as_ref().unwrap(), b.as_ref().unwrap());
            assert_eq!(std::fs::read(a).unwrap(), std::fs::read(b).unwrap());
        }
        assert_eq!(
            InputEvents::load_from_file(threaded.input.as_ref().unwrap())
                .unwrap()
                .events,
            full.input_events
        );
    }

    #[cfg(unix)]
    #[test]
    fn flushes_do_not_wait_for_a_blocked_writer() {
        use std::ffi::CString;
        use std::io::Read;
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::fs::OpenOptionsExt;

        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("cursor.json");
        let fifo_c = CString::new(fifo.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(fifo_c.as_ptr(), 0o600) }, 0);
        let outputs = IncrementalCaptureOutputs {
            cursor: Some(fifo.clone()),
            keyboard: Some(dir.path().join("keyboard.bin")),
            input: None,
        };

        // Opening a FIFO for writing blocks until a reader arrives, which
        // stands in for a stalled output volume.
        let writer = CursorFileWriter::spawn(outputs.clone()).unwrap();
        let started = Instant::now();
        for events in [10, 20, 30, 40] {
            writer.flush(|| IncrementalSnapshot::capture(&outputs, &response(events)));
        }
        assert!(writer.save_image(
            dir.path().join("cursor_0.png"),
            image::RgbaImage::from_pixel(8, 8, image::Rgba([20, 40, 80, 255])),
        ));
        assert!(started.elapsed() < Duration::from_millis(500));

        let mut drain = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&fifo)
            .unwrap();
        let done = Arc::new(AtomicBool::new(false));
        let drainer = {
            let done = done.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                while !done.load(Ordering::Acquire) {
                    if !matches!(drain.read(&mut buf), Ok(n) if n > 0) {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                }
            })
        };

        let final_response = response(50);
        let unsaved = writer.finish(Some(IncrementalSnapshot::capture(
            &outputs,
            &final_response,
        )));
        done.store(true, Ordering::Release);
        drainer.join().unwrap();

        assert!(unsaved.is_empty());
        assert!(dir.path().join("cursor_0.png").exists());
        let expected = dir.path().join("expected-keyboard.bin");
        flush_keyboard_data(&expected, &final_response.keyboard_presses);
        assert_eq!(
            std::fs::read(dir.path().join("keyboard.bin")).unwrap(),
            std::fs::read(expected).unwrap()
        );
    }

    #[test]
    fn unsaved_cursor_images_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        let writer = CursorFileWriter::spawn(IncrementalCaptureOutputs {
            cursor: None,
            keyboard: None,
            input: None,
        })
        .unwrap();
        let missing = dir.path().join("missing").join("cursor_0.png");
        assert!(writer.save_image(
            missing.clone(),
            image::RgbaImage::from_pixel(8, 8, image::Rgba([20, 40, 80, 255])),
        ));
        let saved = dir.path().join("cursor_1.png");
        assert!(writer.save_image(
            saved.clone(),
            image::RgbaImage::from_pixel(8, 8, image::Rgba([20, 40, 80, 255])),
        ));
        assert_eq!(writer.finish(None), vec![missing]);
        assert!(saved.exists());
    }

    #[test]
    fn cursor_images_are_retried_until_storage_recovers() {
        let dir = tempfile::tempdir().unwrap();
        let writer = CursorFileWriter::spawn(IncrementalCaptureOutputs {
            cursor: None,
            keyboard: None,
            input: None,
        })
        .unwrap();
        let cursors_dir = dir.path().join("cursors");
        let path = cursors_dir.join("cursor_0.png");
        assert!(writer.save_image(
            path.clone(),
            image::RgbaImage::from_pixel(8, 8, image::Rgba([20, 40, 80, 255])),
        ));
        std::thread::sleep(Duration::from_millis(100));
        assert!(!path.exists());
        std::fs::create_dir_all(&cursors_dir).unwrap();
        let deadline = Instant::now() + CURSOR_IMAGE_RETRY_INTERVAL * 3;
        while !path.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(path.exists());
        assert!(writer.finish(None).is_empty());
    }
}

#[cfg(test)]
mod cursor_image_tests {
    use super::*;
    use std::time::Duration;

    fn png(color: [u8; 4]) -> Vec<u8> {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(8, 8, image::Rgba(color))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        png.into_inner()
    }

    fn cursor_data(image: Vec<u8>) -> CursorData {
        CursorData {
            image,
            hotspot: XY::new(0.0, 0.0),
            #[cfg(not(target_os = "macos"))]
            shape: None,
        }
    }

    fn empty_response() -> CursorActorResponse {
        CursorActorResponse {
            cursors: Cursors::default(),
            next_cursor_id: 0,
            moves: vec![],
            clicks: vec![],
            keyboard_presses: vec![],
            input_events: vec![],
        }
    }

    fn clicks_recorded(clicks: &[CursorClickEvent]) -> Vec<(u8, bool, f64)> {
        clicks
            .iter()
            .map(|click| (click.cursor_num, click.down, click.time_ms))
            .collect()
    }

    #[test]
    fn a_hold_only_raw_input_sees_is_a_click_down_and_up_at_the_events_times() {
        use crate::mouse_hub::testing::ScriptedHub;
        let hub = ScriptedHub::new();
        let mut events = hub.subscribe();
        let mut clicks = CursorClicks::default();
        let epoch = Instant::now();
        let at = |ms| epoch + Duration::from_millis(ms);
        clicks.keep_up(events.take(), &[false; 6]);
        let mut recorded = Vec::new();
        let mut changed = Vec::new();

        for (tick_ms, raw) in [
            (16, None),
            (32, Some((21, true))),
            (48, None),
            (64, Some((55, false))),
            (80, None),
        ] {
            if let Some((ms, down)) = raw {
                hub.press(at(ms), 2, down);
            }
            changed.push(clicks.follow(events.take(), &[false; 6]));
            clicks.record(epoch, tick_ms as f64, "arrow", &mut recorded);
        }

        assert_eq!(changed, [false, true, false, true, false]);
        assert_eq!(
            clicks_recorded(&recorded),
            vec![(2, true, 21.0), (2, false, 55.0)]
        );
    }

    #[test]
    fn a_press_only_the_poll_sees_is_a_click_at_the_tick_and_times_never_go_backwards() {
        use crate::mouse_hub::testing::ScriptedHub;
        let hub = ScriptedHub::new();
        let mut events = hub.subscribe();
        let mut clicks = CursorClicks::default();
        let epoch = Instant::now();
        clicks.keep_up(events.take(), &[false; 6]);
        let mut recorded = Vec::new();

        assert!(clicks.follow(events.take(), &[false, true]));
        clicks.record(epoch, 16.0, "arrow", &mut recorded);
        hub.press(epoch + Duration::from_millis(5), 1, false);
        hub.press(epoch + Duration::from_millis(40), 3, true);
        assert!(clicks.follow(events.take(), &[false, false]));
        clicks.record(epoch, 32.0, "arrow", &mut recorded);

        assert_eq!(
            clicks_recorded(&recorded),
            vec![(1, true, 16.0), (1, false, 16.0), (3, true, 32.0)]
        );
    }

    #[test]
    fn an_unchanged_cursor_image_reuses_its_id_without_hashing() {
        let dir = tempfile::tempdir().unwrap();
        let mut response = empty_response();
        let mut last = None;
        let red = png([255, 0, 0, 255]);

        assert_eq!(
            cursor_id_for_image(
                cursor_data(red.clone()),
                &mut response,
                dir.path(),
                None,
                &mut last
            ),
            "0"
        );
        assert_eq!(response.cursors.len(), 1);

        // The hash path would register this image again; the fast path never looks.
        response.cursors.clear();
        assert_eq!(
            cursor_id_for_image(cursor_data(red), &mut response, dir.path(), None, &mut last),
            "0"
        );
        assert!(response.cursors.is_empty());
    }

    #[test]
    fn a_changed_cursor_image_gets_hashed_and_a_new_id() {
        let dir = tempfile::tempdir().unwrap();
        let mut response = empty_response();
        let mut last = None;
        let red = png([255, 0, 0, 255]);
        let blue = png([0, 0, 255, 255]);

        for (image, expected) in [(red.clone(), "0"), (blue, "1"), (red, "0")] {
            assert_eq!(
                cursor_id_for_image(
                    cursor_data(image),
                    &mut response,
                    dir.path(),
                    None,
                    &mut last
                ),
                expected
            );
        }
        assert_eq!(response.cursors.len(), 2);
        assert!(dir.path().join("cursor_0.png").exists());
        assert!(dir.path().join("cursor_1.png").exists());
    }

    #[test]
    fn identical_images_with_different_hotspots_keep_distinct_cursor_ids() {
        let dir = tempfile::tempdir().unwrap();
        let mut response = empty_response();
        let mut last = None;
        let image = png([255, 0, 0, 255]);
        let origin = XY::new(0.0, 0.0);
        let horizontal = XY::new(0.5, 0.0);
        let vertical = XY::new(0.0, 0.5);

        for reset_cache in [false, true] {
            for (hotspot, expected) in [
                (origin, "0"),
                (horizontal, "1"),
                (vertical, "2"),
                (origin, "0"),
            ] {
                if reset_cache {
                    last = None;
                }
                let mut data = cursor_data(image.clone());
                data.hotspot = hotspot;
                let id = cursor_id_for_image(data, &mut response, dir.path(), None, &mut last);
                assert_eq!(id, expected);
                let recorded = response
                    .cursors
                    .values()
                    .find(|cursor| cursor.id.to_string() == id)
                    .unwrap();
                assert_eq!(recorded.hotspot, hotspot);
            }
        }
        assert_eq!(response.cursors.len(), 3);
        assert_eq!(response.next_cursor_id, 3);
    }

    #[test]
    fn a_cursor_image_that_fails_to_decode_is_not_cached() {
        let dir = tempfile::tempdir().unwrap();
        let mut response = empty_response();
        let mut last = None;

        let id = cursor_id_for_image(
            cursor_data(b"not an image".to_vec()),
            &mut response,
            dir.path(),
            None,
            &mut last,
        );
        assert_eq!(id, "0");
        assert!(response.cursors.is_empty());
        assert!(last.is_none());
    }

    #[test]
    fn a_cursor_image_that_fails_to_save_is_retried() {
        let dir = tempfile::tempdir().unwrap();
        let mut response = empty_response();
        let mut last = None;
        let red = png([255, 0, 0, 255]);

        // A directory at the cursor's path makes the PNG write fail.
        let cursor_path = dir.path().join("cursor_0.png");
        std::fs::create_dir(&cursor_path).unwrap();
        cursor_id_for_image(
            cursor_data(red.clone()),
            &mut response,
            dir.path(),
            None,
            &mut last,
        );
        assert!(response.cursors.is_empty());
        assert!(last.is_none());

        std::fs::remove_dir(&cursor_path).unwrap();
        assert_eq!(
            cursor_id_for_image(cursor_data(red), &mut response, dir.path(), None, &mut last),
            "0"
        );
        assert_eq!(response.cursors.len(), 1);
        assert!(cursor_path.is_file());
    }
}

fn stationary_shape_check_interval(since_activity: std::time::Duration) -> std::time::Duration {
    if since_activity < STATIONARY_SHAPE_SETTLE {
        STATIONARY_SHAPE_CHECK_INTERVAL
    } else {
        SETTLED_SHAPE_CHECK_INTERVAL
    }
}

#[cfg(test)]
mod stationary_shape_tests {
    use super::{records_cursor_move, should_sample_cursor_image, still_shape_confirmation};
    use frameever_project::{
        CursorEvents, CursorMoveEvent, MIN_VISIBLE_CURSOR_SHAPE_MS, SHORT_CURSOR_SHAPE_DEBOUNCE_MS,
    };

    fn cursor_move(time_ms: f64, x: f64, cursor_id: &str) -> CursorMoveEvent {
        CursorMoveEvent {
            active_modifiers: vec![],
            cursor_id: cursor_id.into(),
            time_ms,
            x,
            y: 0.5,
        }
    }

    #[test]
    fn a_resting_pointer_slows_its_shape_checks_after_settling() {
        use super::{
            SETTLED_SHAPE_CHECK_INTERVAL, STATIONARY_SHAPE_CHECK_INTERVAL, STATIONARY_SHAPE_SETTLE,
            stationary_shape_check_interval,
        };
        use std::time::Duration;
        assert_eq!(
            stationary_shape_check_interval(Duration::ZERO),
            STATIONARY_SHAPE_CHECK_INTERVAL
        );
        assert_eq!(
            stationary_shape_check_interval(
                STATIONARY_SHAPE_SETTLE.saturating_sub(Duration::from_millis(1))
            ),
            STATIONARY_SHAPE_CHECK_INTERVAL
        );
        assert_eq!(
            stationary_shape_check_interval(STATIONARY_SHAPE_SETTLE),
            SETTLED_SHAPE_CHECK_INTERVAL
        );
    }

    #[test]
    fn a_still_pointer_checks_its_shape_only_when_the_check_is_due() {
        assert!(!should_sample_cursor_image(false, false, true, false));
        assert!(should_sample_cursor_image(false, false, true, true));
        assert!(should_sample_cursor_image(true, false, true, false));
        assert!(should_sample_cursor_image(false, true, true, false));
        assert!(should_sample_cursor_image(false, false, false, false));
    }

    #[test]
    fn a_shape_change_under_a_still_pointer_is_recorded_as_a_move() {
        assert!(records_cursor_move(false, Some("1"), "2"));
        assert!(!records_cursor_move(false, Some("1"), "1"));
        assert!(!records_cursor_move(false, None, "1"));
        assert!(records_cursor_move(true, Some("1"), "1"));
        assert!(records_cursor_move(true, None, "1"));
    }

    #[test]
    fn a_final_still_shape_change_lasts_until_the_stop() {
        let mut moves = vec![
            cursor_move(0.0, 0.2, "arrow"),
            cursor_move(500.0, 0.4, "arrow"),
            cursor_move(3000.0, 0.4, "ibeam"),
        ];
        let confirmation = still_shape_confirmation(&moves, 10_000.0).unwrap();
        assert_eq!(confirmation.time_ms, 10_000.0);
        assert_eq!(confirmation.cursor_id, "ibeam");
        assert_eq!((confirmation.x, confirmation.y), (0.4, 0.5));
        moves.push(confirmation);

        let events = CursorEvents {
            moves,
            clicks: vec![],
        };
        let mut debounced = events.clone();
        debounced.stabilize_short_lived_cursor_shapes(None, SHORT_CURSOR_SHAPE_DEBOUNCE_MS);
        assert_eq!(debounced.moves[2].cursor_id, "ibeam");
        assert_eq!(debounced.moves[3].cursor_id, "ibeam");
        let mut held = events;
        held.hold_brief_cursor_shapes(None, MIN_VISIBLE_CURSOR_SHAPE_MS);
        assert_eq!(held.moves[2].cursor_id, "ibeam");
        assert_eq!(held.moves[3].cursor_id, "ibeam");
    }

    #[test]
    fn recordings_that_end_moving_get_no_closing_move() {
        let moving = [
            cursor_move(0.0, 0.2, "arrow"),
            cursor_move(500.0, 0.4, "ibeam"),
        ];
        assert!(still_shape_confirmation(&moving, 10_000.0).is_none());
        let unchanged = [
            cursor_move(0.0, 0.4, "arrow"),
            cursor_move(500.0, 0.4, "arrow"),
        ];
        assert!(still_shape_confirmation(&unchanged, 10_000.0).is_none());
        let shape_only = [
            cursor_move(0.0, 0.4, "arrow"),
            cursor_move(500.0, 0.4, "ibeam"),
        ];
        assert!(still_shape_confirmation(&shape_only, 500.0).is_none());
        assert!(still_shape_confirmation(&shape_only[..1], 10_000.0).is_none());
    }
}

#[cfg(all(test, windows))]
mod window_cursor_tests {
    use super::window_crop_on_display;
    use scap_targets::bounds::{PhysicalBounds, PhysicalPosition, PhysicalSize};

    fn bounds(x: f64, y: f64, width: f64, height: f64) -> PhysicalBounds {
        PhysicalBounds::new(
            PhysicalPosition::new(x, y),
            PhysicalSize::new(width, height),
        )
    }

    #[test]
    fn the_cursor_crop_follows_the_window_when_it_moves() {
        let display = bounds(-1920.0, 0.0, 1920.0, 1080.0);
        let started = window_crop_on_display(bounds(-1720.0, 200.0, 800.0, 600.0), display);
        let moved = window_crop_on_display(bounds(-1320.0, 350.0, 800.0, 600.0), display);

        assert_ne!(started, moved);
        assert_eq!(
            moved,
            frameever_cursor_capture::CursorCropBounds::new_windows(bounds(
                600.0, 350.0, 800.0, 600.0
            ))
        );
    }
}

#[cfg(all(test, windows))]
pub(crate) mod test_input {
    use super::CursorActorResponse;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };
    use std::time::Duration;
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT,
        KEYEVENTF_KEYUP, MOUSE_EVENT_FLAGS, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP,
        MOUSEEVENTF_MOVE, MOUSEINPUT, SendInput, VK_F20,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CURSORINFO, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
        GetCursorInfo, GetCursorPos, MSG, PM_REMOVE, PeekMessageW, RegisterClassW,
        SW_SHOWNOACTIVATE, ShowWindow, TranslateMessage, WNDCLASSW, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    };
    use windows::core::{PCWSTR, w};

    pub(crate) const REQUIRE_VAR: &str = "FRAMEEVER_REQUIRE_INPUT_INJECTION";

    pub(crate) fn injection_required() -> bool {
        std::env::var_os(REQUIRE_VAR).is_some()
    }

    fn mouse(dx: i32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx,
                    dy: 0,
                    mouseData: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    fn key(flags: KEYBD_EVENT_FLAGS) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_F20,
                    wScan: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    fn send(inputs: &[INPUT]) -> usize {
        unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) as usize }
    }

    unsafe extern "system" fn target_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    fn click_target() -> Option<HWND> {
        unsafe {
            let instance: HINSTANCE = GetModuleHandleW(PCWSTR::null()).ok()?.into();
            let class = WNDCLASSW {
                lpfnWndProc: Some(target_proc),
                hInstance: instance,
                lpszClassName: w!("FrameEverInputRecorderTestTarget"),
                ..Default::default()
            };
            RegisterClassW(&class);
            let mut at = POINT::default();
            GetCursorPos(&mut at).ok()?;
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("FrameEverInputRecorderTestTarget"),
                w!(""),
                WS_POPUP,
                at.x - 100,
                at.y - 100,
                200,
                200,
                None,
                None,
                Some(instance),
                None,
            )
            .ok()?;
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            Some(hwnd)
        }
    }

    fn pump() {
        let mut msg = MSG::default();
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    pub(crate) struct Injector {
        stop: Arc<AtomicBool>,
        sent: Arc<AtomicUsize>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl Injector {
        pub(crate) fn start_if_required() -> Option<Self> {
            if !injection_required() {
                eprintln!(
                    "{REQUIRE_VAR} not set: no input is injected; checking only what needs none"
                );
                return None;
            }
            let stop = Arc::new(AtomicBool::new(false));
            let sent = Arc::new(AtomicUsize::new(0));
            let (ready_tx, ready_rx) = std::sync::mpsc::channel();
            let thread = std::thread::spawn({
                let stop = stop.clone();
                let sent = sent.clone();
                move || {
                    let target = click_target();
                    ready_tx.send(target.is_some()).ok();
                    let Some(target) = target else {
                        return;
                    };
                    let mut step = 0_i32;
                    while !stop.load(Ordering::Relaxed) {
                        let dx = if step % 2 == 0 { 6 } else { -6 };
                        let down = [
                            mouse(dx, MOUSEEVENTF_MOVE),
                            mouse(0, MOUSEEVENTF_MIDDLEDOWN),
                            key(KEYBD_EVENT_FLAGS(0)),
                        ];
                        sent.fetch_add(send(&down), Ordering::Relaxed);
                        pump();
                        std::thread::sleep(Duration::from_millis(10));
                        let up = [mouse(0, MOUSEEVENTF_MIDDLEUP), key(KEYEVENTF_KEYUP)];
                        sent.fetch_add(send(&up), Ordering::Relaxed);
                        pump();
                        std::thread::sleep(Duration::from_millis(10));
                        step += 1;
                    }
                    unsafe { DestroyWindow(target).ok() };
                }
            });
            assert!(
                ready_rx.recv().unwrap_or(false),
                "{REQUIRE_VAR} is set but the test's click target window could not be created"
            );
            Some(Self {
                stop,
                sent,
                thread: Some(thread),
            })
        }

        pub(crate) fn stop(mut self) -> usize {
            self.halt();
            self.sent.load(Ordering::Relaxed)
        }

        fn halt(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(thread) = self.thread.take() {
                thread.join().ok();
            }
        }
    }

    impl Drop for Injector {
        fn drop(&mut self) {
            self.halt();
        }
    }

    pub(crate) fn cursor_shown() -> bool {
        let mut info = CURSORINFO {
            cbSize: std::mem::size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        unsafe { GetCursorInfo(&mut info) }.is_ok() && !info.hCursor.is_invalid()
    }

    pub(crate) fn assert_injected_input_recorded(
        response: &CursorActorResponse,
        shown: bool,
        sent: usize,
    ) {
        assert!(
            shown,
            "{REQUIRE_VAR} is set but the session shows no cursor, so the recorder records nothing"
        );
        assert!(
            !response.moves.is_empty()
                && !response.clicks.is_empty()
                && !response.keyboard_presses.is_empty(),
            "input injected before the request must be recorded ({sent} inputs sent): {}",
            summary(response)
        );
    }

    fn late(times: impl Iterator<Item = f64>, limit_ms: f64) -> Vec<f64> {
        times.filter(|time| *time > limit_ms).collect()
    }

    pub(crate) fn assert_recorded_by(
        moves: &[frameever_project::CursorMoveEvent],
        clicks: &[frameever_project::CursorClickEvent],
        presses: &[frameever_project::KeyPressEvent],
        limit_ms: f64,
    ) {
        let late_moves = late(moves.iter().map(|event| event.time_ms), limit_ms);
        let late_clicks = late(clicks.iter().map(|event| event.time_ms), limit_ms);
        let late_presses = late(presses.iter().map(|event| event.time_ms), limit_ms);
        assert!(
            late_moves.is_empty() && late_clicks.is_empty() && late_presses.is_empty(),
            "input past the request plus one poll ({limit_ms:.1} ms): moves {late_moves:?}, \
             clicks {late_clicks:?}, keys {late_presses:?}"
        );
    }

    pub(crate) fn assert_response_recorded_by(response: &CursorActorResponse, limit_ms: f64) {
        assert_recorded_by(
            &response.moves,
            &response.clicks,
            &response.keyboard_presses,
            limit_ms,
        );
    }

    pub(crate) fn last_event_ms(response: &CursorActorResponse) -> Option<f64> {
        response
            .moves
            .iter()
            .map(|event| event.time_ms)
            .chain(response.clicks.iter().map(|event| event.time_ms))
            .chain(response.keyboard_presses.iter().map(|event| event.time_ms))
            .reduce(f64::max)
    }

    pub(crate) fn summary(response: &CursorActorResponse) -> String {
        format!(
            "{} moves, {} clicks, {} keys, last event {:?} ms",
            response.moves.len(),
            response.clicks.len(),
            response.keyboard_presses.len(),
            last_event_ms(response)
        )
    }
}

#[cfg(all(test, windows))]
mod stop_cut_input_tests {
    use super::test_input::{
        Injector, assert_injected_input_recorded, assert_recorded_by, assert_response_recorded_by,
        cursor_shown, last_event_ms, summary,
    };
    use super::*;
    use crate::output_pipeline::StopCut;
    use crate::sources::screen_capture::ScreenCaptureTarget;
    use frameever_project::CursorEvents;
    use std::time::Duration;

    fn spawn(dir: &Path, start_time: Timestamps) -> CursorActor {
        let display = scap_targets::Display::primary();
        let crop_bounds = ScreenCaptureTarget::Display { id: display.id() }
            .cursor_crop()
            .expect("the primary display has bounds");
        spawn_cursor_recorder(
            CursorCaptureTarget {
                crop_bounds,
                display,
                window: None,
                #[cfg(windows)]
                client_area: false,
                frame_size: None,
            },
            dir.join("cursors"),
            Cursors::default(),
            0,
            start_time,
            None,
            IncrementalCaptureOutputs {
                cursor: Some(dir.join("cursor.json")),
                keyboard: Some(dir.join(frameever_project::KEYBOARD_EVENTS_FILE_NAME)),
                input: None,
            },
            crate::input_reader::InputCapture {
                record: true,
                target_window: None,
                gate: Default::default(),
            },
        )
    }

    fn ms_since(epoch: Instant, at: Instant) -> f64 {
        at.saturating_duration_since(epoch).as_secs_f64() * 1000.0
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn late_stop_cut_ends_input_recording_at_the_stop_request() {
        let dir = tempfile::tempdir().unwrap();
        let input = Injector::start_if_required();
        let start_time = Timestamps::now();
        let cut = StopCut::default();
        let actor = cut
            .clone()
            .scope(async { spawn(dir.path(), start_time) })
            .await;

        tokio::time::sleep(Duration::from_millis(800)).await;
        let shown = cursor_shown();
        assert!(cut.mark());
        let request = cut.instant().unwrap();
        let response = tokio::time::timeout(Duration::from_secs(5), actor.rx.clone())
            .await
            .expect("the input recorder kept running after the stop request")
            .unwrap();
        let ended = request.elapsed();
        tokio::time::sleep(Duration::from_millis(200)).await;
        let sent = input.map(Injector::stop);

        let limit = request.checked_add(STOP_CUT_INPUT_TOLERANCE).unwrap();
        let limit_ms = ms_since(start_time.instant(), limit);
        assert_response_recorded_by(&response, limit_ms);

        let cursor_file = dir.path().join("cursor.json");
        let keyboard_file = dir
            .path()
            .join(frameever_project::KEYBOARD_EVENTS_FILE_NAME);
        let on_disk = if cursor_file.is_file() {
            CursorEvents::load_from_file(&cursor_file).unwrap()
        } else {
            CursorEvents::default()
        };
        let presses = if keyboard_file.is_file() {
            KeyboardEvents::load_from_file(&keyboard_file)
                .unwrap()
                .presses
        } else {
            Vec::new()
        };
        assert_recorded_by(&on_disk.moves, &on_disk.clicks, &presses, limit_ms);
        assert_eq!(on_disk.moves.len(), response.moves.len());
        assert_eq!(presses.len(), response.keyboard_presses.len());

        eprintln!(
            "input recorder: ended {ended:?} after the request at {:.1} ms; {}; injected {sent:?}; \
             cursor shown {shown}",
            ms_since(start_time.instant(), request),
            summary(&response),
        );
        assert!(
            ended < Duration::from_secs(1),
            "the recorder ended {ended:?} after the request"
        );
        if let Some(sent) = sent {
            assert_injected_input_recorded(&response, shown, sent);
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn late_stop_cut_unmarked_keeps_input_recording_until_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let input = Injector::start_if_required();
        let start_time = Timestamps::now();
        let cut = StopCut::default();
        let mut actor = cut
            .clone()
            .scope(async { spawn(dir.path(), start_time) })
            .await;

        assert!(
            tokio::time::timeout(Duration::from_millis(800), actor.rx.clone())
                .await
                .is_err(),
            "the recorder ended with no stop request"
        );
        let shown = cursor_shown();
        let stopped_ms = ms_since(start_time.instant(), Instant::now());
        tokio::task::block_in_place(|| actor.stop());
        let response = actor.rx.clone().await.unwrap();
        let sent = input.map(Injector::stop);

        assert!(cut.instant().is_none());
        eprintln!(
            "input recorder, no request: stopped at {stopped_ms:.1} ms; {}; injected {sent:?}; \
             cursor shown {shown}",
            summary(&response),
        );
        if let Some(sent) = sent {
            assert_injected_input_recorded(&response, shown, sent);
            let last = last_event_ms(&response).expect("input was recorded");
            assert!(
                last >= stopped_ms - 100.0,
                "input is recorded until the recorder is stopped: last event {last:.1} ms, \
                 stopped at {stopped_ms:.1} ms"
            );
        }
    }

    #[test]
    fn late_stop_cut_stamps_the_closing_still_shape_at_the_stop_request() {
        let epoch = Instant::now();
        let cut = StopCut::default();
        let unmarked = epoch.checked_add(Duration::from_secs(5)).unwrap();
        assert_eq!(input_stop_instant(Some(&cut), unmarked), unmarked);
        assert_eq!(input_stop_instant(None, unmarked), unmarked);

        std::thread::sleep(Duration::from_millis(300));
        assert!(cut.mark());
        let request = cut.instant().unwrap();
        let stopped_at = request.checked_add(Duration::from_secs(90)).unwrap();
        let closing = input_stop_instant(Some(&cut), stopped_at);
        let limit = request.checked_add(STOP_CUT_INPUT_TOLERANCE).unwrap();
        assert_eq!(closing, limit);

        let at = |time_ms: f64, cursor_id: &str| CursorMoveEvent {
            active_modifiers: vec![],
            cursor_id: cursor_id.to_string(),
            time_ms,
            x: 0.5,
            y: 0.5,
        };
        let request_ms = ms_since(epoch, request);
        let moves = [at(request_ms - 200.0, "0"), at(request_ms - 100.0, "1")];
        let confirmation = still_shape_confirmation(&moves, ms_since(epoch, closing))
            .expect("a shape change under a still pointer is confirmed at the stop");
        assert!(confirmation.time_ms <= ms_since(epoch, limit));
        assert!(
            still_shape_confirmation(&moves, ms_since(epoch, stopped_at))
                .is_some_and(|late| late.time_ms > ms_since(epoch, limit)),
            "without the cut the closing move would land at the late stop"
        );
    }
}
