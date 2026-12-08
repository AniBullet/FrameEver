use std::sync::Arc;
use std::time::Instant;

use frameever_project::{BackgroundSource, CursorEvents, ProjectConfiguration, RecordingMeta, XY};
use tokio::sync::mpsc;

use crate::{
    AsyncVideoDecoderHandle, DecodedFrame, DecodedSegmentFrames, FrameRenderer, ProjectUniforms,
    RecordingSegmentDecoders, RenderOptions, RenderSegment, RenderVideoConstants, RendererLayers,
    ZoomTransformTimeline, decoder, project_recordings::ProjectRecordingsMeta,
    render_video_to_channel,
};

const FPS: u32 = 30;
const FRAMES: u32 = 90;
const SOURCE: XY<u32> = XY { x: 1600, y: 900 };
const OUTPUT: XY<u32> = XY { x: 1280, y: 720 };
const PREVIEW_FRAMES: [u32; 6] = [0, 20, 36, 45, 54, 80];

fn source_frame(frame: u32) -> Vec<u8> {
    let mut rgba = Vec::with_capacity((SOURCE.x * SOURCE.y * 4) as usize);
    for y in 0..SOURCE.y {
        for x in 0..SOURCE.x {
            let scrolled = y + frame * 3;
            let ink = (x / 3 + scrolled / 5) % 4 == 0 || (x * 7 + scrolled * 3) % 11 < 2;
            let v: u8 = if ink { 30 } else { 230 };
            rgba.extend_from_slice(&[v, v.wrapping_add((x % 40) as u8), 255 - v / 2, 255]);
        }
    }
    rgba
}

fn scripted_screen() -> AsyncVideoDecoderHandle {
    let (sender, receiver) = std::sync::mpsc::channel::<decoder::VideoDecoderMessage>();
    std::thread::spawn(move || {
        while let Ok(decoder::VideoDecoderMessage::GetFrame(time, _, reply)) = receiver.recv() {
            let frame = (time * FPS as f32).round() as u32;
            let _ = reply.send(DecodedFrame::new(source_frame(frame), SOURCE.x, SOURCE.y));
        }
    });
    AsyncVideoDecoderHandle::for_test(sender, SOURCE.x, SOURCE.y).with_test_fps(FPS)
}

fn project() -> ProjectConfiguration {
    let mut project = still_project();
    project.timeline = Some(
        serde_json::from_value(serde_json::json!({
            "segments": [{
                "recordingSegment": 0,
                "timescale": 1.0,
                "start": 0.0,
                "end": FRAMES as f64 / FPS as f64
            }],
            "zoomSegments": [{
                "start": 1.2,
                "end": 1.8,
                "amount": 1.8,
                "mode": { "manual": { "x": 0.3, "y": 0.6 } }
            }]
        }))
        .expect("timeline"),
    );
    project
}

fn still_project() -> ProjectConfiguration {
    let mut project = ProjectConfiguration::default();
    project.background.source = BackgroundSource::Gradient {
        from: [31, 54, 190],
        to: [237, 116, 194],
        angle: 45,
        noise_intensity: None,
        noise_scale: None,
        animated: None,
        animation_speed: None,
    };
    project.background.padding = 10.0;
    project.background.rounding = 12.0;
    project.background.shadow = 40.0;
    project.timeline = Some(
        serde_json::from_value(serde_json::json!({
            "segments": [{
                "recordingSegment": 0,
                "timescale": 1.0,
                "start": 0.0,
                "end": FRAMES as f64 / FPS as f64
            }],
            "zoomSegments": []
        }))
        .expect("timeline"),
    );
    project
}

async fn constants() -> RenderVideoConstants {
    let recording_meta: RecordingMeta = serde_json::from_value(serde_json::json!({
        "pretty_name": "composite-measurements",
        "display": { "path": "display.mp4", "fps": FPS },
        "camera": null,
        "audio": null,
        "cursor": null
    }))
    .expect("recording metadata");
    let meta = recording_meta
        .studio_meta()
        .expect("studio metadata")
        .clone();
    RenderVideoConstants::new_with_options(
        RenderOptions {
            screen_size: SOURCE,
            camera_size: None,
            preserve_screen_alpha: false,
        },
        recording_meta,
        meta,
    )
    .await
    .expect("graphics device")
}

fn unpadded(frame: &crate::RenderedFrame) -> Vec<u8> {
    frame
        .data
        .chunks_exact(frame.padded_bytes_per_row as usize)
        .take(frame.height as usize)
        .flat_map(|row| row[..frame.width as usize * 4].iter().copied())
        .collect()
}

