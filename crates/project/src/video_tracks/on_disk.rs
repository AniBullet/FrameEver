use serde::Deserialize;

use super::{
    Framing, MainAudio, VideoClip, VideoLayout, VideoLayoutKind, VideoLayoutSegment, VideoTrack,
    VideoTracks,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct OnDisk {
    #[serde(default)]
    tracks: Option<Vec<VideoTrack>>,
    #[serde(default)]
    main_framing: Framing,
    #[serde(default)]
    main_audio: MainAudio,
    #[serde(default)]
    layout: Option<VideoLayout>,
    #[serde(default)]
    layouts: Vec<VideoLayoutSegment>,
    #[serde(default)]
    clips: Vec<VideoClip>,
    #[serde(default)]
    framing: ComparisonFraming,
    #[serde(default)]
    audio: ComparisonAudio,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct ComparisonFraming {
    main: Framing,
    comparison: Framing,
}

fn unit_volume() -> f64 {
    1.0
}

fn muted_by_default() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct ComparisonAudio {
    main_muted: bool,
    #[serde(default = "unit_volume")]
    main_volume: f64,
    #[serde(default = "muted_by_default")]
    comparison_muted: bool,
    #[serde(default = "unit_volume")]
    comparison_volume: f64,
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

impl From<OnDisk> for VideoTracks {
    fn from(saved: OnDisk) -> Self {
        match saved.tracks {
            Some(tracks) => Self {
                tracks,
                clips: saved.clips,
                main_framing: saved.main_framing,
                main_audio: saved.main_audio,
                layout: saved.layout.unwrap_or_default(),
                layouts: saved.layouts,
            },
            None => Self {
                clips: saved
                    .clips
                    .into_iter()
                    .map(|clip| VideoClip { track: 0, ..clip })
                    .collect(),
                tracks: vec![VideoTrack {
                    framing: saved.framing.comparison,
                    muted: saved.audio.comparison_muted,
                    volume: saved.audio.comparison_volume,
                }],
                main_framing: saved.framing.main,
                main_audio: MainAudio {
                    muted: saved.audio.main_muted,
                    volume: saved.audio.main_volume,
                },
                layout: VideoLayout::preset(VideoLayoutKind::SideBySide),
                layouts: saved.layouts,
            },
        }
    }
}
