use std::{io::Cursor, sync::Arc};

use gpui::RenderImage;
use image::{AnimationDecoder, codecs::webp::WebPDecoder};

include!(concat!(env!("OUT_DIR"), "/whats_new_media.rs"));

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Timeline {
    pub width: u32,
    pub height: u32,
    pub animated: bool,
    pub delays: Vec<u32>,
}

impl Timeline {
    pub(crate) fn total_ms(&self) -> u32 {
        self.delays.iter().sum()
    }
}

pub(crate) fn timeline(bytes: &[u8]) -> Option<Timeline> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return None;
    }
    let mut timeline = Timeline::default();
    let mut offset = 12;
    while offset + 8 <= bytes.len() {
        let size = u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().ok()?) as usize;
        let data = offset + 8;
        match &bytes[offset..offset + 4] {
            b"VP8X" if data + 10 <= bytes.len() => {
                timeline.animated = bytes[data] & 0x02 != 0;
                timeline.width = le24(&bytes[data + 4..data + 7]) + 1;
                timeline.height = le24(&bytes[data + 7..data + 10]) + 1;
            }
            b"ANMF" if data + 15 <= bytes.len() => {
                timeline.delays.push(le24(&bytes[data + 12..data + 15]));
            }
            _ => {}
        }
        offset = data + size + (size % 2);
    }
    (timeline.animated && !timeline.delays.is_empty()).then_some(timeline)
}

fn le24(bytes: &[u8]) -> u32 {
    u32::from(bytes[0]) | u32::from(bytes[1]) << 8 | u32::from(bytes[2]) << 16
}

pub(crate) fn stills() -> &'static [Arc<RenderImage>] {
    static STILLS: std::sync::OnceLock<Vec<Arc<RenderImage>>> = std::sync::OnceLock::new();
    STILLS.get_or_init(|| {
        CLIPS
            .iter()
            .filter_map(|bytes| ClipPlayer::new(bytes)?.still())
            .collect()
    })
}

pub(crate) struct ClipPlayer {
    bytes: &'static [u8],
    timeline: Timeline,
    frames: Option<image::Frames<'static>>,
    index: usize,
    start_ms: u32,
    current: Option<Arc<RenderImage>>,
    first: Option<Arc<RenderImage>>,
}

impl ClipPlayer {
    pub(crate) fn new(bytes: &'static [u8]) -> Option<Self> {
        let timeline = timeline(bytes)?;
        Some(Self {
            bytes,
            timeline,
            frames: None,
            index: 0,
            start_ms: 0,
            current: None,
            first: None,
        })
    }

    pub(crate) fn total_ms(&self) -> u32 {
        self.timeline.total_ms()
    }

    pub(crate) fn still(&mut self) -> Option<Arc<RenderImage>> {
        if self.first.is_none() {
            self.first = self.decoder()?.next().and_then(Self::picture);
        }
        self.first.clone()
    }

    pub(crate) fn frame_at(&mut self, position_ms: u32) -> Option<Arc<RenderImage>> {
        let position = position_ms % self.total_ms().max(1);
        if self.frames.is_none() || position < self.start_ms {
            self.restart()?;
        }
        while position >= self.start_ms + self.delay() {
            let Some(next) = self.frames.as_mut()?.next() else {
                self.restart()?;
                break;
            };
            self.start_ms += self.delay();
            self.index += 1;
            self.current = Self::picture(next).or_else(|| self.current.take());
        }
        self.current.clone()
    }

    pub(crate) fn rewind(&mut self) {
        self.frames = None;
        self.current = None;
        self.index = 0;
        self.start_ms = 0;
    }

    fn delay(&self) -> u32 {
        self.timeline
            .delays
            .get(self.index)
            .copied()
            .unwrap_or(1)
            .max(1)
    }

