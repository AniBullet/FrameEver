use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CaptureEngine {
    #[default]
    Smooth,
    Classic,
}

static ENGINE: AtomicU8 = AtomicU8::new(0);

pub fn set(engine: CaptureEngine) {
    ENGINE.store(
        match engine {
            CaptureEngine::Smooth => 0,
            CaptureEngine::Classic => 1,
        },
        Ordering::Relaxed,
    );
}

pub fn current() -> CaptureEngine {
    match ENGINE.load(Ordering::Relaxed) {
        1 => CaptureEngine::Classic,
        _ => CaptureEngine::Smooth,
    }
}

pub fn smooth() -> bool {
    current() == CaptureEngine::Smooth
}
