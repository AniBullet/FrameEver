use super::{
    DEFAULT_DIVIDER, DEFAULT_INSET, DIVIDER_RANGE, Framing, FramingFit, LayoutCorner, LayoutState,
    PANE_GAP_FRACTION, PICTURE_IN_PICTURE_MARGIN, PaneArea, Picture, Pictures, Placement, Rect,
    VideoLayout, VideoLayoutKind, VideoSource, VideoTracks, layout_blend,
};

#[derive(Clone, Debug, PartialEq)]
pub struct PlanGeometry {
    pub content: Rect,
    pub main_aspect: f32,
    pub track_aspects: Vec<f32>,
    pub main_view: Rect,
}

impl PlanGeometry {
    fn track_aspect(&self, track: usize) -> f32 {
        self.track_aspects.get(track).copied().unwrap_or(16.0 / 9.0)
    }
}

pub const FULL_VIEW: Rect = [0.0, 0.0, 1.0, 1.0];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanePlan {
    pub bounds: Rect,
    pub crop: Rect,
    pub opacity: f32,
    pub corners: [f32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackPane {
    pub source: VideoSource,
    pub pane: PanePlan,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FramePlan {
    pub main: PanePlan,
    pub pictures: Pictures,
    pub track_bounds: Vec<Rect>,
    pub tracks: Vec<Option<TrackPane>>,
}

impl FramePlan {
    pub fn track(&self, track: usize) -> Option<&TrackPane> {
        self.tracks.get(track).and_then(Option::as_ref)
    }

    pub fn drawing_order(&self) -> impl Iterator<Item = &TrackPane> {
        self.tracks.iter().rev().flatten()
    }
}

pub fn frame_plan(video: &VideoTracks, time: f64, geometry: &PlanGeometry) -> Option<FramePlan> {
    if !video.is_engaged() {
        return None;
    }
    let blend = layout_blend(&video.layout, &video.layouts, time);
    let specs = if blend.progress >= 1.0 || blend.from == blend.to {
        panes_for(&blend.to, geometry, video)
    } else {
        let from = panes_for(&blend.from, geometry, video);
        let to = panes_for(&blend.to, geometry, video);
        from.into_iter()
            .zip(to)
            .map(|(from, to)| from.mix(to, blend.progress))
            .collect()
    };
    let pictures = Pictures {
        areas: specs.iter().map(|spec| spec.area()).collect(),
    };
    let mut resolved = specs.into_iter().map(PaneSpec::resolve);
    let mut main = resolved.next().unwrap_or(PanePlan {
        bounds: geometry.content,
        crop: FULL_VIEW,
        opacity: 1.0,
        corners: [1.0; 4],
    });
    main.crop = within(main.crop, geometry.main_view);
    let panes: Vec<PanePlan> = resolved.collect();
    let track_bounds = panes.iter().map(|pane| pane.bounds).collect();
    let tracks = panes
        .into_iter()
        .enumerate()
        .map(|(index, pane)| {
            video
                .source_at(index, time)
                .map(|source| TrackPane { source, pane })
        })
        .collect();
    Some(FramePlan {
        main,
        pictures,
        track_bounds,
        tracks,
    })
}

#[derive(Clone, Copy, PartialEq)]
struct PaneSpec {
    window: Rect,
    basis: Rect,
    frame: Rect,
    opacity: f32,
    corners: [f32; 4],
}

impl PaneSpec {
    fn filling(window: Rect, basis: Rect, source_aspect: f32, framing: &Framing) -> Self {
        Self {
            window,
            basis,
            frame: framed_frame(basis, source_aspect, framing),
            opacity: 1.0,
            corners: [1.0; 4],
        }
    }

    fn hidden(mut self) -> Self {
        self.opacity = 0.0;
        self
    }

    fn mix(self, other: PaneSpec, progress: f32) -> Self {
        Self {
            window: mix_rect(self.window, other.window, progress),
            basis: mix_rect(self.basis, other.basis, progress),
            frame: mix_rect(self.frame, other.frame, progress),
            opacity: mix_f32(self.opacity, other.opacity, progress),
            corners: std::array::from_fn(|index| {
                mix_f32(self.corners[index], other.corners[index], progress)
            }),
        }
    }

    fn area(self) -> PaneArea {
        PaneArea {
            window: self.window,
            slack: [
                ((self.frame[2] - self.frame[0]) - (self.basis[2] - self.basis[0])).max(0.0) / 2.0,
                ((self.frame[3] - self.frame[1]) - (self.basis[3] - self.basis[1])).max(0.0) / 2.0,
            ],
            opacity: self.opacity,
        }
    }

    fn resolve(self) -> PanePlan {
        let visible = [
            self.window[0].max(self.frame[0]),
            self.window[1].max(self.frame[1]),
            self.window[2]
                .min(self.frame[2])
                .max(self.window[0].max(self.frame[0])),
            self.window[3]
                .min(self.frame[3])
                .max(self.window[1].max(self.frame[1])),
        ];
        let width = (self.frame[2] - self.frame[0]).max(f32::EPSILON);
        let height = (self.frame[3] - self.frame[1]).max(f32::EPSILON);
        PanePlan {
            bounds: visible,
            crop: [
                (visible[0] - self.frame[0]) / width,
                (visible[1] - self.frame[1]) / height,
                (visible[2] - self.frame[0]) / width,
                (visible[3] - self.frame[1]) / height,
            ],
            opacity: self.opacity,
            corners: self.corners,
        }
    }
}

struct Frame<'a> {
    geometry: &'a PlanGeometry,
    video: &'a VideoTracks,
}

impl Frame<'_> {
    fn aspect(&self, picture: usize) -> f32 {
        match picture {
            0 => self.geometry.main_aspect,
            index => self.geometry.track_aspect(index - 1),
        }
    }

    fn framing(&self, picture: usize) -> Framing {
        self.video
            .framing(Picture::from_index(picture))
            .copied()
            .unwrap_or_default()
    }

    fn fill(&self, picture: usize, window: Rect) -> PaneSpec {
        PaneSpec::filling(window, window, self.aspect(picture), &self.framing(picture))
    }

    fn fill_over(&self, picture: usize, window: Rect, basis: Rect) -> PaneSpec {
        PaneSpec::filling(window, basis, self.aspect(picture), &self.framing(picture))
    }

    fn own_place(&self, state: &LayoutState, picture: usize) -> PaneSpec {
        let content = self.geometry.content;
        let placed = state.placement(picture);
        let window = placed
            .and_then(Placement::held)
            .map(|rect| from_unit(rect, content))
            .unwrap_or_else(|| default_window(picture, content));
        let spec = self.fill(picture, window);
        if placed.is_some_and(|placement| placement.hidden) {
            spec.hidden()
        } else {
            spec
        }
    }
}

pub fn default_window(picture: usize, content: Rect) -> Rect {
    let Some(track) = picture.checked_sub(1) else {
        return content;
    };
    let [left, top, right, bottom] = content;
    let width = (right - left).max(1.0);
    let height = (bottom - top).max(1.0);
    let inset = (DEFAULT_INSET / 100.0) as f32;
    let (inset_width, inset_height) = (width * inset, height * inset);
    let margin = width * PICTURE_IN_PICTURE_MARGIN;
    let columns = (((width - margin) / (inset_width + margin)).floor() as usize).max(1);
    let (column, row) = (track % columns, track / columns);
    let x = right - margin - inset_width - column as f32 * (inset_width + margin);
    let y = bottom - margin - inset_height - row as f32 * (inset_height + margin);
    let y = y.max(top);
    [x, y, x + inset_width, y + inset_height]
}

fn panes_for(state: &LayoutState, geometry: &PlanGeometry, video: &VideoTracks) -> Vec<PaneSpec> {
    let frame = Frame { geometry, video };
    let pictures = video.pictures();
    let mut specs: Vec<PaneSpec> = (0..pictures)
        .map(|picture| frame.own_place(state, picture))
        .collect();
    match state.kind {
        VideoLayoutKind::Free => {}
        VideoLayoutKind::Grid => {
            for (picture, window) in grid(geometry.content, pictures).into_iter().enumerate() {
                specs[picture] = frame.fill(picture, window);
            }
        }
        VideoLayoutKind::Feature => {
            for (picture, window) in feature(geometry.content, pictures).into_iter().enumerate() {
                specs[picture] = frame.fill(picture, window);
            }
        }
        kind => {
            let partner = 1 + state.track.min(pictures.saturating_sub(2));
            if pictures < 2 {
                specs[0] = frame.fill(0, geometry.content);
                return specs;
            }
            let (main, other) = pair(state, &frame, partner);
            specs[0] = main;
            specs[partner] = other;
            if matches!(kind, VideoLayoutKind::MainOnly | VideoLayoutKind::TrackOnly) {
                for (picture, spec) in specs.iter_mut().enumerate().skip(1) {
                    if picture != partner {
                        *spec = spec.hidden();
                    }
                }
            }
        }
    }
    specs
}

fn pair(state: &LayoutState, frame: &Frame, partner: usize) -> (PaneSpec, PaneSpec) {
    let [left, top, right, bottom] = frame.geometry.content;
    let width = (right - left).max(1.0);
    let height = (bottom - top).max(1.0);
    let gap = width.min(height) * PANE_GAP_FRACTION;
    let full = frame.geometry.content;
    match state.kind {
        VideoLayoutKind::SideBySide => {
            let first = left + (width - gap) * state.divider;
            let main = [left, top, first, bottom];
            let other = [first + gap, top, right, bottom];
            (frame.fill(0, main), frame.fill(partner, other))
        }
        VideoLayoutKind::TopBottom => {
            let first = top + (height - gap) * state.divider;
            let main = [left, top, right, first];
            let other = [left, first + gap, right, bottom];
            (frame.fill(0, main), frame.fill(partner, other))
        }
        VideoLayoutKind::PictureInPicture => {
            let inset_width = width * state.inset;
            let inset_height = height * state.inset;
            let margin = width * PICTURE_IN_PICTURE_MARGIN;
            let x = if state.corner.is_right() {
                right - margin - inset_width
            } else {
                left + margin
            };
            let y = if state.corner.is_bottom() {
                bottom - margin - inset_height
            } else {
                top + margin
            };
            let inset = [x, y, x + inset_width, y + inset_height];
            (frame.fill(0, full), frame.fill(partner, inset))
        }
        VideoLayoutKind::Wipe => {
            let split = left + width * state.divider;
            let mut main = frame.fill_over(0, [left, top, split, bottom], full);
            main.corners = [1.0, 0.0, 1.0, 0.0];
            let mut other = frame.fill_over(partner, [split, top, right, bottom], full);
            other.corners = [0.0, 1.0, 0.0, 1.0];
            (main, other)
        }
        VideoLayoutKind::TrackOnly => (frame.fill(0, full).hidden(), frame.fill(partner, full)),
        _ => (frame.fill(0, full), frame.fill(partner, full).hidden()),
    }
}

pub fn grid(content: Rect, pictures: usize) -> Vec<Rect> {
    let pictures = pictures.max(1);
    let columns = (pictures as f32).sqrt().ceil().max(1.0) as usize;
    let rows = pictures.div_ceil(columns);
    let [left, top, right, bottom] = content;
    let width = (right - left).max(1.0);
    let height = (bottom - top).max(1.0);
    let gap = width.min(height) * PANE_GAP_FRACTION;
    let cell_width = (width - gap * (columns - 1) as f32) / columns as f32;
    let cell_height = (height - gap * (rows - 1) as f32) / rows as f32;
    (0..pictures)
        .map(|index| {
            let (column, row) = (index % columns, index / columns);
            let x = left + column as f32 * (cell_width + gap);
            let y = top + row as f32 * (cell_height + gap);
            [x, y, x + cell_width, y + cell_height]
        })
        .collect()
}

pub fn feature(content: Rect, pictures: usize) -> Vec<Rect> {
    let [left, top, right, bottom] = content;
    if pictures <= 1 {
        return vec![content];
    }
    let width = (right - left).max(1.0);
    let height = (bottom - top).max(1.0);
    let gap = width.min(height) * PANE_GAP_FRACTION;
    let split = left + (width - gap) * 2.0 / 3.0;
    let others = pictures - 1;
    let cell_height = (height - gap * (others - 1) as f32) / others as f32;
    std::iter::once([left, top, split, bottom])
        .chain((0..others).map(|index| {
            let y = top + index as f32 * (cell_height + gap);
            [split + gap, y, right, y + cell_height]
        }))
        .collect()
}

pub fn to_unit(rect: Rect, content: Rect) -> [f64; 4] {
    let width = (content[2] - content[0]).max(1.0);
    let height = (content[3] - content[1]).max(1.0);
    [
        (rect[0] - content[0]) / width,
        (rect[1] - content[1]) / height,
        (rect[2] - content[0]) / width,
        (rect[3] - content[1]) / height,
    ]
    .map(f64::from)
}

fn from_unit(rect: Rect, content: Rect) -> Rect {
    let width = content[2] - content[0];
    let height = content[3] - content[1];
    [
        content[0] + rect[0] * width,
        content[1] + rect[1] * height,
        content[0] + rect[2] * width,
        content[1] + rect[3] * height,
    ]
}

impl VideoLayout {
    pub fn freed(&self, pictures: &Pictures, content: Rect) -> VideoLayout {
        VideoLayout {
            kind: VideoLayoutKind::Free,
            placements: pictures
                .areas
                .iter()
                .map(|area| {
                    Some(Placement {
                        rect: to_unit(area.window, content),
                        hidden: !area.is_showing(),
                    })
                })
                .collect(),
            ..self.clone()
        }
    }

    pub fn with_window(
        &self,
        pictures: &Pictures,
        content: Rect,
        picture: Picture,
        window: Rect,
    ) -> VideoLayout {
        let mut layout = self.freed(pictures, content);
        layout.set_placement(picture.index(), Placement::shown(to_unit(window, content)));
        layout
    }
}

pub const MIN_PICTURE_WIDTH: f32 = 0.1;

pub fn moved_window(window: Rect, delta: [f32; 2], content: Rect) -> Rect {
    let width = window[2] - window[0];
    let height = window[3] - window[1];
    let left = (window[0] + delta[0])
        .min(content[2] - width)
        .max(content[0]);
    let top = (window[1] + delta[1])
        .min(content[3] - height)
        .max(content[1]);
    [left, top, left + width, top + height]
}

pub fn resized_window(window: Rect, corner: LayoutCorner, point: [f32; 2], content: Rect) -> Rect {
    let width = (window[2] - window[0]).max(f32::EPSILON);
    let height = (window[3] - window[1]).max(f32::EPSILON);
    let right = corner.is_right();
    let bottom = corner.is_bottom();
    let anchor_x = if right { window[0] } else { window[2] };
    let anchor_y = if bottom { window[1] } else { window[3] };
    let room_x = if right {
        content[2] - anchor_x
    } else {
        anchor_x - content[0]
    };
    let room_y = if bottom {
        content[3] - anchor_y
    } else {
        anchor_y - content[1]
    };
    let wanted = ((point[0] - anchor_x).abs() / width).max((point[1] - anchor_y).abs() / height);
    let largest = (room_x / width).min(room_y / height).max(0.0);
    let smallest = (MIN_PICTURE_WIDTH * (content[2] - content[0]) / width).min(largest);
    let scale = wanted.clamp(smallest, largest);
    let (new_width, new_height) = (width * scale, height * scale);
    let left = if right {
        anchor_x
    } else {
        anchor_x - new_width
    };
    let top = if bottom {
        anchor_y
    } else {
        anchor_y - new_height
    };
    [left, top, left + new_width, top + new_height]
}

fn framed_frame(basis: Rect, source_aspect: f32, framing: &Framing) -> Rect {
    let base = match framing.fit {
        FramingFit::Fill => covering_frame(basis, source_aspect),
        FramingFit::Fit => containing_frame(basis, source_aspect),
    };
    let zoom = framing.zoom();
    let [pan_x, pan_y] = framing.pan();
    let basis_width = basis[2] - basis[0];
    let basis_height = basis[3] - basis[1];
    let width = (base[2] - base[0]) * zoom;
    let height = (base[3] - base[1]) * zoom;
    let offset_x = pan_x * ((width - basis_width) / 2.0).max(0.0);
    let offset_y = pan_y * ((height - basis_height) / 2.0).max(0.0);
    let x = (basis[0] + basis[2] - width) / 2.0 + offset_x;
    let y = (basis[1] + basis[3] - height) / 2.0 + offset_y;
    [x, y, x + width, y + height]
}

fn containing_frame(basis: Rect, source_aspect: f32) -> Rect {
    let width = (basis[2] - basis[0]).max(f32::EPSILON);
    let height = (basis[3] - basis[1]).max(f32::EPSILON);
    let source_aspect = source_aspect.max(f32::EPSILON);
    let (frame_width, frame_height) = if source_aspect > width / height {
        (width, width / source_aspect)
    } else {
        (height * source_aspect, height)
    };
    let x = basis[0] + (width - frame_width) / 2.0;
    let y = basis[1] + (height - frame_height) / 2.0;
    [x, y, x + frame_width, y + frame_height]
}

fn covering_frame(basis: Rect, source_aspect: f32) -> Rect {
    let width = (basis[2] - basis[0]).max(f32::EPSILON);
    let height = (basis[3] - basis[1]).max(f32::EPSILON);
    let source_aspect = source_aspect.max(f32::EPSILON);
    let (frame_width, frame_height) = if source_aspect > width / height {
        (height * source_aspect, height)
    } else {
        (width, width / source_aspect)
    };
    let x = basis[0] + (width - frame_width) / 2.0;
    let y = basis[1] + (height - frame_height) / 2.0;
    [x, y, x + frame_width, y + frame_height]
}

fn mix_f32(from: f32, to: f32, progress: f32) -> f32 {
    from + (to - from) * progress
}

fn mix_rect(from: Rect, to: Rect, progress: f32) -> Rect {
    std::array::from_fn(|index| mix_f32(from[index], to[index], progress))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DividerAxis {
    Vertical,
    Horizontal,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DividerLine {
    pub axis: DividerAxis,
    pub position: f32,
    pub from: f32,
    pub to: f32,
}

pub fn divider_line(
    kind: VideoLayoutKind,
    divider_percent: f64,
    content: Rect,
) -> Option<DividerLine> {
    let [left, top, right, bottom] = content;
    let (width, height) = ((right - left).max(1.0), (bottom - top).max(1.0));
    let fraction = clamped_divider(divider_percent) / 100.0;
    let gap = width.min(height) * PANE_GAP_FRACTION;
    match kind {
        VideoLayoutKind::SideBySide => Some(DividerLine {
            axis: DividerAxis::Vertical,
            position: left + (width - gap) * fraction + gap / 2.0,
            from: top,
            to: bottom,
        }),
        VideoLayoutKind::TopBottom => Some(DividerLine {
            axis: DividerAxis::Horizontal,
            position: top + (height - gap) * fraction + gap / 2.0,
            from: left,
            to: right,
        }),
        VideoLayoutKind::Wipe => Some(DividerLine {
            axis: DividerAxis::Vertical,
            position: left + width * fraction,
            from: top,
            to: bottom,
        }),
        _ => None,
    }
}

pub fn divider_percent_at(kind: VideoLayoutKind, content: Rect, x: f32, y: f32) -> Option<f64> {
    let [left, top, right, bottom] = content;
    let (width, height) = ((right - left).max(1.0), (bottom - top).max(1.0));
    let gap = width.min(height) * PANE_GAP_FRACTION;
    let fraction = match kind {
        VideoLayoutKind::SideBySide => (x - left - gap / 2.0) / (width - gap).max(1.0),
        VideoLayoutKind::TopBottom => (y - top - gap / 2.0) / (height - gap).max(1.0),
        VideoLayoutKind::Wipe => (x - left) / width,
        _ => return None,
    };
    Some(f64::from(clamped_divider(f64::from(fraction) * 100.0)))
}

fn clamped_divider(percent: f64) -> f32 {
    let percent = if percent.is_finite() {
        percent
    } else {
        DEFAULT_DIVIDER
    };
    percent.clamp(DIVIDER_RANGE.0, DIVIDER_RANGE.1) as f32
}

fn within(crop: Rect, view: Rect) -> Rect {
    let width = crop[2] - crop[0];
    let height = crop[3] - crop[1];
    [
        crop[0] + view[0] * width,
        crop[1] + view[1] * height,
        crop[0] + view[2] * width,
        crop[1] + view[3] * height,
    ]
}
