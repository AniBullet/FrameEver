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

fn free_kind() -> VideoLayoutKind {
    VideoLayoutKind::Free
}

fn is_free(kind: &VideoLayoutKind) -> bool {
    *kind == VideoLayoutKind::Free
}

fn is_zero(value: &usize) -> bool {
    *value == 0
}

fn is_default_divider(value: &f64) -> bool {
    *value == DEFAULT_DIVIDER
}

fn is_default_inset(value: &f64) -> bool {
    *value == DEFAULT_INSET
}

fn is_default_corner(corner: &LayoutCorner) -> bool {
    *corner == LayoutCorner::default()
}

#[derive(Type, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum VideoLayoutKind {
    #[default]
    SideBySide,
    TopBottom,
    PictureInPicture,
    Wipe,
    MainOnly,
    #[serde(alias = "comparisonOnly")]
    TrackOnly,
    Grid,
    Feature,
    Free,
}

impl VideoLayoutKind {
    pub const PAIRS: [VideoLayoutKind; 6] = [
        VideoLayoutKind::SideBySide,
        VideoLayoutKind::TopBottom,
        VideoLayoutKind::PictureInPicture,
        VideoLayoutKind::Wipe,
        VideoLayoutKind::MainOnly,
        VideoLayoutKind::TrackOnly,
    ];

    pub const GROUPS: [VideoLayoutKind; 2] = [VideoLayoutKind::Grid, VideoLayoutKind::Feature];

    pub const MIN_GROUP_PICTURES: usize = 3;

    pub fn has_divider(self) -> bool {
        matches!(self, Self::SideBySide | Self::TopBottom | Self::Wipe)
    }

    pub fn pairs_main_with_one_track(self) -> bool {
        Self::PAIRS.contains(&self)
    }

    pub fn offered_for(pictures: usize) -> Vec<VideoLayoutKind> {
        let mut kinds = Self::PAIRS.to_vec();
        if pictures >= Self::MIN_GROUP_PICTURES {
            kinds.extend(Self::GROUPS);
        }
        kinds
    }
}

#[derive(Type, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum LayoutCorner {
    TopLeft,
    #[default]
    TopRight,
    BottomLeft,
    BottomRight,
}

impl LayoutCorner {
    pub const ALL: [LayoutCorner; 4] = [
        LayoutCorner::TopLeft,
        LayoutCorner::TopRight,
        LayoutCorner::BottomLeft,
        LayoutCorner::BottomRight,
    ];

    pub fn is_right(self) -> bool {
        matches!(self, Self::TopRight | Self::BottomRight)
    }

    pub fn is_bottom(self) -> bool {
        matches!(self, Self::BottomLeft | Self::BottomRight)
    }
}

#[derive(Type, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Placement {
    pub rect: [f64; 4],
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
}

impl Placement {
    pub fn shown(rect: [f64; 4]) -> Self {
        Self {
            rect,
            hidden: false,
        }
    }

    pub(crate) fn held(&self) -> Option<[f32; 4]> {
        let [left, top, right, bottom] = self.rect.map(|value| value as f32);
        let finite = [left, top, right, bottom]
            .iter()
            .all(|value| value.is_finite());
        (finite && right - left > MIN_PLACEMENT && bottom - top > MIN_PLACEMENT)
            .then_some([left, top, right, bottom])
    }
}

pub const MIN_PLACEMENT: f32 = 0.02;

#[derive(Type, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VideoLayout {
    #[serde(default = "free_kind", skip_serializing_if = "is_free")]
    pub kind: VideoLayoutKind,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub track: usize,
    #[serde(
        default = "default_divider",
        skip_serializing_if = "is_default_divider"
    )]
    pub divider: f64,
    #[serde(default = "default_inset", skip_serializing_if = "is_default_inset")]
    pub inset: f64,
    #[serde(default, skip_serializing_if = "is_default_corner")]
    pub corner: LayoutCorner,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub placements: Vec<Option<Placement>>,
}

impl Default for VideoLayout {
    fn default() -> Self {
        Self::preset(VideoLayoutKind::Free)
    }
}

impl VideoLayout {
    pub fn preset(kind: VideoLayoutKind) -> Self {
        Self {
            kind,
            track: 0,
            divider: DEFAULT_DIVIDER,
            inset: DEFAULT_INSET,
            corner: LayoutCorner::default(),
            placements: Vec::new(),
        }
    }

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn state(&self) -> LayoutState {
        LayoutState {
            kind: self.kind,
            track: self.track,
            divider: finite_or(self.divider, DEFAULT_DIVIDER)
                .clamp(DIVIDER_RANGE.0, DIVIDER_RANGE.1) as f32
                / 100.0,
            inset: finite_or(self.inset, DEFAULT_INSET).clamp(INSET_RANGE.0, INSET_RANGE.1) as f32
                / 100.0,
            corner: self.corner,
            placements: self.placements.clone(),
        }
    }