async fn export_frames(
    constants: &RenderVideoConstants,
    project: ProjectConfiguration,
) -> (Vec<u8>, f64) {
    let started = Instant::now();
    let segments = vec![RenderSegment {
        cursor: Arc::new(CursorEvents::default()),
        hover_changes_ms: Arc::default(),
        keyboard: Arc::new(Default::default()),
        decoders: RecordingSegmentDecoders {
            screen: scripted_screen(),
            display_placeholder: false,
            camera: None,
            source_video: None,
            segment_offset: 0.0,
            transition_readers: None,
            comparison_cursor: None,
        },
        render_display: true,
    }];
    let recordings = ProjectRecordingsMeta { segments: vec![] };
    let (sender, mut receiver) = mpsc::channel(8);
    let render = render_video_to_channel(
        constants,
        &project,
        sender,
        &constants.recording_meta,
        &constants.meta,
        segments,
        FPS,
        OUTPUT,
        &recordings,
        None,
    );
    let collect = async {
        let mut frames = Vec::new();
        let mut first_frame_ms = 0.0;
        while let Some((frame, _)) = receiver.recv().await {
            if frames.is_empty() {
                first_frame_ms = started.elapsed().as_secs_f64() * 1e3;
            }
            frames.push((frame.frame_number, unpadded(&frame)));
        }
        (frames, first_frame_ms)
    };
    let (result, (mut frames, first_frame_ms)) = tokio::join!(render, collect);
    result.expect("export");
    frames.sort_by_key(|(number, _)| *number);
    assert_eq!(frames.len(), FRAMES as usize);
    let pixels = frames.into_iter().flat_map(|(_, data)| data).collect();
    (pixels, first_frame_ms)
}

fn editor_layers(constants: &RenderVideoConstants) -> RendererLayers {
    RendererLayers::new_for_editor(
        &constants.device,
        &constants.queue,
        constants.is_software_adapter,
        &constants._adapter.get_info(),
    )
}

async fn preview_frames(constants: &RenderVideoConstants) -> (Vec<u8>, f64, f64) {
    let project = project();
    let cursor = CursorEvents::default();
    let duration = FRAMES as f64 / FPS as f64;
    let mut zoom = ZoomTransformTimeline::from_project(&project, &cursor, duration, SOURCE);
    zoom.ensure_precomputed_until(duration as f32);
    let started = Instant::now();
    let mut layers = editor_layers(constants);
    let layers_ms = started.elapsed().as_secs_f64() * 1e3;
    let mut renderer = FrameRenderer::new(constants);
    let mut first_frame_ms = 0.0;
    let mut pixels = Vec::new();
    for frame in PREVIEW_FRAMES {
        let time = frame as f32 / FPS as f32;
        let frames = DecodedSegmentFrames {
            screen_size: SOURCE,
            screen_frame: Some(DecodedFrame::new(source_frame(frame), SOURCE.x, SOURCE.y)),
            camera_frame: None,
            segment_time: time,
            recording_time: time,
            segment_has_camera: false,
            display_placeholder: false,
            comparison: None,
        };
        let uniforms = ProjectUniforms::new(
            constants, &project, frame, FPS, OUTPUT, &cursor, &frames, duration, &zoom,
        );
        let rendered = renderer
            .render_immediate(frames, uniforms, &cursor, true, &mut layers)
            .await
            .expect("preview frame");
        if first_frame_ms == 0.0 {
            first_frame_ms = started.elapsed().as_secs_f64() * 1e3;
        }
        pixels.extend(unpadded(&rendered));
    }
    (pixels, layers_ms, first_frame_ms)
}

#[test]
#[ignore = "measurement; requires a graphics adapter"]
fn composite_frames_and_editor_start() {
    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("runtime")
                .block_on(async {
                    let constants = constants().await;
                    let (preview, layers_ms, first_frame_ms) = preview_frames(&constants).await;
                    let export_started = Instant::now();
                    let (export, export_first_ms) =
                        export_frames(&self::constants().await, project()).await;
                    let export_ms = export_started.elapsed().as_secs_f64() * 1e3;
                    let still_started = Instant::now();
                    let (still, still_first_ms) =
                        export_frames(&self::constants().await, still_project()).await;
                    let still_ms = still_started.elapsed().as_secs_f64() * 1e3;
                    println!(
                        "adapter {:?} software {}: editor layers {layers_ms:.1} ms, first preview frame {first_frame_ms:.1} ms, zoomed export first frame {export_first_ms:.0} ms all {FRAMES} {export_ms:.0} ms, still export first frame {still_first_ms:.0} ms all {still_ms:.0} ms",
                        constants.adapter_name, constants.is_software_adapter
                    );
                    if let Some(directory) = std::env::var_os("FRAMEEVER_COMPOSITE_FRAMES_OUT") {
                        let directory = std::path::PathBuf::from(directory);
                        std::fs::create_dir_all(&directory).expect("output folder");
                        std::fs::write(directory.join("preview.rgba"), &preview).expect("preview");
                        std::fs::write(directory.join("export.rgba"), &export).expect("export");
                        std::fs::write(directory.join("still.rgba"), &still).expect("still");
                    }
                })
        })
        .expect("measurement thread")
        .join()
        .expect("measurement");
}

