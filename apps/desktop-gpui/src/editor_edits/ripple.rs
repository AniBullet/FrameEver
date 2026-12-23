use frameever_project::{
    AudioTrackSegment, Camera3DSegment, CaptionTrackSegment, ImageSegment, KeyboardTrackSegment,
    MaskScalarKeyframe, MaskSegment, MaskVectorKeyframe, SceneSegment, ShapeSegment, StyleSegment,
    TextSegment, TimelineConfiguration, VideoClip, VideoLayoutSegment, VideoTracks, ZoomSegment,
};

use super::TrackSegmentOps;

macro_rules! for_every_track {
    ($timeline:expr, |$segments:ident| $body:expr) => {{
        let TimelineConfiguration {
            segments: _,
            transitions: _,
            zoom_segments,
            scene_segments,
            mask_segments,
            text_segments,
            caption_segments,
            keyboard_segments,
            audio_segments,
            style_segments,
            image_segments,
            shape_segments,
            camera3d_segments,
            video:
                VideoTracks {
                    tracks: _,
                    clips,
                    main_framing: _,
                    main_audio: _,
                    layout: _,
                    layouts,
                },
        } = $timeline;
        for_every_track!(@each |$segments| $body;
            zoom_segments, scene_segments, mask_segments, text_segments, caption_segments,
            keyboard_segments, audio_segments, style_segments, image_segments, shape_segments,
            camera3d_segments, clips, layouts
        );
    }};
    (@each |$segments:ident| $body:expr; $($track:ident),+) => {
        $({
            let $segments = $track;
            $body;
        })+
    };
}

pub(super) fn track_spans(timeline: &TimelineConfiguration) -> Vec<(f64, f64)> {
    let mut spans = Vec::new();
    for_every_track!(timeline, |segments| spans.extend(
        segments
            .iter()
            .map(|segment| (segment.start(), segment.end()))
    ));
    spans
}

pub(super) fn ripple_delete_output_tracks(
    timeline: &mut TimelineConfiguration,
    start: f64,
    end: f64,
    shift: f64,
) {
    let cut = Cut { start, end, shift };
    for_every_track!(timeline, |segments| cut_track(segments, cut));
}

pub fn ripple_insert_output_tracks(
    timeline: &mut TimelineConfiguration,
    boundary: f64,
    shift: f64,
) {
    for_every_track!(timeline, |segments| insert_track(segments, boundary, shift));
}

pub(crate) fn ripple_transition_change(
    timeline: &mut TimelineConfiguration,
    incoming: f64,
    boundary: f64,
    shift: f64,
) {
    for_every_track!(timeline, |segments| overlap_track(
        segments, incoming, boundary, shift
    ));
}

pub(super) fn retime_tracks(
    timeline: &mut TimelineConfiguration,
    map: &dyn Fn(f64) -> f64,
    bends: &[f64],
) {
    for_every_track!(timeline, |segments| {
        for segment in segments.iter_mut() {
            segment.retime(map, bends);
        }
    });
}

const KEY_TOLERANCE: f64 = 1e-9;

#[derive(Clone, Copy)]
struct Cut {
    start: f64,
    end: f64,
    shift: f64,
}

trait Rippled: TrackSegmentOps {
    const FIXED_LENGTH: bool = false;

    fn move_by(&mut self, shift: f64) {
        self.set_start(self.start() + shift);
        self.set_end(self.end() + shift);
    }

    fn stretch(&mut self, _boundary: f64, shift: f64) {
        self.set_end(self.start().max(self.end() + shift));
    }

    fn open(mut self, boundary: f64, shift: f64, kept: &mut Vec<Self>) {
        self.stretch(boundary, shift);
        kept.push(self);
    }

    fn cut(mut self, cut: Cut, kept: &mut Vec<Self>) {
        if let Some((start, end)) = bounds_after(self.start(), self.end(), cut) {
            self.set_start(start);
            self.set_end(end);
            kept.push(self);
        }
    }

    fn retime(&mut self, map: &dyn Fn(f64) -> f64, _bends: &[f64]) {
        let (start, end) = (map(self.start()), map(self.end()));
        self.set_start(start);
        self.set_end(end);
    }
}

impl Rippled for ZoomSegment {}
impl Rippled for SceneSegment {}
impl Rippled for TextSegment {}
impl Rippled for CaptionTrackSegment {}
impl Rippled for StyleSegment {}
impl Rippled for ImageSegment {}
impl Rippled for ShapeSegment {}
impl Rippled for VideoLayoutSegment {}

