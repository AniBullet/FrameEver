use std::{
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

use ffmpeg::util::rational::Rational;
use frameever_enc_ffmpeg::h264::H264Encoder;
use frameever_media_info::{Pixel, VideoInfo};
use frameever_project::{
    BackgroundSource, LayoutCorner, ProjectConfiguration, VideoClip, VideoLayout, VideoLayoutKind,
    VideoLayoutSegment, VideoTracks, XY,
};

use crate::{
    ExporterBase,
    mp4::{ExportCodec, ExportCompression, Mp4ExportSettings},
};

pub(crate) const RED: [u8; 3] = [255, 0, 0];
pub(crate) const BLUE: [u8; 3] = [0, 0, 255];
pub(crate) const YELLOW: [u8; 3] = [255, 255, 0];
pub(crate) const GREEN: [u8; 3] = [0, 255, 0];
pub(crate) const MAGENTA: [u8; 3] = [255, 0, 255];
pub(crate) const WHITE: [u8; 3] = [255, 255, 255];
pub(crate) const BACKGROUND: [u8; 3] = [40, 40, 40];
pub(crate) const FPS: u32 = 30;
pub(crate) const OUTPUT: (u32, u32) = (640, 360);

fn yuv(rgb: [u8; 3]) -> [u8; 3] {
    let [r, g, b] = rgb.map(f32::from);
    let y = 16.0 + 0.183 * r + 0.614 * g + 0.062 * b;
    let u = 128.0 - 0.101 * r - 0.339 * g + 0.439 * b;
    let v = 128.0 + 0.439 * r - 0.399 * g - 0.040 * b;
    [y, u, v].map(|value| value.round().clamp(0.0, 255.0) as u8)
}

pub(crate) fn write_clip(
    path: &Path,
    width: u32,
    height: u32,
    seconds: f64,
    colour_at: impl Fn(f64) -> [u8; 3],
) {
    write_pattern_clip(path, width, height, seconds, |time, _, _| colour_at(time));
}

pub(crate) fn write_pattern_clip(
    path: &Path,
    width: u32,
    height: u32,
    seconds: f64,
    colour_at: impl Fn(f64, f32, f32) -> [u8; 3],
) {
    let info = VideoInfo {
        pixel_format: Pixel::YUV420P,
        width,
        height,
        time_base: Rational(1, 1_000_000),
        frame_rate: Rational(FPS as i32, 1),
    };
    let mut output = ffmpeg::format::output_as(path, "mp4").unwrap();
    let mut encoder = H264Encoder::builder(info)
        .with_encoder_priority_override(&["libx264"])
        .build(&mut output)
        .unwrap();
    output.write_header().unwrap();
    for index in 0..(seconds * f64::from(FPS)).round() as u32 {
        let time = f64::from(index) / f64::from(FPS);
        let mut frame = ffmpeg::frame::Video::new(info.pixel_format, width, height);
        for plane in 0..3 {
            let (columns, rows) = if plane == 0 {
                (width as usize, height as usize)
            } else {
                (width as usize / 2, height as usize / 2)
            };
            let stride = frame.stride(plane);
            let data = frame.data_mut(plane);
            for row in 0..rows {
                for column in 0..columns {
                    let x = (column as f32 + 0.5) / columns as f32;
                    let y = (row as f32 + 0.5) / rows as f32;
                    data[row * stride + column] = yuv(colour_at(time, x, y))[plane];
                }
            }
        }
        encoder
            .queue_frame(frame, Duration::from_secs_f64(time), &mut output)
            .unwrap();
    }
    encoder.flush(&mut output).unwrap();
    output.write_trailer().unwrap();
}

pub(crate) fn write_tone(path: &Path, hertz: f32, amplitude: f32, seconds: f32) {
    let rate = 48_000.0;
    let frames = (rate * seconds) as usize;
    let mut data = Vec::with_capacity(frames * 4);
    for index in 0..frames {
        let value = amplitude * (std::f32::consts::TAU * hertz * index as f32 / rate).sin();
        let value = (value * f32::from(i16::MAX)) as i16;
        data.extend(value.to_le_bytes());
        data.extend(value.to_le_bytes());
    }
    let mut wav = Vec::with_capacity(44 + data.len());
    wav.extend(b"RIFF");
    wav.extend((36 + data.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(48_000u32.to_le_bytes());
    wav.extend((48_000u32 * 4).to_le_bytes());
    wav.extend(4u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend((data.len() as u32).to_le_bytes());
    wav.extend(data);
    std::fs::write(path, wav).unwrap();
}

pub(crate) const CURSOR_AT: (f64, f64) = (0.4, 0.5);

fn write_cursor(dir: &Path) {
    image::RgbaImage::from_pixel(32, 32, image::Rgba([255, 255, 255, 255]))
        .save(dir.join("cursor.png"))
        .unwrap();
    let moves = [0.0, 3000.0].map(|time_ms| {
        serde_json::json!({
            "active_modifiers": [],
            "cursor_id": "0",
            "time_ms": time_ms,
            "x": CURSOR_AT.0,
            "y": CURSOR_AT.1,
        })
    });
    std::fs::write(
        dir.join("c.cursor.json"),
        serde_json::to_vec(&serde_json::json!({ "clicks": [], "moves": moves })).unwrap(),
    )
    .unwrap();
}

pub(crate) struct Fixture {
    pub dir: tempfile::TempDir,
}

impl Fixture {
    pub fn new() -> Self {
        ffmpeg::init().unwrap();
        let dir = tempfile::tempdir().unwrap();
        write_clip(&dir.path().join("a.mp4"), 320, 180, 3.0, |_| RED);
        write_clip(&dir.path().join("b.mp4"), 320, 180, 3.0, |time| {
            if time < 1.0 { BLUE } else { YELLOW }
        });
        write_pattern_clip(&dir.path().join("c.mp4"), 320, 180, 3.0, |_, x, _| {
            if x < 0.5 { GREEN } else { MAGENTA }
        });
        write_cursor(dir.path());
        write_tone(&dir.path().join("a.wav"), 440.0, 0.25, 3.0);
        write_tone(&dir.path().join("b.wav"), 1760.0, 0.25, 3.0);
        std::fs::write(
            dir.path().join("recording-meta.json"),
            serde_json::to_vec(&serde_json::json!({
                "pretty_name": "Comparison export test",
                "segments": [
                    {
                        "display": {"path": "a.mp4", "fps": FPS},
                        "mic": {"path": "a.wav"}
                    },
                    {
                        "display": {"path": "b.mp4", "fps": FPS},
                        "mic": {"path": "b.wav"}
                    },
                    {
                        "display": {"path": "c.mp4", "fps": FPS},
                        "cursor": "c.cursor.json"
                    }
                ],
                "cursors": {
                    "0": {
                        "imagePath": "cursor.png",
                        "hotspot": {"x": 0.5, "y": 0.5}
                    }
                }
            }))
            .unwrap(),
        )
        .unwrap();
        let fixture = Self { dir };
        fixture.write_config(|_| {});
        fixture
    }

    pub fn write_config(&self, edit: impl FnOnce(&mut ProjectConfiguration)) {
        let mut config: ProjectConfiguration = serde_json::from_value(serde_json::json!({
            "timeline": {
                "segments": [
                    { "recordingSegment": 0, "start": 0.0, "end": 3.0, "timescale": 1.0 }
                ],
                "zoomSegments": []
            }
        }))
        .unwrap();
        config.background.source = BackgroundSource::Color {
            value: BACKGROUND.map(u16::from),
            alpha: 255,
        };
        config.background.padding = 0.0;
        config.background.rounding = 0.0;
        config.background.shadow = 0.0;
        config.background.advanced_shadow = None;
        edit(&mut config);
        config.write(self.dir.path()).unwrap();
    }

    pub fn path(&self) -> PathBuf {
        self.dir.path().to_path_buf()
    }
}

pub(crate) fn comparison_clip(
    recording_clip: u32,
    start: f64,
    trim_start: f64,
    trim_end: f64,
) -> VideoClip {
    VideoClip {
        track: 0,
        recording_clip,
        start,
        trim_start,
        trim_end,
        name: None,
        muted: false,
        volume: 1.0,
    }
}

pub(crate) fn side_by_side(clips: Vec<VideoClip>) -> VideoTracks {
    let mut video = VideoTracks {
        layout: VideoLayout::preset(VideoLayoutKind::SideBySide),
        ..Default::default()
    };
    video.push_track(clips);
    video
}

pub(crate) fn with_comparison(config: &mut ProjectConfiguration, clips: Vec<VideoClip>) {
    with_track(config, side_by_side(clips));
}

pub(crate) fn with_track(config: &mut ProjectConfiguration, video: VideoTracks) {
    config.timeline.as_mut().unwrap().video = video;
}

pub(crate) fn with_layouts(
    config: &mut ProjectConfiguration,
    clips: Vec<VideoClip>,
    layouts: Vec<VideoLayoutSegment>,
) {
    with_track(
        config,
        VideoTracks {
            layouts,
            ..side_by_side(clips)
        },
    );
}

pub(crate) async fn export(fixture: &Fixture, name: &str) -> PathBuf {
    let output = fixture.dir.path().join(name);
    let base = ExporterBase::builder(fixture.path())
        .with_output_path(output)
        .with_force_ffmpeg_decoder(true)
        .build_for_mp4(Arc::new(AtomicBool::new(false)))
        .await
        .unwrap();
    Mp4ExportSettings {
        fps: FPS,
        resolution_base: XY::new(OUTPUT.0, OUTPUT.1),
        compression: ExportCompression::Maximum,
        custom_bpp: None,
        force_ffmpeg_decoder: true,
        optimize_filesize: false,
        codec: ExportCodec::H264,
    }
    .export_prepared(base, |_| true)
    .await
    .unwrap()
}

pub(crate) struct Decoded {
    pub width: u32,
    pub height: u32,
    pub frames: Vec<(f64, Vec<u8>)>,
}

impl Decoded {
    pub fn at(&self, time: f64) -> &[u8] {
        let index = self
            .frames
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| (a.0 - time).abs().total_cmp(&(b.0 - time).abs()))
            .map(|(index, _)| index)
            .unwrap();
        &self.frames[index].1
    }

    pub fn pixel(&self, time: f64, x: f32, y: f32) -> [u8; 3] {
        let column = ((x * self.width as f32) as u32).min(self.width - 1);
        let row = ((y * self.height as f32) as u32).min(self.height - 1);
        let offset = ((row * self.width + column) * 3) as usize;
        let frame = self.at(time);
        [frame[offset], frame[offset + 1], frame[offset + 2]]
    }
}

pub(crate) fn decode_video(path: &Path) -> Decoded {
    let mut input = ffmpeg::format::input(path).unwrap();
    let stream = input.streams().best(ffmpeg::media::Type::Video).unwrap();
    let index = stream.index();
    let time_base = f64::from(stream.time_base());
    let mut decoder = ffmpeg::codec::Context::from_parameters(stream.parameters())
        .unwrap()
        .decoder()
        .video()
        .unwrap();
    let (width, height) = (decoder.width(), decoder.height());
    let mut scaler = ffmpeg::software::scaling::Context::get(
        decoder.format(),
        width,
        height,
        ffmpeg::format::Pixel::RGB24,
        width,
        height,
        ffmpeg::software::scaling::Flags::BILINEAR,
    )
    .unwrap();
    let mut frames = Vec::new();
    let mut take = |decoder: &mut ffmpeg::decoder::Video| {
        let mut decoded = ffmpeg::frame::Video::empty();
        while decoder.receive_frame(&mut decoded).is_ok() {
            let mut rgb = ffmpeg::frame::Video::empty();
            scaler.run(&decoded, &mut rgb).unwrap();
            let stride = rgb.stride(0);
            let data = rgb.data(0);
            let mut packed = Vec::with_capacity((width * height * 3) as usize);
            for row in 0..height as usize {
                packed.extend_from_slice(&data[row * stride..row * stride + width as usize * 3]);
            }
            let time = decoded.pts().unwrap_or(0) as f64 * time_base;
            frames.push((time, packed));
        }
    };
    for (stream, packet) in input.packets() {
        if stream.index() == index {
            decoder.send_packet(&packet).unwrap();
            take(&mut decoder);
        }
    }
    decoder.send_eof().unwrap();
    take(&mut decoder);
    Decoded {
        width,
        height,
        frames,
    }
}

pub(crate) fn decode_audio(path: &Path) -> (u32, Vec<f32>) {
    let mut input = ffmpeg::format::input(path).unwrap();
    let stream = input.streams().best(ffmpeg::media::Type::Audio).unwrap();
    let index = stream.index();
    let mut decoder = ffmpeg::codec::Context::from_parameters(stream.parameters())
        .unwrap()
        .decoder()
        .audio()
        .unwrap();
    let rate = decoder.rate();
    let mut samples = Vec::new();
    let mut take = |decoder: &mut ffmpeg::decoder::Audio| {
        let mut frame = ffmpeg::frame::Audio::empty();
        while decoder.receive_frame(&mut frame).is_ok() {
            match frame.format() {
                ffmpeg::format::Sample::F32(_) => {
                    samples.extend_from_slice(&frame.plane::<f32>(0)[..frame.samples()])
                }
                ffmpeg::format::Sample::I16(_) => samples.extend(
                    frame.plane::<i16>(0)[..frame.samples()]
                        .iter()
                        .map(|value| f32::from(*value) / f32::from(i16::MAX)),
                ),
                other => panic!("unexpected sample format {other:?}"),
            }
        }
    };
    for (stream, packet) in input.packets() {
        if stream.index() == index {
            decoder.send_packet(&packet).unwrap();
            take(&mut decoder);
        }
    }
    decoder.send_eof().unwrap();
    take(&mut decoder);
    (rate, samples)
}

pub(crate) fn tone_level(rate: u32, samples: &[f32], from: f64, to: f64, hertz: f32) -> f32 {
    let slice = &samples[(from * f64::from(rate)) as usize..(to * f64::from(rate)) as usize];
    let step = std::f32::consts::TAU * hertz / rate as f32;
    let (mut real, mut imaginary) = (0.0f32, 0.0f32);
    for (index, value) in slice.iter().enumerate() {
        let angle = step * index as f32;
        real += value * angle.cos();
        imaginary += value * angle.sin();
    }
    2.0 * (real * real + imaginary * imaginary).sqrt() / slice.len() as f32
}

pub(crate) fn is_colour(pixel: [u8; 3], expected: [u8; 3]) -> bool {
    pixel
        .iter()
        .zip(expected)
        .all(|(actual, expected)| (i32::from(*actual) - i32::from(expected)).abs() < 60)
}

const STACK: usize = 32 * 1024 * 1024;

fn run(future: impl std::future::Future<Output = ()> + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(move || {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_stack_size(STACK)
                .enable_all()
                .build()
                .unwrap()
                .block_on(future);
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn a_project_without_a_comparison_track_exports_its_clip_full_frame() {
    run(async {
        let fixture = Fixture::new();
        let video = decode_video(&export(&fixture, "plain.mp4").await);
        for (x, y) in [(0.05, 0.05), (0.5, 0.5), (0.95, 0.95), (0.7, 0.3)] {
            assert!(
                is_colour(video.pixel(1.0, x, y), RED),
                "({x}, {y}) is {:?}",
                video.pixel(1.0, x, y)
            );
        }
    });
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn side_by_side_shows_the_first_video_left_and_the_comparison_right() {
    run(async {
        let fixture = Fixture::new();
        fixture.write_config(|config| {
            with_comparison(config, vec![comparison_clip(1, 0.5, 0.0, 1.0)]);
        });
        let video = decode_video(&export(&fixture, "side-by-side.mp4").await);

        for time in [0.2, 1.0, 2.0] {
            assert!(
                is_colour(video.pixel(time, 0.25, 0.5), RED),
                "left at {time}: {:?}",
                video.pixel(time, 0.25, 0.5)
            );
        }
        assert!(
            is_colour(video.pixel(1.0, 0.75, 0.5), BLUE),
            "right during the comparison: {:?}",
            video.pixel(1.0, 0.75, 0.5)
        );
        for time in [0.2, 1.8] {
            assert!(
                is_colour(video.pixel(time, 0.75, 0.5), BACKGROUND),
                "right at {time} where the comparison is not playing: {:?}",
                video.pixel(time, 0.75, 0.5)
            );
        }
        assert!(
            is_colour(video.pixel(1.0, 0.5, 0.5), BACKGROUND),
            "the gap between the halves shows the background: {:?}",
            video.pixel(1.0, 0.5, 0.5)
        );
    });
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn a_trimmed_comparison_clip_plays_from_its_trim_start() {
    run(async {
        let fixture = Fixture::new();
        fixture.write_config(|config| {
            with_comparison(config, vec![comparison_clip(1, 0.0, 1.0, 2.0)]);
        });
        let video = decode_video(&export(&fixture, "trimmed.mp4").await);
        assert!(
            is_colour(video.pixel(0.3, 0.75, 0.5), YELLOW),
            "{:?}",
            video.pixel(0.3, 0.75, 0.5)
        );
        assert!(
            is_colour(video.pixel(1.5, 0.75, 0.5), BACKGROUND),
            "{:?}",
            video.pixel(1.5, 0.75, 0.5)
        );
    });
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn the_export_carries_only_the_first_videos_sound() {
    run(async {
        let fixture = Fixture::new();
        fixture.write_config(|config| {
            with_comparison(config, vec![comparison_clip(1, 0.0, 0.0, 2.0)]);
        });
        let (rate, samples) = decode_audio(&export(&fixture, "sound.mp4").await);
        let first = tone_level(rate, &samples, 0.5, 1.5, 440.0);
        let second = tone_level(rate, &samples, 0.5, 1.5, 1760.0);
        assert!(first > 0.1, "the first video's tone is {first}");
        assert!(second < 0.02, "the comparison's tone is {second}");
    });
}

fn assert_colour(video: &Decoded, time: f64, x: f32, y: f32, expected: [u8; 3], what: &str) {
    let pixel = video.pixel(time, x, y);
    assert!(
        is_colour(pixel, expected),
        "{what} at {time}s ({x}, {y}): {pixel:?}, expected {expected:?}"
    );
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn wipe_splits_one_frame_at_the_divider() {
    run(async {
        let fixture = Fixture::new();
        fixture.write_config(|config| {
            let mut wipe = VideoLayoutSegment::new(0.0, 3.0, VideoLayoutKind::Wipe);
            wipe.divider = 30.0;
            with_layouts(config, vec![comparison_clip(1, 0.0, 0.0, 1.0)], vec![wipe]);
        });
        let video = decode_video(&export(&fixture, "wipe.mp4").await);
        assert_colour(&video, 0.5, 0.1, 0.5, RED, "left of the divider");
        assert_colour(&video, 0.5, 0.27, 0.5, RED, "just left of the divider");
        assert_colour(&video, 0.5, 0.33, 0.5, BLUE, "just right of the divider");
        assert_colour(&video, 0.5, 0.9, 0.5, BLUE, "right of the divider");
        assert_colour(
            &video,
            1.5,
            0.1,
            0.5,
            RED,
            "main side once the comparison ended",
        );
        assert_colour(
            &video,
            1.5,
            0.7,
            0.5,
            BACKGROUND,
            "comparison side once it ended",
        );
    });
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn wipe_keeps_the_two_sides_square_where_they_meet() {
    run(async {
        let fixture = Fixture::new();
        fixture.write_config(|config| {
            config.background.rounding = 50.0;
            with_layouts(
                config,
                vec![comparison_clip(1, 0.0, 0.0, 1.0)],
                vec![VideoLayoutSegment::new(0.0, 3.0, VideoLayoutKind::Wipe)],
            );
        });
        let video = decode_video(&export(&fixture, "wipe-rounded.mp4").await);
        assert_colour(
            &video,
            0.5,
            0.485,
            0.02,
            RED,
            "main beside the divider, near the top",
        );
        assert_colour(
            &video,
            0.5,
            0.515,
            0.02,
            BLUE,
            "comparison beside the divider, near the top",
        );
        assert_colour(
            &video,
            0.5,
            0.485,
            0.98,
            RED,
            "main beside the divider, near the bottom",
        );
        assert_colour(
            &video,
            0.5,
            0.515,
            0.98,
            BLUE,
            "comparison beside the divider, near the bottom",
        );
        assert_colour(
            &video,
            0.5,
            0.005,
            0.01,
            BACKGROUND,
            "the outer corner is rounded",
        );
    });
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn picture_in_picture_puts_the_comparison_in_the_chosen_corner_over_main() {
    run(async {
        let fixture = Fixture::new();
        fixture.write_config(|config| {
            let mut inset = VideoLayoutSegment::new(0.0, 3.0, VideoLayoutKind::PictureInPicture);
            inset.corner = LayoutCorner::TopRight;
            with_layouts(config, vec![comparison_clip(1, 0.0, 0.0, 1.0)], vec![inset]);
        });
        let video = decode_video(&export(&fixture, "pip.mp4").await);
        assert_colour(&video, 0.5, 0.82, 0.2, BLUE, "inside the inset");
        assert_colour(&video, 0.5, 0.5, 0.5, RED, "main behind the inset");
        assert_colour(&video, 0.5, 0.82, 0.5, RED, "main below the inset");
        assert_colour(&video, 0.5, 0.1, 0.1, RED, "main opposite the inset");
        assert_colour(&video, 0.5, 0.65, 0.2, RED, "main left of the inset");
        assert_colour(
            &video,
            1.5,
            0.82,
            0.2,
            RED,
            "main where the comparison ended",
        );
    });
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn picture_in_picture_follows_the_corner_and_the_inset_size() {
    run(async {
        let fixture = Fixture::new();
        fixture.write_config(|config| {
            let mut inset = VideoLayoutSegment::new(0.0, 3.0, VideoLayoutKind::PictureInPicture);
            inset.corner = LayoutCorner::BottomLeft;
            inset.inset = 50.0;
            with_layouts(config, vec![comparison_clip(1, 0.0, 0.0, 1.0)], vec![inset]);
        });
        let video = decode_video(&export(&fixture, "pip-corner.mp4").await);
        assert_colour(
            &video,
            0.5,
            0.3,
            0.75,
            BLUE,
            "inside the larger bottom left inset",
        );
        assert_colour(&video, 0.5, 0.52, 0.75, BLUE, "near the inset's right edge");
        assert_colour(&video, 0.5, 0.6, 0.75, RED, "past the inset's right edge");
        assert_colour(&video, 0.5, 0.82, 0.2, RED, "the top right is main");
    });
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn top_and_bottom_stack_the_two_videos() {
    run(async {
        let fixture = Fixture::new();
        fixture.write_config(|config| {
            with_layouts(
                config,
                vec![comparison_clip(1, 0.0, 0.0, 1.0)],
                vec![VideoLayoutSegment::new(
                    0.0,
                    3.0,
                    VideoLayoutKind::TopBottom,
                )],
            );
        });
        let video = decode_video(&export(&fixture, "top-bottom.mp4").await);
        assert_colour(&video, 0.5, 0.5, 0.25, RED, "the top half");
        assert_colour(&video, 0.5, 0.5, 0.75, BLUE, "the bottom half");
        assert_colour(&video, 0.5, 0.1, 0.75, BLUE, "the bottom half's left");
        assert_colour(
            &video,
            0.5,
            0.5,
            0.5,
            BACKGROUND,
            "the gap between the halves",
        );
        assert_colour(
            &video,
            1.5,
            0.5,
            0.25,
            RED,
            "the top once the comparison ended",
        );
        assert_colour(
            &video,
            1.5,
            0.5,
            0.75,
            BACKGROUND,
            "the bottom once it ended",
        );
    });
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn a_layout_segment_takes_over_from_the_default_when_it_starts() {
    run(async {
        let fixture = Fixture::new();
        fixture.write_config(|config| {
            let mut main_only = VideoLayoutSegment::new(1.5, 3.0, VideoLayoutKind::MainOnly);
            main_only.transition_in = 0.0;
            with_layouts(
                config,
                vec![comparison_clip(1, 0.0, 0.0, 3.0)],
                vec![main_only],
            );
        });
        let video = decode_video(&export(&fixture, "main-only.mp4").await);
        assert_colour(&video, 0.5, 0.25, 0.5, RED, "main before the layout starts");
        assert_colour(
            &video,
            0.5,
            0.75,
            0.5,
            BLUE,
            "comparison before the layout starts",
        );
        assert_colour(
            &video,
            2.2,
            0.75,
            0.5,
            RED,
            "main fills the frame once it starts",
        );
        assert_colour(
            &video,
            2.2,
            0.95,
            0.9,
            RED,
            "main fills the frame to its corner",
        );
    });
}

fn halves_track(framing: frameever_project::Framing) -> VideoTracks {
    let mut video = side_by_side(vec![comparison_clip(2, 0.0, 0.0, 2.0)]);
    video.tracks[0].framing = framing;
    video
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn an_unframed_half_shows_the_middle_of_its_picture() {
    run(async {
        let fixture = Fixture::new();
        fixture.write_config(|config| with_track(config, halves_track(Default::default())));
        let video = decode_video(&export(&fixture, "unframed.mp4").await);
        assert_colour(
            &video,
            1.0,
            0.55,
            0.5,
            GREEN,
            "left of the picture's middle",
        );
        assert_colour(
            &video,
            1.0,
            0.95,
            0.5,
            MAGENTA,
            "right of the picture's middle",
        );
    });
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn panning_a_zoomed_half_reaches_each_edge_of_its_picture() {
    run(async {
        let fixture = Fixture::new();
        let zoomed = |pan_x| frameever_project::Framing {
            zoom: 3.0,
            pan_x,
            ..Default::default()
        };
        fixture.write_config(|config| {
            with_track(config, halves_track(zoomed(1.0)));
        });
        let video = decode_video(&export(&fixture, "pan-left-edge.mp4").await);
        for x in [0.55, 0.75, 0.95] {
            assert_colour(&video, 1.0, x, 0.5, GREEN, "the left edge of the picture");
        }
        assert_colour(&video, 1.0, 0.25, 0.5, RED, "the other half is untouched");
        fixture.write_config(|config| {
            with_track(config, halves_track(zoomed(-1.0)));
        });
        let video = decode_video(&export(&fixture, "pan-right-edge.mp4").await);
        for x in [0.55, 0.75, 0.95] {
            assert_colour(
                &video,
                1.0,
                x,
                0.5,
                MAGENTA,
                "the right edge of the picture",
            );
        }
    });
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn fit_keeps_the_whole_picture_inside_its_half() {
    run(async {
        let fixture = Fixture::new();
        let fit = frameever_project::Framing {
            fit: frameever_project::FramingFit::Fit,
            ..Default::default()
        };
        fixture.write_config(|config| with_track(config, halves_track(fit)));
        let video = decode_video(&export(&fixture, "fit.mp4").await);
        assert_colour(&video, 1.0, 0.55, 0.5, GREEN, "the picture's left side");
        assert_colour(&video, 1.0, 0.95, 0.5, MAGENTA, "the picture's right side");
        assert_colour(&video, 1.0, 0.75, 0.1, BACKGROUND, "the border above");
        assert_colour(&video, 1.0, 0.75, 0.9, BACKGROUND, "the border below");
    });
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn a_comparison_clip_with_cursor_data_draws_its_cursor_inside_its_half() {
    run(async {
        let fixture = Fixture::new();
        fixture.write_config(|config| with_track(config, halves_track(Default::default())));
        let video = decode_video(&export(&fixture, "cursor.mp4").await);
        let x = 0.7528 + (CURSOR_AT.0 as f32 - 0.5);
        assert_colour(&video, 1.0, x, 0.5, WHITE, "the comparison's cursor");
        assert_colour(&video, 1.0, x + 0.12, 0.5, MAGENTA, "the picture beside it");
        assert_colour(&video, 1.0, 0.25, 0.5, RED, "no cursor in the first video");
    });
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn a_comparison_clip_without_cursor_data_draws_no_cursor() {
    run(async {
        let fixture = Fixture::new();
        fixture.write_config(|config| {
            with_comparison(config, vec![comparison_clip(1, 0.0, 0.0, 2.0)]);
        });
        let video = decode_video(&export(&fixture, "no-cursor.mp4").await);
        let x = 0.7528 + (CURSOR_AT.0 as f32 - 0.5);
        assert_colour(&video, 0.5, x, 0.5, BLUE, "nothing drawn over the picture");
    });
}

fn sounding(configure: impl FnOnce(&mut VideoTracks)) -> VideoTracks {
    let mut video = side_by_side(vec![comparison_clip(1, 0.0, 0.0, 2.0)]);
    configure(&mut video);
    video
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn an_unmuted_comparison_is_heard_with_the_first_video() {
    run(async {
        let fixture = Fixture::new();
        fixture.write_config(|config| {
            with_track(config, sounding(|audio| audio.tracks[0].muted = false));
        });
        let (rate, samples) = decode_audio(&export(&fixture, "both.mp4").await);
        let first = tone_level(rate, &samples, 0.5, 1.5, 440.0);
        let second = tone_level(rate, &samples, 0.5, 1.5, 1760.0);
        assert!(first > 0.1, "the first video's tone is {first}");
        assert!(second > 0.1, "the comparison's tone is {second}");
        let after = tone_level(rate, &samples, 2.2, 2.8, 1760.0);
        assert!(
            after < 0.02,
            "the comparison's tone after it ends is {after}"
        );
    });
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn muting_the_clip_track_leaves_only_the_comparison_audible() {
    run(async {
        let fixture = Fixture::new();
        fixture.write_config(|config| {
            with_track(
                config,
                sounding(|audio| {
                    audio.tracks[0].muted = false;
                    audio.main_audio.muted = true;
                }),
            );
        });
        let (rate, samples) = decode_audio(&export(&fixture, "only-comparison.mp4").await);
        let first = tone_level(rate, &samples, 0.5, 1.5, 440.0);
        let second = tone_level(rate, &samples, 0.5, 1.5, 1760.0);
        assert!(first < 0.02, "the first video's tone is {first}");
        assert!(second > 0.1, "the comparison's tone is {second}");
    });
}

fn write_timeline_key(fixture: &Fixture, key: &str, value: serde_json::Value) {
    let path = fixture.path().join("project-config.json");
    let mut config: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    config["timeline"][key] = value;
    std::fs::write(&path, serde_json::to_vec(&config).unwrap()).unwrap();
}

fn clips_json(recordings: &[u32]) -> serde_json::Value {
    recordings
        .iter()
        .enumerate()
        .map(|(track, recording_clip)| {
            serde_json::json!({
                "track": track,
                "recordingSegment": recording_clip,
                "start": 0.0,
                "trimStart": 0.0,
                "trimEnd": 3.0
            })
        })
        .collect()
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn every_video_track_shows_in_the_export_and_a_higher_track_covers_a_lower_one() {
    run(async {
        let fixture = Fixture::new();
        write_timeline_key(
            &fixture,
            "videoTracks",
            serde_json::json!({
                "tracks": [{}, {}],
                "clips": clips_json(&[1, 2]),
                "layout": {
                    "placements": [null, { "rect": [0.1, 0.1, 0.6, 0.6] }, { "rect": [0.4, 0.4, 0.9, 0.9] }]
                }
            }),
        );
        let video = decode_video(&export(&fixture, "stacked.mp4").await);
        assert_colour(&video, 0.5, 0.05, 0.95, RED, "main under every track");
        assert_colour(&video, 0.5, 0.2, 0.2, BLUE, "the first video track");
        assert_colour(
            &video,
            0.5,
            0.5,
            0.75,
            GREEN,
            "the second track's left half",
        );
        assert_colour(
            &video,
            0.5,
            0.8,
            0.8,
            MAGENTA,
            "the second track's right half",
        );
        assert_colour(
            &video,
            0.5,
            0.5,
            0.5,
            BLUE,
            "the first track over the second",
        );
    });
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn the_grid_preset_gives_four_pictures_a_quarter_each() {
    run(async {
        let fixture = Fixture::new();
        write_timeline_key(
            &fixture,
            "videoTracks",
            serde_json::json!({
                "tracks": [{}, {}, {}],
                "clips": clips_json(&[1, 2, 1]),
                "layout": { "kind": "grid" }
            }),
        );
        let video = decode_video(&export(&fixture, "grid.mp4").await);
        assert_colour(&video, 0.5, 0.25, 0.25, RED, "main, top left");
        assert_colour(&video, 0.5, 0.75, 0.25, BLUE, "first track, top right");
        assert_colour(&video, 0.5, 0.15, 0.75, GREEN, "second track, bottom left");
        assert_colour(
            &video,
            0.5,
            0.35,
            0.75,
            MAGENTA,
            "second track, bottom left",
        );
        assert_colour(&video, 0.5, 0.75, 0.75, BLUE, "third track, bottom right");
    });
}

pub(crate) fn saved_comparison_track() -> serde_json::Value {
    serde_json::json!({
        "clips": [
            { "recordingSegment": 2, "start": 0.0, "trimStart": 0.0, "trimEnd": 3.0 }
        ],
        "layouts": [
            { "start": 0.8, "end": 1.6, "kind": "wipe", "divider": 35.0, "transitionIn": 0.3, "transitionOut": 0.3 },
            { "start": 1.6, "end": 2.4, "kind": "pictureInPicture", "inset": 40.0, "corner": "bottomLeft", "transitionIn": 0.3, "transitionOut": 0.4 }
        ],
        "framing": {
            "main": { "fit": "fit" },
            "comparison": { "zoom": 1.8, "panX": 0.6, "panY": -0.4 }
        }
    })
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn a_saved_comparison_track_exports_frame_for_frame_like_the_same_video_track() {
    run(async {
        let saved = Fixture::new();
        write_timeline_key(&saved, "comparison", saved_comparison_track());
        let migrated = decode_video(&export(&saved, "saved.mp4").await);

        let written = Fixture::new();
        write_timeline_key(
            &written,
            "videoTracks",
            serde_json::json!({
                "tracks": [{ "framing": { "zoom": 1.8, "panX": 0.6, "panY": -0.4 } }],
                "clips": [{ "recordingSegment": 2, "start": 0.0, "trimStart": 0.0, "trimEnd": 3.0 }],
                "mainFraming": { "fit": "fit" },
                "layout": { "kind": "sideBySide" },
                "layouts": saved_comparison_track()["layouts"].clone()
            }),
        );
        let video_track = decode_video(&export(&written, "video-track.mp4").await);

        assert_eq!(migrated.frames.len(), video_track.frames.len());
        assert!(migrated.frames.len() >= 80);
        for ((time, saved), (_, written)) in migrated.frames.iter().zip(&video_track.frames) {
            assert!(saved == written, "frame at {time:.3}s differs");
        }
        assert_colour(
            &migrated,
            0.4,
            0.75,
            0.5,
            GREEN,
            "the zoomed comparison half",
        );
    });
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn pictures_from_the_same_recording_at_different_times_each_show_their_own_frame() {
    run(async {
        let fixture = Fixture::new();
        fixture.write_config(|config| {
            config.timeline.as_mut().unwrap().segments[0].recording_clip = 1;
        });
        write_timeline_key(
            &fixture,
            "videoTracks",
            serde_json::json!({
                "tracks": [{}, {}],
                "clips": [
                    { "track": 0, "recordingSegment": 1, "start": 0.0, "trimStart": 1.5, "trimEnd": 3.0 },
                    { "track": 1, "recordingSegment": 1, "start": 0.0, "trimStart": 0.2, "trimEnd": 3.0 }
                ],
                "layout": { "kind": "grid" }
            }),
        );
        let video = decode_video(&export(&fixture, "same-recording.mp4").await);
        for time in [0.3, 0.5, 0.7] {
            assert_colour(
                &video,
                time,
                0.25,
                0.25,
                BLUE,
                "main, before the change at 1 s",
            );
            assert_colour(
                &video,
                time,
                0.75,
                0.25,
                YELLOW,
                "first track, 1.5 s further in",
            );
            assert_colour(
                &video,
                time,
                0.25,
                0.75,
                BLUE,
                "second track, 0.2 s further in",
            );
        }
    });
}

fn write_moving_clip(path: &Path, width: u32, height: u32, fps: u32, seconds: u32, shade: u8) {
    let info = VideoInfo {
        pixel_format: Pixel::YUV420P,
        width,
        height,
        time_base: Rational(1, 1_000_000),
        frame_rate: Rational(fps as i32, 1),
    };
    let mut output = ffmpeg::format::output_as(path, "mp4").unwrap();
    let mut encoder = H264Encoder::builder(info)
        .with_encoder_priority_override(&["libx264"])
        .build(&mut output)
        .unwrap();
    output.write_header().unwrap();
    for index in 0..fps * seconds {
        let time = f64::from(index) / f64::from(fps);
        let mut frame = ffmpeg::frame::Video::new(info.pixel_format, width, height);
        for plane in 0..3 {
            let rows = if plane == 0 { height } else { height / 2 } as usize;
            let stride = frame.stride(plane);
            let data = frame.data_mut(plane);
            for row in 0..rows {
                let value = if plane == 0 {
                    ((row as u32 + index * 4) % 220 + 16) as u8
                } else {
                    shade.wrapping_add((row as u32 / 8 + index) as u8 % 32)
                };
                data[row * stride..row * stride + stride].fill(value);
            }
        }
        encoder
            .queue_frame(frame, Duration::from_secs_f64(time), &mut output)
            .unwrap();
    }
    encoder.flush(&mut output).unwrap();
    output.write_trailer().unwrap();
}

#[test]
#[ignore = "measures exporting main and four 1080p60 video tracks; needs a wgpu adapter"]
fn four_1080p60_video_tracks_export_speed() {
    run(async {
        const MEASURE_FPS: u32 = 60;
        const SECONDS: u32 = 4;
        ffmpeg::init().unwrap();
        let fixture = Fixture::new();
        let shades = [40u8, 80, 120, 160, 200];
        let segments: Vec<_> = shades
            .iter()
            .enumerate()
            .map(|(index, shade)| {
                let name = format!("hd{index}.mp4");
                write_moving_clip(
                    &fixture.path().join(&name),
                    1920,
                    1080,
                    MEASURE_FPS,
                    SECONDS,
                    *shade,
                );
                serde_json::json!({ "display": { "path": name, "fps": MEASURE_FPS } })
            })
            .collect();
        std::fs::write(
            fixture.path().join("recording-meta.json"),
            serde_json::to_vec(&serde_json::json!({
                "pretty_name": "Four video tracks",
                "segments": segments,
            }))
            .unwrap(),
        )
        .unwrap();
        let seconds = f64::from(SECONDS);
        for tracks in [0usize, 1, 4] {
            fixture.write_config(|config| {
                config.timeline.as_mut().unwrap().segments[0].end = seconds;
                let mut video = VideoTracks {
                    layout: VideoLayout::preset(if tracks >= 3 {
                        VideoLayoutKind::Grid
                    } else {
                        VideoLayoutKind::SideBySide
                    }),
                    ..Default::default()
                };
                for track in 0..tracks {
                    video.push_track(vec![comparison_clip(track as u32 + 1, 0.0, 0.0, seconds)]);
                }
                config.timeline.as_mut().unwrap().video = video;
            });
            let started = std::time::Instant::now();
            let output = fixture.dir.path().join(format!("speed-{tracks}.mp4"));
            let base = ExporterBase::builder(fixture.path())
                .with_output_path(output)
                .build_for_mp4(Arc::new(AtomicBool::new(false)))
                .await
                .unwrap();
            Mp4ExportSettings {
                fps: MEASURE_FPS,
                resolution_base: XY::new(1920, 1080),
                compression: ExportCompression::Maximum,
                custom_bpp: None,
                force_ffmpeg_decoder: false,
                optimize_filesize: false,
                codec: ExportCodec::H264,
            }
            .export_prepared(base, |_| true)
            .await
            .unwrap();
            let elapsed = started.elapsed().as_secs_f64();
            let frames = f64::from(MEASURE_FPS * SECONDS);
            println!(
                "1080p60 export, main + {tracks} video tracks: {frames} frames in {elapsed:.2} s = {:.1} fps",
                frames / elapsed
            );
        }
    });
}
