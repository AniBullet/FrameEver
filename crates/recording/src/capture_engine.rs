#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CaptureEngine {
    #[default]
    Smooth,
    Classic,
}

impl CaptureEngine {
    pub fn from_classic_setting(classic: bool) -> Self {
        if classic { Self::Classic } else { Self::Smooth }
    }
}