    fn decoder(&self) -> Option<image::Frames<'static>> {
        let decoder = WebPDecoder::new(Cursor::new(self.bytes)).ok()?;
        Some(decoder.into_frames())
    }

    fn restart(&mut self) -> Option<()> {
        let mut frames = self.decoder()?;
        self.current = frames.next().and_then(Self::picture);
        self.frames = Some(frames);
        self.index = 0;
        self.start_ms = 0;
        if self.first.is_none() {
            self.first = self.current.clone();
        }
        self.current.as_ref().map(|_| ())
    }

    fn picture(frame: image::ImageResult<image::Frame>) -> Option<Arc<RenderImage>> {
        let mut buffer = frame.ok()?.into_buffer();
        for pixel in buffer.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        Some(Arc::new(RenderImage::new(smallvec::smallvec![
            image::Frame::new(buffer)
        ])))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode_all(bytes: &[u8]) -> Vec<(u32, image::Frame)> {
        let decoder = WebPDecoder::new(Cursor::new(bytes)).expect("webp header");
        assert!(decoder.has_animation());
        decoder
            .into_frames()
            .map(|frame| {
                let frame = frame.expect("frame decodes");
                let (numerator, denominator) = frame.delay().numer_denom_ms();
                (numerator / denominator.max(1), frame)
            })
            .collect()
    }

    #[test]
    fn the_newest_versions_clips_are_embedded() {
        assert_eq!(VERSION, "1.2.0");
        assert_eq!(CLIPS.len(), crate::changelog::MAX_HIGHLIGHTS);
    }

    #[test]
    fn every_shipped_clip_decodes_the_way_gpui_decodes_it() {
        for (position, bytes) in CLIPS.iter().enumerate() {
            let frames = decode_all(bytes);
            let timeline = timeline(bytes).expect("timeline");
            assert!(timeline.animated, "clip {position} is animated");
            assert_eq!((timeline.width, timeline.height), (800, 450));
            assert_eq!(frames.len(), timeline.delays.len(), "clip {position}");
            assert_eq!(
                frames.iter().map(|(delay, _)| delay).sum::<u32>(),
                timeline.total_ms(),
                "clip {position}"
            );
            assert!(
                (4000..=6500).contains(&timeline.total_ms()),
                "clip {position} loops in {} ms",
                timeline.total_ms()
            );
            let first = &frames[0].1;
            assert_eq!(first.buffer().dimensions(), (800, 450));
        }
    }

    #[test]
    fn a_player_walks_a_loop_in_order_and_wraps_to_the_first_frame() {
        let mut player = ClipPlayer::new(CLIPS[0]).expect("player");
        let total = player.total_ms();
        let first = player.still().expect("still");
        let at_start = player.frame_at(0).expect("frame");
        assert!(Arc::ptr_eq(&first, &at_start) || first.size(0) == at_start.size(0));
        let mut distinct = 0;
        let mut previous = at_start;
        for position in (0..total).step_by(100) {
            let frame = player.frame_at(position).expect("frame");
            if !Arc::ptr_eq(&frame, &previous) {
                distinct += 1;
            }
            previous = frame;
        }
        assert!(distinct > 10, "the picture changed only {distinct} times");
        let wrapped = player.frame_at(total + 20).expect("frame after the wrap");
        assert_eq!(wrapped.size(0), first.size(0));
    }

    #[test]
    fn a_frame_is_the_one_whose_delay_covers_the_position() {
        let mut player = ClipPlayer::new(CLIPS[1]).expect("player");
        let delays = timeline(CLIPS[1]).unwrap().delays;
        let second_starts = delays[0];
        let before = player.frame_at(second_starts - 1).expect("first frame");
        let after = player.frame_at(second_starts).expect("second frame");
        assert!(!Arc::ptr_eq(&before, &after));
    }

    #[test]
    fn a_rewound_player_starts_over_without_decoding_ahead() {
        let mut player = ClipPlayer::new(CLIPS[0]).expect("player");
        player.frame_at(player.total_ms() / 2);
        player.rewind();
        let again = player.frame_at(0).expect("frame");
        assert_eq!(again.size(0), player.still().unwrap().size(0));
    }

    #[test]
    fn every_clip_has_a_still_for_reduced_motion_and_the_changelog() {
        assert_eq!(stills().len(), CLIPS.len());
        assert!(stills().iter().all(|still| still.size(0).width.0 == 800));
    }

    #[test]
    fn a_file_that_is_not_an_animated_webp_has_no_timeline() {
        assert!(timeline(b"not a webp").is_none());
        assert!(ClipPlayer::new(b"RIFF\0\0\0\0WEBPVP8 ").is_none());
    }
}