impl Rippled for KeyboardTrackSegment {
    fn stretch(&mut self, boundary: f64, shift: f64) {
        self.remap_times(|time| if time >= boundary { time + shift } else { time });
    }

    fn cut(mut self, cut: Cut, kept: &mut Vec<Self>) {
        if self.ripple_delete(cut.start, cut.end, cut.shift) {
            kept.push(self);
        }
    }

    fn retime(&mut self, map: &dyn Fn(f64) -> f64, _bends: &[f64]) {
        self.remap_times(map);
    }
}

impl Rippled for AudioTrackSegment {
    const FIXED_LENGTH: bool = true;

    fn cut(self, cut: Cut, kept: &mut Vec<Self>) {
        cut_media(self, cut, kept);
    }
}

impl Rippled for VideoClip {
    const FIXED_LENGTH: bool = true;

    fn move_by(&mut self, shift: f64) {
        self.start += shift;
    }

    fn open(mut self, boundary: f64, shift: f64, kept: &mut Vec<Self>) {
        let mut tail = self.split_tail(boundary - self.start);
        tail.move_by(shift);
        self.set_end(boundary);
        kept.extend([self, tail]);
    }

    fn cut(self, cut: Cut, kept: &mut Vec<Self>) {
        cut_media(self, cut, kept);
    }

    fn retime(&mut self, map: &dyn Fn(f64) -> f64, _bends: &[f64]) {
        self.start = map(self.start);
    }
}

impl Rippled for MaskSegment {
    fn stretch(&mut self, boundary: f64, shift: f64) {
        let start = self.start;
        let end = start.max(self.end + shift);
        if shift < 0.0 {
            let overlap = Cut {
                start: (boundary + shift).max(start),
                end: boundary,
                shift: -shift,
            };
            cut_mask_keyframes(self, start, end, overlap);
        } else {
            let local = boundary - start;
            let keyframes = &mut self.keyframes;
            open_keyframes(&mut keyframes.position, local, shift, |key| &mut key.time);
            open_keyframes(&mut keyframes.size, local, shift, |key| &mut key.time);
            open_keyframes(&mut keyframes.intensity, local, shift, |key| &mut key.time);
        }
        self.end = end;
    }

    fn cut(mut self, cut: Cut, kept: &mut Vec<Self>) {
        if let Some((start, end)) = bounds_after(self.start, self.end, cut) {
            cut_mask_keyframes(&mut self, start, end, cut);
            self.start = start;
            self.end = end;
            kept.push(self);
        }
    }

    fn retime(&mut self, map: &dyn Fn(f64) -> f64, bends: &[f64]) {
        let old_start = self.start;
        self.start = map(old_start);
        self.end = map(self.end);
        let bends: Vec<f64> = bends.iter().map(|bend| bend - old_start).collect();
        split_mask_keyframes(self, &bends);
        let start = self.start;
        for time in mask_key_times(self) {
            *time = map(old_start + *time) - start;
        }
    }
}

trait MaskKey: Sized {
    fn time(&self) -> f64;
    fn between(&self, next: &Self, t: f64) -> Self;
}

impl MaskKey for MaskVectorKeyframe {
    fn time(&self) -> f64 {
        self.time
    }

    fn between(&self, next: &Self, t: f64) -> Self {
        Self {
            time: self.time + (next.time - self.time) * t,
            x: self.x + (next.x - self.x) * t,
            y: self.y + (next.y - self.y) * t,
        }
    }
}

impl MaskKey for MaskScalarKeyframe {
    fn time(&self) -> f64 {
        self.time
    }

    fn between(&self, next: &Self, t: f64) -> Self {
        Self {
            time: self.time + (next.time - self.time) * t,
            value: self.value + (next.value - self.value) * t,
        }
    }
}

fn split_mask_keyframes(segment: &mut MaskSegment, bends: &[f64]) {
    let keyframes = &mut segment.keyframes;
    split_keyframes_at(&mut keyframes.position, bends);
    split_keyframes_at(&mut keyframes.size, bends);
    split_keyframes_at(&mut keyframes.intensity, bends);
}

fn split_keyframes_at<K: MaskKey>(keys: &mut Vec<K>, bends: &[f64]) {
    keys.sort_by(|a, b| a.time().total_cmp(&b.time()));
    for &bend in bends {
        let next = keys.partition_point(|key| key.time() <= bend);
        if next == 0 || next == keys.len() || keys[next - 1].time() == bend {
            continue;
        }
        let (prev, following) = (&keys[next - 1], &keys[next]);
        let t = (bend - prev.time()) / (following.time() - prev.time());
        let key = prev.between(following, t);
        keys.insert(next, key);
    }
}

