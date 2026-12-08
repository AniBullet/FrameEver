use frameever_project::{
    ClipOffsets, ComparisonPanes, ComparisonSource, PanePlan, PlanGeometry, ProjectConfiguration,
    frame_plan,
};

use crate::{
    ComparisonFrame, CompositeVideoFrameUniforms, DecodedSegmentFrames, RecordingSegmentDecoders,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComparisonFetch {
    Playback,
    Initial,
    Still,
    Export { initial: bool },
}

#[derive(Clone, Copy, Debug)]
pub struct ComparisonTarget {
    pub recording_clip: u32,
    pub source_time: f32,
    pub offsets: ClipOffsets,
}

pub fn comparison_target(
    project: &ProjectConfiguration,
    timeline_time: f64,
) -> Option<ComparisonTarget> {
    let source = comparison_source(project, timeline_time)?;
    let offsets = project
        .clips
        .iter()
        .find(|clip| clip.index == source.recording_clip)
        .map(|clip| clip.offsets)
        .unwrap_or_default();
    Some(ComparisonTarget {
        recording_clip: source.recording_clip,
        source_time: source.source_time as f32,
        offsets,
    })
}

pub async fn fetch_comparison(
    target: ComparisonTarget,
    decoders: &RecordingSegmentDecoders,
    how: ComparisonFetch,
) -> Option<ComparisonFrame> {
    let frame = decoders
        .comparison_frame(target.source_time, target.offsets, how)
        .await?;
    Some(ComparisonFrame {
        frame,
        recording_clip: target.recording_clip,
        source_time: target.source_time,
        recording_time: target.source_time + decoders.segment_offset as f32,
        cursor: decoders.comparison_cursor.clone(),
    })
}

pub async fn decode_comparison<'a>(
    project: &ProjectConfiguration,
    timeline_time: f64,
    decoders: impl Fn(u32) -> Option<&'a RecordingSegmentDecoders>,
    how: ComparisonFetch,
) -> Option<ComparisonFrame> {
    let target = comparison_target(project, timeline_time)?;
    let decoders = decoders(target.recording_clip)?;
    fetch_comparison(target, decoders, how).await
}

pub async fn with_comparison<'a>(
    frames: Option<DecodedSegmentFrames>,
    project: &ProjectConfiguration,
    timeline_time: f64,
    decoders: impl Fn(u32) -> Option<&'a RecordingSegmentDecoders>,
    how: ComparisonFetch,
) -> Option<DecodedSegmentFrames> {
    let mut frames = frames?;
    frames.comparison = decode_comparison(project, timeline_time, decoders, how).await;
    Some(frames)
}

const HIDDEN_OPACITY: f32 = 0.002;

pub(crate) struct EngagedComparison {
    pub display: CompositeVideoFrameUniforms,
    pub comparison: Option<CompositeVideoFrameUniforms>,
    pub panes: ComparisonPanes,
}

pub(crate) fn engage(
    project: &ProjectConfiguration,
    time: f64,
    content: [f32; 4],
    display: &CompositeVideoFrameUniforms,
    segment_frames: &DecodedSegmentFrames,
    main_view: [f32; 4],
) -> Option<EngagedComparison> {
    let track = project.timeline.as_ref()?.comparison.as_ref()?;
    let comparison_frame = segment_frames.comparison.as_ref();
    let comparison_size = comparison_frame.map(|frame| {
        [
            frame.frame.width().max(1) as f32,
            frame.frame.height().max(1) as f32,
        ]
    });
    let region = display.crop_bounds;
    let geometry = PlanGeometry {
        content,
        main_aspect: aspect(region),
        comparison_aspect: comparison_size.map_or(16.0 / 9.0, |size| size[0] / size[1]),
        main_view,
    };
    let plan = frame_plan(track, time, &geometry)?;

    let rounding = project.background.rounding.clamp(0.0, 100.0) as f32 / 100.0 * 0.5;
    let main = pane_uniforms(display, &plan.main, region, display.frame_size, rounding);
    let comparison = plan
        .comparison
        .filter(|pane| pane.pane.opacity > HIDDEN_OPACITY)
        .zip(comparison_size)
        .map(|(pane, size)| {
            pane_uniforms(
                display,
                &pane.pane,
                [0.0, 0.0, size[0], size[1]],
                size,
                rounding,
            )
        });
    Some(EngagedComparison {
        display: main,
        comparison,
        panes: plan.panes,
    })
}

pub(crate) fn comparison_source(
    project: &ProjectConfiguration,
    time: f64,
) -> Option<ComparisonSource> {
    project
        .timeline
        .as_ref()?
        .comparison
        .as_ref()?
        .source_at(time)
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