const PAIR_SOURCE: XY<u32> = XY { x: 1920, y: 1080 };
const PAIR_FPS: u32 = 60;
const PAIR_FRAMES: u32 = 180;
const PAIR_WARMUP: u32 = 20;

fn pair_frame(shift: u32) -> DecodedFrame {
    let mut rgba = Vec::with_capacity((PAIR_SOURCE.x * PAIR_SOURCE.y * 4) as usize);
    for y in 0..PAIR_SOURCE.y {
        for x in 0..PAIR_SOURCE.x {
            let v = ((x + shift) / 4 + y / 3) as u8;
            rgba.extend_from_slice(&[v, v.wrapping_mul(3), 255 - v, 255]);
        }
    }
    DecodedFrame::new(rgba, PAIR_SOURCE.x, PAIR_SOURCE.y)
}

fn pair_project(compared: bool) -> ProjectConfiguration {
    let mut project = still_project();
    let seconds = PAIR_FRAMES as f64 / PAIR_FPS as f64;
    let mut timeline: frameever_project::TimelineConfiguration =
        serde_json::from_value(serde_json::json!({
            "segments": [{
                "recordingSegment": 0,
                "timescale": 1.0,
                "start": 0.0,
                "end": seconds
            }],
            "zoomSegments": []
        }))
        .expect("timeline");
    if compared {
        timeline.comparison = Some(frameever_project::ComparisonTrack {
            clips: vec![frameever_project::ComparisonClip {
                recording_clip: 1,
                start: 0.0,
                trim_start: 0.0,
                trim_end: seconds,
                name: None,
                muted: false,
                volume: 1.0,
            }],
            ..Default::default()
        });
    }
    project.timeline = Some(timeline);
    project
}

async fn pair_milliseconds(constants: &RenderVideoConstants, compared: bool) -> Vec<f64> {
    let project = pair_project(compared);
    let cursor = CursorEvents::default();
    let duration = PAIR_FRAMES as f64 / PAIR_FPS as f64;
    let mut zoom = ZoomTransformTimeline::from_project(&project, &cursor, duration, PAIR_SOURCE);
    zoom.ensure_precomputed_until(duration as f32);
    let mut layers = editor_layers(constants);
    let mut renderer = FrameRenderer::new(constants);
    let main = pair_frame(0);
    let other = pair_frame(240);
    let mut milliseconds = Vec::new();
    for frame in 0..PAIR_FRAMES {
        let time = frame as f32 / PAIR_FPS as f32;
        let started = Instant::now();
        let frames = DecodedSegmentFrames {
            screen_size: PAIR_SOURCE,
            screen_frame: Some(main.clone()),
            camera_frame: None,
            segment_time: time,
            recording_time: time,
            segment_has_camera: false,
            display_placeholder: false,
            comparison: compared.then(|| crate::ComparisonFrame {
                frame: other.clone(),
                recording_clip: 1,
                source_time: time,
                recording_time: time,
                cursor: None,
            }),
        };
        let uniforms = ProjectUniforms::new(
            constants,
            &project,
            frame,
            PAIR_FPS,
            PAIR_SOURCE,
            &cursor,
            &frames,
            duration,
            &zoom,
        );
        renderer
            .render_immediate(frames, uniforms, &cursor, true, &mut layers)
            .await
            .expect("pair frame");
        if frame >= PAIR_WARMUP {
            milliseconds.push(started.elapsed().as_secs_f64() * 1e3);
        }
    }
    milliseconds
}

fn summarize(milliseconds: &mut [f64]) -> (f64, f64, f64) {
    milliseconds.sort_by(f64::total_cmp);
    let mean = milliseconds.iter().sum::<f64>() / milliseconds.len() as f64;
    let p95 = milliseconds[(milliseconds.len() as f64 * 0.95) as usize - 1];
    (mean, p95, *milliseconds.last().expect("frames"))
}

#[test]
#[ignore = "measurement; requires a graphics adapter"]
fn comparison_pair_at_1080p60() {
    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("runtime")
                .block_on(async {
                    let constants = constants().await;
                    let mut single = pair_milliseconds(&constants, false).await;
                    let mut pair = pair_milliseconds(&constants, true).await;
                    let single = summarize(&mut single);
                    let pair = summarize(&mut pair);
                    println!(
                        "adapter {:?} software {}: 1080p one clip mean {:.2} ms p95 {:.2} ms max {:.2} ms; pair mean {:.2} ms p95 {:.2} ms max {:.2} ms; budget {:.2} ms",
                        constants.adapter_name,
                        constants.is_software_adapter,
                        single.0,
                        single.1,
                        single.2,
                        pair.0,
                        pair.1,
                        pair.2,
                        1e3 / PAIR_FPS as f64
                    );
                })
        })
        .expect("measurement thread")
        .join()
        .expect("measurement");
}