fn cut_mask_keyframes(segment: &mut MaskSegment, start: f64, end: f64, cut: Cut) {
    let old_start = segment.start;
    let bends = [cut.start - old_start, cut.end - old_start];
    split_mask_keyframes(segment, &bends);
    let keyframes = &mut segment.keyframes;
    cut_keyframes(&mut keyframes.position, bends);
    cut_keyframes(&mut keyframes.size, bends);
    cut_keyframes(&mut keyframes.intensity, bends);
    for time in mask_key_times(segment) {
        let shift = if *time >= bends[1] - KEY_TOLERANCE {
            cut.shift
        } else {
            0.0
        };
        *time = (old_start + *time - shift - start).clamp(0.0, end - start);
    }
}

fn cut_keyframes<K: MaskKey>(keys: &mut Vec<K>, [from, to]: [f64; 2]) {
    keys.retain(|key| key.time() <= from + KEY_TOLERANCE || key.time() >= to - KEY_TOLERANCE);
}

fn mask_key_times(segment: &mut MaskSegment) -> impl Iterator<Item = &mut f64> {
    let keyframes = &mut segment.keyframes;
    keyframes
        .position
        .iter_mut()
        .chain(&mut keyframes.size)
        .map(|key| &mut key.time)
        .chain(keyframes.intensity.iter_mut().map(|key| &mut key.time))
}

impl Rippled for Camera3DSegment {
    fn move_by(&mut self, shift: f64) {
        self.start += shift;
        self.end += shift;
    }

    fn stretch(&mut self, _boundary: f64, shift: f64) {
        let previous = self.end - self.start;
        self.end = self.start.max(self.end + shift);
        scale_motion(self, previous);
    }

    fn open(mut self, boundary: f64, shift: f64, kept: &mut Vec<Self>) {
        let start = self.start;
        for keys in self.tracks.all_tracks_mut() {
            open_keyframes(keys, boundary - start, shift, |key| &mut key.time);
        }
        self.end += shift;
        kept.push(self);
    }

    fn cut(mut self, cut: Cut, kept: &mut Vec<Self>) {
        let (old_start, old_end) = (self.start, self.end);
        let Some((start, end)) = bounds_after(old_start, old_end, cut) else {
            return;
        };
        if old_end > cut.start && old_start < cut.end {
            let retains_left = old_start < cut.start;
            let retains_right = old_end > cut.end;
            for keys in self.tracks.all_tracks_mut() {
                cut_camera3d_keyframes(
                    keys,
                    Camera3DCut {
                        old_start,
                        new_start: start,
                        cut,
                        retains_left,
                        retains_right,
                    },
                );
            }
            if retains_left && !retains_right {
                self.transition_out = 0.0;
            } else if !retains_left && retains_right {
                self.transition_in = 0.0;
            }
        }
        self.start = start;
        self.end = end;
        kept.push(self);
    }

    fn retime(&mut self, map: &dyn Fn(f64) -> f64, _bends: &[f64]) {
        let previous = self.end - self.start;
        self.start = map(self.start);
        self.end = map(self.end);
        scale_motion(self, previous);
    }
}

fn scale_motion(segment: &mut Camera3DSegment, previous: f64) {
    let next = segment.end - segment.start;
    if previous > 0.0 && next > 0.0 && (next - previous).abs() > f64::EPSILON {
        for keys in segment.tracks.all_tracks_mut() {
            for key in keys.iter_mut() {
                key.time *= next / previous;
            }
        }
    }
}

fn open_keyframes<K>(keys: &mut [K], boundary: f64, shift: f64, time: impl Fn(&mut K) -> &mut f64) {
    let at_the_boundary = |time: f64| (time - boundary).abs() <= KEY_TOLERANCE;
    let pair = keys
        .iter_mut()
        .map(|key| *time(key))
        .filter(|time| at_the_boundary(*time))
        .count()
        > 1;
    let mut left_of_the_gap = pair;
    for key in keys {
        let time = time(key);
        if at_the_boundary(*time) && std::mem::take(&mut left_of_the_gap) {
            continue;
        }
        if *time >= boundary - KEY_TOLERANCE {
            *time += shift;
        }
    }
}

fn cut_track<T: Rippled>(segments: &mut Vec<T>, cut: Cut) {
    let mut kept = Vec::with_capacity(segments.len());
    for segment in std::mem::take(segments) {
        segment.cut(cut, &mut kept);
    }
    *segments = kept;
}

