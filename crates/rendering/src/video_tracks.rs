use frameever_project::{
    ClipOffsets, PanePlan, Pictures, PlanGeometry, ProjectConfiguration, VideoSource, VideoTracks,
    frame_plan,
};

use crate::{
    CompositeVideoFrameUniforms, DecodedSegmentFrames, RecordingSegmentDecoders, VideoFrame,
    cursor_interpolation::VideoCursorPlan,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoFetch {
    Playback,
    Initial,
    Still,
    Export { initial: bool },
}

#[derive(Clone, Copy, Debug)]
pub struct VideoTarget {
    pub track: usize,
    pub recording_clip: u32,
    pub source_time: f32,
    pub offsets: ClipOffsets,
}

pub fn video_tracks(project: &ProjectConfiguration) -> Option<&VideoTracks> {
    project
        .timeline
        .as_ref()
        .map(|timeline| &timeline.video)
        .filter(|video| video.is_engaged())
}

pub fn video_targets(project: &ProjectConfiguration, timeline_time: f64) -> Vec<VideoTarget> {
    let Some(video) = video_tracks(project) else {
        return Vec::new();
    };
    video
        .sources_at(timeline_time)
        .map(|source| target_for(project, source))
        .collect()
}

fn target_for(project: &ProjectConfiguration, source: VideoSource) -> VideoTarget {
    let offsets = project
        .clips
        .iter()
        .find(|clip| clip.index == source.recording_clip)
        .map(|clip| clip.offsets)
        .unwrap_or_default();
    VideoTarget {
        track: source.track,
        recording_clip: source.recording_clip,
        source_time: source.source_time as f32,
        offsets,
    }
}

pub async fn fetch_video(
    target: VideoTarget,
    decoders: &RecordingSegmentDecoders,
    how: VideoFetch,
) -> Option<VideoFrame> {
    let frame = decoders
        .video_track_frame(target.source_time, target.offsets, how)
        .await?;
    Some(VideoFrame {
        track: target.track,
        frame,
        recording_clip: target.recording_clip,
        source_time: target.source_time,
        recording_time: target.source_time + decoders.segment_offset as f32,
        cursor: decoders.video_cursor.clone(),
    })
}

pub async fn decode_videos<'a>(
    project: &ProjectConfiguration,
    timeline_time: f64,
    decoders: impl Fn(u32) -> Option<&'a RecordingSegmentDecoders>,
    how: VideoFetch,
) -> Vec<VideoFrame> {
    let fetches = video_targets(project, timeline_time)
        .into_iter()
        .filter_map(|target| {
            decoders(target.recording_clip).map(|decoders| fetch_video(target, decoders, how))
        });
    futures::future::join_all(fetches)
        .await
        .into_iter()
        .flatten()
        .collect()
}

pub async fn with_videos<'a>(
    frames: Option<DecodedSegmentFrames>,
    project: &ProjectConfiguration,
    timeline_time: f64,
    decoders: impl Fn(u32) -> Option<&'a RecordingSegmentDecoders>,
    how: VideoFetch,
) -> Option<DecodedSegmentFrames> {
    let mut frames = frames?;
    frames.videos = decode_videos(project, timeline_time, decoders, how).await;
    Some(frames)
}

const HIDDEN_OPACITY: f32 = 0.002;

#[derive(Clone, Debug)]
pub(crate) struct VideoUniforms {
    pub track: usize,
    pub display: CompositeVideoFrameUniforms,
    pub cursor: Option<VideoCursorPlan>,
}

pub(crate) struct EngagedVideo {
    pub display: CompositeVideoFrameUniforms,
    pub tracks: Vec<VideoUniforms>,
    pub pictures: Pictures,
}

pub(crate) fn engage(
    project: &ProjectConfiguration,
    time: f64,
    content: [f32; 4],
    display: &CompositeVideoFrameUniforms,
    segment_frames: &DecodedSegmentFrames,
    main_view: [f32; 4],
    fps: u32,
) -> Option<EngagedVideo> {
    let video = video_tracks(project)?;
    let frame_of = |track: usize| {
        segment_frames
            .videos
            .iter()
            .find(|frame| frame.track == track)
    };
    let size_of = |frame: &VideoFrame| {
        [
            frame.frame.width().max(1) as f32,
            frame.frame.height().max(1) as f32,
        ]
    };
    let region = display.crop_bounds;
    let geometry = PlanGeometry {
        content,
        main_aspect: aspect(region),
        track_aspects: (0..video.tracks.len())
            .map(|track| {
                frame_of(track)
                    .map(size_of)
                    .map_or(16.0 / 9.0, |size| size[0] / size[1])
            })
            .collect(),
        main_view,
    };
    let plan = frame_plan(video, time, &geometry)?;

    let rounding = project.background.rounding.clamp(0.0, 100.0) as f32 / 100.0 * 0.5;
    let main = pane_uniforms(display, &plan.main, region, display.frame_size, rounding);
    let tracks = plan
        .drawing_order()
        .filter(|pane| pane.pane.opacity > HIDDEN_OPACITY)
        .filter_map(|pane| {
            let frame = frame_of(pane.source.track)?;
            let size = size_of(frame);
            let cursor = (!project.cursor.hide)
                .then(|| {
                    frame
                        .cursor
                        .as_ref()?
                        .plan(project, time, frame.recording_time, fps)
                })
                .flatten();
            Some(VideoUniforms {
                track: pane.source.track,
                display: pane_uniforms(
                    display,
                    &pane.pane,
                    [0.0, 0.0, size[0], size[1]],
                    size,
                    rounding,
                ),
                cursor,
            })
        })
        .collect();
    Some(EngagedVideo {
        display: main,
        tracks,
        pictures: plan.pictures,
    })
}

pub(crate) fn is_engaged(project: &ProjectConfiguration) -> bool {
    video_tracks(project).is_some()
}

fn aspect(bounds: [f32; 4]) -> f32 {
    (bounds[2] - bounds[0]).max(f32::EPSILON) / (bounds[3] - bounds[1]).max(f32::EPSILON)
}

fn pane_uniforms(
    template: &CompositeVideoFrameUniforms,
    pane: &PanePlan,
    region: [f32; 4],
    frame_size: [f32; 2],
    rounding: f32,
) -> CompositeVideoFrameUniforms {
    let region_width = region[2] - region[0];
    let region_height = region[3] - region[1];
    let crop = [
        region[0] + pane.crop[0] * region_width,
        region[1] + pane.crop[1] * region_height,
        region[0] + pane.crop[2] * region_width,
        region[1] + pane.crop[3] * region_height,
    ];
    let size = [
        pane.bounds[2] - pane.bounds[0],
        pane.bounds[3] - pane.bounds[1],
    ];
    CompositeVideoFrameUniforms {
        crop_bounds: crop,
        target_bounds: pane.bounds,
        frame_size,
        target_size: size,
        rounding_px: rounding * size[0].min(size[1]),
        opacity: template.opacity * pane.opacity,
        motion_blur_vector: [0.0; 2],
        motion_blur_zoom_center: [0.5, 0.5],
        motion_blur_params: [0.0; 4],
        motion_blur_kernel: 0.0,
        corner_radii: pane.corners,
        enhance_region: [0.0; 4],
        enhance_params: [0.0; 4],
        ..*template
    }
}