    pub fn placement(&self, picture: usize) -> Option<&Placement> {
        self.placements.get(picture).and_then(Option::as_ref)
    }

    pub fn set_placement(&mut self, picture: usize, placement: Placement) {
        if self.placements.len() <= picture {
            self.placements.resize(picture + 1, None);
        }
        self.placements[picture] = Some(placement);
    }

    pub fn forget_track(&mut self, track: usize) {
        if self.placements.len() > track + 1 {
            self.placements.remove(track + 1);
        }
        if self.track == track {
            self.track = 0;
        } else if self.track > track {
            self.track -= 1;
        }
        while self.placements.last().is_some_and(Option::is_none) {
            self.placements.pop();
        }
    }
}

#[derive(Type, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VideoLayoutSegment {
    pub start: f64,
    pub end: f64,
    #[serde(default)]
    pub kind: VideoLayoutKind,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub track: usize,
    #[serde(default = "default_divider")]
    pub divider: f64,
    #[serde(default = "default_inset")]
    pub inset: f64,
    #[serde(default)]
    pub corner: LayoutCorner,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub placements: Vec<Option<Placement>>,
    #[serde(default = "default_transition")]
    pub transition_in: f64,
    #[serde(default = "default_transition")]
    pub transition_out: f64,
}

impl VideoLayoutSegment {
    pub fn new(start: f64, end: f64, kind: VideoLayoutKind) -> Self {
        Self::with_layout(start, end, VideoLayout::preset(kind))
    }

    pub fn with_layout(start: f64, end: f64, layout: VideoLayout) -> Self {
        Self {
            start,
            end,
            kind: layout.kind,
            track: layout.track,
            divider: layout.divider,
            inset: layout.inset,
            corner: layout.corner,
            placements: layout.placements,
            transition_in: DEFAULT_TRANSITION,
            transition_out: DEFAULT_TRANSITION,
        }
    }

    pub fn layout(&self) -> VideoLayout {
        VideoLayout {
            kind: self.kind,
            track: self.track,
            divider: self.divider,
            inset: self.inset,
            corner: self.corner,
            placements: self.placements.clone(),
        }
    }

    pub fn set_layout(&mut self, layout: VideoLayout) {
        self.kind = layout.kind;
        self.track = layout.track;
        self.divider = layout.divider;
        self.inset = layout.inset;
        self.corner = layout.corner;
        self.placements = layout.placements;
    }

    pub fn state(&self) -> LayoutState {
        self.layout().state()
    }
}

fn finite_or(value: f64, fallback: f64) -> f64 {
    if value.is_finite() { value } else { fallback }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayoutState {
    pub kind: VideoLayoutKind,
    pub track: usize,
    pub divider: f32,
    pub inset: f32,
    pub corner: LayoutCorner,
    pub placements: Vec<Option<Placement>>,
}

impl LayoutState {
    pub(crate) fn placement(&self, picture: usize) -> Option<&Placement> {
        self.placements.get(picture).and_then(Option::as_ref)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayoutBlend {
    pub from: LayoutState,
    pub to: LayoutState,
    pub progress: f32,
}

impl LayoutBlend {
    fn steady(state: LayoutState) -> Self {
        Self {
            from: state.clone(),
            to: state,
            progress: 1.0,
        }
    }
}

const BACK_TO_BACK: f64 = 0.01;

pub fn layout_blend(base: &VideoLayout, layouts: &[VideoLayoutSegment], time: f64) -> LayoutBlend {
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
                .map_or_else(|| base.state(), VideoLayoutSegment::state);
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
                from: base.state(),
                to: next.state(),
                progress: eased((time - (next.start - ramp)) / ramp),
            };
        }
    }
    LayoutBlend::steady(base.state())
}

pub fn layout_segment_at(layouts: &[VideoLayoutSegment], time: f64) -> Option<usize> {
    layouts
        .iter()
        .position(|segment| time >= segment.start && time < segment.end)
}

fn eased(progress: f64) -> f32 {
    let curve = bezier_easing::bezier_easing(0.42, 0.0, 0.58, 1.0)
        .expect("fixed control points form a valid curve");
    curve(progress.clamp(0.0, 1.0) as f32)
}
