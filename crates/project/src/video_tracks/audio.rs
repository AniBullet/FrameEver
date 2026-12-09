use serde::{Deserialize, Serialize};
use specta::Type;

use super::{VideoClip, VideoTrack, VideoTracks};

pub const VOLUME_RANGE: (f64, f64) = (0.0, 2.0);

fn unit_volume() -> f64 {
    1.0
}

pub(super) fn level(volume: f64) -> f32 {
    if volume.is_finite() {
        volume.clamp(VOLUME_RANGE.0, VOLUME_RANGE.1) as f32
    } else {
        1.0
    }
}

#[derive(Type, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct MainAudio {
    pub muted: bool,
    #[serde(default = "unit_volume")]
    pub volume: f64,
}

impl Default for MainAudio {
    fn default() -> Self {
        Self {
            muted: false,
            volume: 1.0,
        }
    }
}

impl MainAudio {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn gain(&self) -> f32 {
        if self.muted { 0.0 } else { level(self.volume) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AudioSlice {
    pub track: usize,
    pub recording_clip: u32,
    pub out_offset: usize,
    pub count: usize,
    pub source_sample: usize,
    pub gain: f32,
}

impl VideoClip {
    fn clip_gain(&self) -> f32 {
        if self.muted { 0.0 } else { level(self.volume) }
    }
}

impl VideoTrack {
    pub fn gain(&self) -> f32 {
        if self.muted { 0.0 } else { level(self.volume) }
    }
}

impl VideoTracks {
    fn clip_level(&self, clip: &VideoClip) -> f32 {
        self.tracks
            .get(clip.track as usize)
            .map_or(0.0, |track| track.gain() * clip.clip_gain())
    }

    pub fn main_gain(&self) -> f32 {
        if self.is_engaged() {
            self.main_audio.gain()
        } else {
            1.0
        }
    }

    pub fn is_audible(&self) -> bool {
        self.clips.iter().any(|clip| self.clip_level(clip) > 0.0)
    }

    pub fn audio_slices(&self, sample_rate: u32, start: usize, count: usize) -> Vec<AudioSlice> {
        let rate = f64::from(sample_rate);
        let block_end = start + count;
        self.clips
            .iter()
            .filter_map(|clip| {
                let gain = self.clip_level(clip);
                if gain <= 0.0 || count == 0 {
                    return None;
                }
                let first = (clip.start * rate).round() as usize;
                let last = (clip.end() * rate).round() as usize;
                let from = first.max(start);
                let to = last.min(block_end);
                if from >= to {
                    return None;
                }
                let source_origin = (clip.trim_start * rate).round() as usize;
                Some(AudioSlice {
                    track: clip.track as usize,
                    recording_clip: clip.recording_clip,
                    out_offset: from - start,
                    count: to - from,
                    source_sample: source_origin + (from - first),
                    gain,
                })
            })
            .collect()
    }
}
