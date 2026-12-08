use serde::{Deserialize, Serialize};
use specta::Type;

use super::{ComparisonClip, ComparisonTrack};

pub const VOLUME_RANGE: (f64, f64) = (0.0, 2.0);

fn unit_volume() -> f64 {
    1.0
}

fn muted_by_default() -> bool {
    true
}

#[derive(Type, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ComparisonAudio {
    pub main_muted: bool,
    #[serde(default = "unit_volume")]
    pub main_volume: f64,
    #[serde(default = "muted_by_default")]
    pub comparison_muted: bool,
    #[serde(default = "unit_volume")]
    pub comparison_volume: f64,
}

impl Default for ComparisonAudio {
    fn default() -> Self {
        Self {
            main_muted: false,
            main_volume: 1.0,
            comparison_muted: true,
            comparison_volume: 1.0,
        }
    }
}

fn level(volume: f64) -> f32 {
    if volume.is_finite() {
        volume.clamp(VOLUME_RANGE.0, VOLUME_RANGE.1) as f32
    } else {
        1.0
    }
}

impl ComparisonAudio {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn main_gain(&self) -> f32 {
        if self.main_muted {
            0.0
        } else {
            level(self.main_volume)
        }
    }

    pub fn comparison_gain(&self) -> f32 {
        if self.comparison_muted {
            0.0
        } else {
            level(self.comparison_volume)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AudioSlice {
    pub recording_clip: u32,
    pub out_offset: usize,
    pub count: usize,
    pub source_sample: usize,
    pub gain: f32,
}

impl ComparisonClip {
    fn clip_gain(&self) -> f32 {
        if self.muted { 0.0 } else { level(self.volume) }
    }
}

impl ComparisonTrack {
    pub fn main_gain(&self) -> f32 {
        if self.is_engaged() {
            self.audio.main_gain()
        } else {
            1.0
        }
    }

    pub fn is_audible(&self) -> bool {
        self.is_engaged()
            && self.audio.comparison_gain() > 0.0
            && self.clips.iter().any(|clip| clip.clip_gain() > 0.0)
    }

    pub fn audio_slices(&self, sample_rate: u32, start: usize, count: usize) -> Vec<AudioSlice> {
        let track_gain = self.audio.comparison_gain();
        if track_gain <= 0.0 || count == 0 {
            return Vec::new();
        }
        let rate = f64::from(sample_rate);
        let block_end = start + count;
        self.clips
            .iter()
            .filter_map(|clip| {
                let gain = clip.clip_gain() * track_gain;
                if gain <= 0.0 {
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
