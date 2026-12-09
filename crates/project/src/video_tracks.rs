use serde::{Deserialize, Deserializer, Serialize};
use specta::Type;

mod audio;
mod framing;
mod layout;
mod on_disk;
mod plan;

pub use audio::*;
pub use framing::*;
pub use layout::*;
pub use plan::*;

pub type Rect = [f32; 4];

pub const PANE_GAP_FRACTION: f32 = 0.02;
pub const PICTURE_IN_PICTURE_MARGIN: f32 = 0.03;

fn default_volume() -> f64 {
    1.0
}

fn is_unit_volume(volume: &f64) -> bool {
    (*volume - 1.0).abs() < f64::EPSILON
}

fn muted_by_default() -> bool {
    true
}

fn is_true(value: &bool) -> bool {
    *value
}

fn is_first_track(track: &u32) -> bool {
    *track == 0
}

#[derive(Type, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VideoClip {
    #[serde(default, skip_serializing_if = "is_first_track")]
    pub track: u32,
    #[serde(rename = "recordingSegment")]
    pub recording_clip: u32,
    pub start: f64,
    pub trim_start: f64,
    pub trim_end: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub muted: bool,
    #[serde(default = "default_volume", skip_serializing_if = "is_unit_volume")]
    pub volume: f64,
}

impl VideoClip {
    pub fn duration(&self) -> f64 {
        (self.trim_end - self.trim_start).max(0.0)
    }

    pub fn end(&self) -> f64 {
        self.start + self.duration()
    }

    pub fn volume(&self) -> f64 {
        if self.volume.is_finite() {
            self.volume.clamp(0.0, 2.0)
        } else {
            1.0
        }
    }

    pub fn source_time_at(&self, time: f64) -> Option<f64> {
        (time >= self.start && time < self.end()).then_some(self.trim_start + (time - self.start))
    }
}

#[derive(Type, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VideoTrack {
    #[serde(default, skip_serializing_if = "Framing::is_default")]
    pub framing: Framing,
    #[serde(default = "muted_by_default", skip_serializing_if = "is_true")]
    pub muted: bool,
    #[serde(default = "default_volume", skip_serializing_if = "is_unit_volume")]
    pub volume: f64,
}

impl Default for VideoTrack {
    fn default() -> Self {
        Self {
            framing: Framing::default(),
            muted: true,
            volume: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VideoSource {
    pub track: usize,
    pub clip_index: usize,
    pub recording_clip: u32,
    pub source_time: f64,
}

#[derive(Type, Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VideoTracks {
    pub tracks: Vec<VideoTrack>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub clips: Vec<VideoClip>,
    #[serde(skip_serializing_if = "Framing::is_default")]
    pub main_framing: Framing,
    #[serde(skip_serializing_if = "MainAudio::is_default")]
    pub main_audio: MainAudio,
    #[serde(skip_serializing_if = "VideoLayout::is_default")]
    pub layout: VideoLayout,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub layouts: Vec<VideoLayoutSegment>,
}

impl<'de> Deserialize<'de> for VideoTracks {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Option::<on_disk::OnDisk>::deserialize(deserializer)
            .map(|saved| saved.map(Self::from).unwrap_or_default())
    }
}

impl VideoTracks {
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty() && self.layouts.is_empty()
    }

    pub fn is_engaged(&self) -> bool {
        self.clips
            .iter()
            .any(|clip| (clip.track as usize) < self.tracks.len())
    }

    pub fn pictures(&self) -> usize {
        self.tracks.len() + 1
    }

    pub fn track_clips(&self, track: usize) -> impl Iterator<Item = (usize, &VideoClip)> {
        self.clips
            .iter()
            .enumerate()
            .filter(move |(_, clip)| clip.track as usize == track)
    }

    pub fn source_at(&self, track: usize, time: f64) -> Option<VideoSource> {
        self.track_clips(track).find_map(|(clip_index, clip)| {
            clip.source_time_at(time).map(|source_time| VideoSource {
                track,
                clip_index,
                recording_clip: clip.recording_clip,
                source_time,
            })
        })
    }

