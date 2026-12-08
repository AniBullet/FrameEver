use serde::{Deserialize, Serialize};
use specta::Type;

pub const DEFAULT_DIVIDER: f64 = 50.0;
pub const DEFAULT_INSET: f64 = 30.0;
pub const DEFAULT_TRANSITION: f64 = 0.3;
pub const DIVIDER_RANGE: (f64, f64) = (10.0, 90.0);
pub const INSET_RANGE: (f64, f64) = (15.0, 50.0);
pub const TRANSITION_RANGE: (f64, f64) = (0.0, 2.0);

fn default_divider() -> f64 {
    DEFAULT_DIVIDER
}

fn default_inset() -> f64 {
    DEFAULT_INSET
}

fn default_transition() -> f64 {
    DEFAULT_TRANSITION
}

#[derive(Type, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ComparisonLayoutKind {
    #[default]
    SideBySide,
    TopBottom,
    PictureInPicture,
    Wipe,
    MainOnly,
    ComparisonOnly,
}

impl ComparisonLayoutKind {
    pub const ALL: [ComparisonLayoutKind; 6] = [
        ComparisonLayoutKind::SideBySide,
        ComparisonLayoutKind::TopBottom,
        ComparisonLayoutKind::PictureInPicture,
        ComparisonLayoutKind::Wipe,
        ComparisonLayoutKind::MainOnly,
        ComparisonLayoutKind::ComparisonOnly,
    ];

    pub fn has_divider(self) -> bool {
        matches!(self, Self::SideBySide | Self::TopBottom | Self::Wipe)
    }
}

#[derive(Type, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ComparisonCorner {
    TopLeft,
    #[default]
    TopRight,
    BottomLeft,
    BottomRight,
}

impl ComparisonCorner {
    pub const ALL: [ComparisonCorner; 4] = [
        ComparisonCorner::TopLeft,
        ComparisonCorner::TopRight,
        ComparisonCorner::BottomLeft,
        ComparisonCorner::BottomRight,
    ];

    pub fn is_right(self) -> bool {
        matches!(self, Self::TopRight | Self::BottomRight)
    }

    pub fn is_bottom(self) -> bool {
        matches!(self, Self::BottomLeft | Self::BottomRight)
    }
}

#[derive(Type, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ComparisonLayoutSegment {
    pub start: f64,
    pub end: f64,
    #[serde(default)]
    pub kind: ComparisonLayoutKind,
    #[serde(default = "default_divider")]
    pub divider: f64,
    #[serde(default = "default_inset")]
    pub inset: f64,
    #[serde(default)]
    pub corner: ComparisonCorner,
    #[serde(default = "default_transition")]
    pub transition_in: f64,
    #[serde(default = "default_transition")]
    pub transition_out: f64,
}

impl ComparisonLayoutSegment {
    pub fn new(start: f64, end: f64, kind: ComparisonLayoutKind) -> Self {
        Self {
            start,
            end,
            kind,
            divider: DEFAULT_DIVIDER,
            inset: DEFAULT_INSET,
            corner: ComparisonCorner::default(),
            transition_in: DEFAULT_TRANSITION,
            transition_out: DEFAULT_TRANSITION,
        }
    }

    pub fn state(&self) -> LayoutState {
        LayoutState {
            kind: self.kind,
            divider: finite_or(self.divider, DEFAULT_DIVIDER)
                .clamp(DIVIDER_RANGE.0, DIVIDER_RANGE.1) as f32
                / 100.0,
            inset: finite_or(self.inset, DEFAULT_INSET).clamp(INSET_RANGE.0, INSET_RANGE.1) as f32
                / 100.0,
            corner: self.corner,
        }
    }
}

fn finite_or(value: f64, fallback: f64) -> f64 {
    if value.is_finite() { value } else { fallback }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutState {
    pub kind: ComparisonLayoutKind,
    pub divider: f32,
    pub inset: f32,
    pub corner: ComparisonCorner,
}

impl Default for LayoutState {
    fn default() -> Self {
        ComparisonLayoutSegment::new(0.0, 0.0, ComparisonLayoutKind::SideBySide).state()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutBlend {
    pub from: LayoutState,
    pub to: LayoutState,
    pub progress: f32,
}

impl LayoutBlend {
    fn steady(state: LayoutState) -> Self {
        Self {
            from: state,
            to: state,
            progress: 1.0,
        }
    }
}

const BACK_TO_BACK: f64 = 0.01;

pub fn layout_blend(layouts: &[ComparisonLayoutSegment], time: f64) -> LayoutBlend {
    let default = LayoutState::default();
    if let Some(index) = layouts
        .iter()
        .position(|segment| time >= segment.start && time < segment.end)
    {
        let segment = &layouts[index];
        let out = segment.transition_out.max(0.0);
        let ramp_start = segment.end - out;
        if out > 0.0 && time >= ramp_start {
            let target = layouts
                .iter()
                .find(|next| next.start > segment.start && next.start - segment.end <= BACK_TO_BACK)
                .map_or(default, ComparisonLayoutSegment::state);
            return LayoutBlend {
                from: segment.state(),
                to: target,
                progress: eased((time - ramp_start) / out),
            };
        }
        return LayoutBlend::steady(segment.state());
    }
    if let Some(next) = layouts
        .iter()
        .filter(|segment| segment.start > time)
        .min_by(|a, b| a.start.total_cmp(&b.start))
    {
        let ramp = next.transition_in.max(0.0);
        if ramp > 0.0 && time >= next.start - ramp {
            return LayoutBlend {
                from: default,
                to: next.state(),
                progress: eased((time - (next.start - ramp)) / ramp),
            };
        }
    }
    LayoutBlend::steady(default)
}

fn eased(progress: f64) -> f32 {
    let curve = bezier_easing::bezier_easing(0.42, 0.0, 0.58, 1.0)
        .expect("fixed control points form a valid curve");
    curve(progress.clamp(0.0, 1.0) as f32)
}