fn insert_track<T: Rippled>(segments: &mut Vec<T>, boundary: f64, shift: f64) {
    let mut kept = Vec::with_capacity(segments.len());
    for mut segment in std::mem::take(segments) {
        if segment.start() >= boundary {
            segment.move_by(shift);
            kept.push(segment);
        } else if segment.end() > boundary {
            segment.open(boundary, shift, &mut kept);
        } else {
            kept.push(segment);
        }
    }
    *segments = kept;
}

fn overlap_track<T: Rippled>(segments: &mut [T], incoming: f64, boundary: f64, shift: f64) {
    for segment in segments.iter_mut() {
        let (start, end) = (segment.start(), segment.end());
        let starts_with_the_incoming_clip =
            (start - incoming).abs() < 1e-6 && end > boundary + 1e-6;
        if start >= boundary || starts_with_the_incoming_clip {
            segment.move_by(shift);
        } else if end > boundary && end + shift > start && !T::FIXED_LENGTH {
            segment.stretch(boundary, shift);
        }
    }
}

fn cut_media<T: Rippled>(mut segment: T, cut: Cut, kept: &mut Vec<T>) {
    let (start, end) = (segment.start(), segment.end());
    if end <= cut.start {
        kept.push(segment);
        return;
    }
    if start >= cut.end {
        segment.move_by(-cut.shift);
        kept.push(segment);
        return;
    }
    let tail = (end > cut.end).then(|| {
        let mut tail = segment.split_tail(cut.end - start);
        tail.move_by(-cut.shift);
        tail
    });
    if start < cut.start {
        segment.set_end(cut.start);
        segment.split_head();
        kept.push(segment);
    }
    kept.extend(tail.filter(|tail| tail.end() > tail.start()));
}

fn bounds_after(start: f64, end: f64, cut: Cut) -> Option<(f64, f64)> {
    let Cut {
        start: cut_start,
        end: cut_end,
        shift,
    } = cut;
    let (start, end) = if end <= cut_start {
        (start, end)
    } else if start >= cut_start && end <= cut_end {
        return None;
    } else if start >= cut_end {
        (start - shift, end - shift)
    } else if start < cut_start && end > cut_end {
        (start, end - shift)
    } else if start < cut_start {
        (start, cut_start)
    } else {
        let start = cut_end - shift;
        (start, (end - shift).max(start))
    };
    (end > start).then_some((start, end))
}

#[derive(Clone, Copy)]
struct Camera3DCut {
    old_start: f64,
    new_start: f64,
    cut: Cut,
    retains_left: bool,
    retains_right: bool,
}

fn cut_camera3d_keyframes(
    keyframes: &mut Vec<frameever_project::Camera3DKeyframe>,
    edit: Camera3DCut,
) {
    if keyframes.is_empty() {
        return;
    }
    let mut old = std::mem::take(keyframes);
    old.sort_by(|left, right| left.time.total_cmp(&right.time));
    let cut_start_local = edit.cut.start - edit.old_start;
    let cut_end_local = edit.cut.end - edit.old_start;
    let boundary = |time: f64, left: bool| {
        let previous = old.iter().rev().find(|keyframe| keyframe.time <= time);
        let next = old.iter().find(|keyframe| keyframe.time >= time);
        frameever_project::Camera3DKeyframe {
            time,
            value: frameever_rendering::camera3d::sample_track(0.0, &old, time),
            out_easing: if left {
                None
            } else {
                previous.and_then(|keyframe| keyframe.out_easing)
            },
            in_easing: if left {
                next.and_then(|keyframe| keyframe.in_easing)
            } else {
                None
            },
        }
    };

    keyframes.extend(
        old.iter()
            .filter(|keyframe| edit.old_start + keyframe.time < edit.cut.start)
            .cloned(),
    );
    if edit.retains_left {
        let mut keyframe = boundary(cut_start_local, true);
        keyframe.time = edit.cut.start - edit.new_start;
        keyframes.push(keyframe);
    }
    if edit.retains_right {
        let mut keyframe = boundary(cut_end_local, false);
        keyframe.time = edit.cut.end - edit.cut.shift - edit.new_start;
        keyframes.push(keyframe);
    }
    keyframes.extend(
        old.into_iter()
            .filter(|keyframe| edit.old_start + keyframe.time > edit.cut.end)
            .map(|mut keyframe| {
                keyframe.time = edit.old_start + keyframe.time - edit.cut.shift - edit.new_start;
                keyframe
            }),
    );
    keyframes.sort_by(|left, right| left.time.total_cmp(&right.time));
}

#[cfg(test)]
mod tests;