    pub fn sources_at(&self, time: f64) -> impl Iterator<Item = VideoSource> + '_ {
        (0..self.tracks.len()).filter_map(move |track| self.source_at(track, time))
    }

    pub fn end(&self) -> f64 {
        self.clips.iter().map(VideoClip::end).fold(0.0, f64::max)
    }

    pub fn clips_mut(&mut self) -> impl Iterator<Item = &mut VideoClip> {
        self.clips.iter_mut()
    }

    pub fn free_start(&self, track: usize, start: f64, duration: f64) -> f64 {
        let mut start = start.max(0.0);
        loop {
            let blocker = self
                .track_clips(track)
                .map(|(_, clip)| clip)
                .filter(|clip| clip.start < start + duration && start < clip.end())
                .map(VideoClip::end)
                .fold(None, |latest: Option<f64>, end| {
                    Some(latest.map_or(end, |latest| latest.max(end)))
                });
            match blocker {
                Some(end) => start = end,
                None => return start,
            }
        }
    }

    pub fn add_clip(
        &mut self,
        track: usize,
        recording_clip: u32,
        start: f64,
        trim_start: f64,
        trim_end: f64,
        name: Option<String>,
    ) -> VideoClip {
        while self.tracks.len() <= track {
            self.add_track();
        }
        let duration = (trim_end - trim_start).max(0.0);
        let clip = VideoClip {
            track: track as u32,
            recording_clip,
            start: self.free_start(track, start, duration),
            trim_start,
            trim_end,
            name,
            muted: false,
            volume: 1.0,
        };
        self.clips.push(clip.clone());
        self.clips
            .sort_by(|a, b| a.track.cmp(&b.track).then(a.start.total_cmp(&b.start)));
        clip
    }

    pub fn push_track(&mut self, clips: Vec<VideoClip>) -> usize {
        let track = self.add_track();
        self.clips.extend(clips.into_iter().map(|clip| VideoClip {
            track: track as u32,
            ..clip
        }));
        track
    }

    pub fn framing(&self, picture: Picture) -> Option<&Framing> {
        match picture {
            Picture::Main => Some(&self.main_framing),
            Picture::Track(track) => self.tracks.get(track).map(|track| &track.framing),
        }
    }

    pub fn framing_mut(&mut self, picture: Picture) -> Option<&mut Framing> {
        match picture {
            Picture::Main => Some(&mut self.main_framing),
            Picture::Track(track) => self.tracks.get_mut(track).map(|track| &mut track.framing),
        }
    }

    pub fn add_track(&mut self) -> usize {
        self.tracks.push(VideoTrack::default());
        self.tracks.len() - 1
    }

    pub fn remove_track(&mut self, track: usize) -> Option<VideoTrack> {
        if track >= self.tracks.len() {
            return None;
        }
        let removed = self.tracks.remove(track);
        self.clips.retain(|clip| clip.track as usize != track);
        for clip in &mut self.clips {
            if clip.track as usize > track {
                clip.track -= 1;
            }
        }
        self.layout.forget_track(track);
        for segment in &mut self.layouts {
            let mut layout = segment.layout();
            layout.forget_track(track);
            segment.set_layout(layout);
        }
        if self.tracks.is_empty() {
            *self = Self::default();
        }
        Some(removed)
    }

    pub fn layout_mut_at(&mut self, time: f64) -> LayoutTarget {
        match layout_segment_at(&self.layouts, time) {
            Some(index) => LayoutTarget::Segment(index),
            None => LayoutTarget::Project,
        }
    }

    pub fn layout_of(&self, target: LayoutTarget) -> Option<VideoLayout> {
        match target {
            LayoutTarget::Project => Some(self.layout.clone()),
            LayoutTarget::Segment(index) => self.layouts.get(index).map(VideoLayoutSegment::layout),
        }
    }

    pub fn set_layout_of(&mut self, target: LayoutTarget, layout: VideoLayout) -> bool {
        match target {
            LayoutTarget::Project => {
                let changed = self.layout != layout;
                self.layout = layout;
                changed
            }
            LayoutTarget::Segment(index) => match self.layouts.get_mut(index) {
                Some(segment) => {
                    let changed = segment.layout() != layout;
                    segment.set_layout(layout);
                    changed
                }
                None => false,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LayoutTarget {
    Project,
    Segment(usize),
}

#[cfg(test)]
mod tests;
