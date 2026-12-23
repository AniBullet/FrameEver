pub mod audio;
pub mod audio_project;
pub mod compress;
pub mod estimates;
pub mod gif;
pub mod instant_gif;
pub mod loose;
pub mod mov;
pub mod mp4;
pub mod preview;
pub mod range;
pub mod settings;
pub mod tracks;
pub mod versions;
#[cfg(test)]
mod video_tracks_tests;

pub use range::ExportRange;

pub fn copy_to_output(
    source: &std::path::Path,
    output: &std::path::Path,
) -> Result<PathBuf, String> {
    let staged = mp4::TemporaryExportOutput::stage(output)?;
    std::fs::copy(source, &staged).map_err(|error| error.to_string())?;
    staged.publish_or_rename(output)
}

pub fn validate_output_path(path: &std::path::Path) -> Result<(), String> {
    let bytes = path.as_os_str().as_encoded_bytes();
    let local = if let Some(drive) = bytes
        .strip_prefix(b"\\\\?\\")
        .or_else(|| bytes.strip_prefix(b"//?/"))
    {
        drive.len() >= 3
            && drive[0].is_ascii_alphabetic()
            && drive[1] == b':'
            && matches!(drive[2], b'/' | b'\\')
    } else {
        !bytes.is_empty()
            && !(bytes.len() >= 2
                && matches!(bytes[0], b'/' | b'\\')
                && matches!(bytes[1], b'/' | b'\\'))
            && match bytes
                .iter()
                .position(|byte| matches!(byte, b':' | b'/' | b'\\'))
            {
                Some(index) if bytes[index] == b':' => index == 1 && bytes[0].is_ascii_alphabetic(),
                _ => true,
            }
    };
    if local {
        Ok(())
    } else {
        Err("Export output must be a local file path".to_string())
    }
}

use frameever_editor::{ExportAudioPreparation, ExportAudioRenderer, SegmentMedia};
use frameever_project::{
    BackgroundSource, ProjectConfiguration, RecordingMeta, StudioRecordingMeta,
    TimelineConfiguration, TimelineSegment,
};
use frameever_rendering::{ProjectRecordingsMeta, RenderVideoConstants};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(thiserror::Error, Debug)]
pub enum ExportError {
    #[error("FFmpeg: {0}")]
    FFmpeg(String),

    #[error("IO: {0}")]
    IO(#[from] std::io::Error),

    #[error("Rendering: {0}")]
    Rendering(#[from] frameever_rendering::RenderingError),

    #[error("Media/{0}")]
    Media(#[from] frameever_media::MediaError),

    #[error("Join: {0}")]
    Join(#[from] tokio::task::JoinError),

    #[error("Other:{0}")]
    Other(String),

    #[error("Exporting timed out")]
    Timeout(#[from] tokio::time::error::Elapsed),
}

#[derive(thiserror::Error, Debug)]
pub enum ExporterBuildError {
    #[error("Failed to load config: {0}")]
    ConfigLoad(#[source] Box<dyn std::error::Error>),
    #[error("Failed to load meta: {0}")]
    MetaLoad(#[source] Box<dyn std::error::Error>),
    #[error("Recording is not a studio recording")]
    NotStudioRecording,
    #[error("Failed to load recordings meta: {0}")]
    RecordingsMeta(String),
    #[error("Failed to setup renderer: {0}")]
    RendererSetup(#[source] frameever_rendering::RenderingError),
    #[error("Failed to load media: {0}")]
    MediaLoad(String),
    #[error("IO error at path '{0}': {1}")]
    IO(PathBuf, std::io::Error),
    #[error("There is nothing to export: the timeline is empty")]
    NothingToExport,
}

pub struct ExporterBuilder {
    project_path: PathBuf,
    config: Option<ProjectConfiguration>,
    output_path: Option<PathBuf>,
    force_ffmpeg_decoder: bool,
    range: Option<ExportRange>,
    cancel: Option<Arc<AtomicBool>>,
}

impl ExporterBuilder {
    pub fn with_cancellation(mut self, cancel: Arc<AtomicBool>) -> Self {
        self.cancel = Some(cancel);
        self
    }

    pub fn with_range(mut self, range: Option<ExportRange>) -> Self {
        self.range = range;
        self
    }

    pub fn with_config(mut self, config: ProjectConfiguration) -> Self {
        self.config = Some(config);
        self
    }

    pub fn with_output_path(mut self, output_path: PathBuf) -> Self {
        self.output_path = Some(output_path);
        self
    }

    pub fn with_force_ffmpeg_decoder(mut self, force: bool) -> Self {
        self.force_ffmpeg_decoder = force;
        self
    }

    pub async fn build(self) -> Result<ExporterBase, ExporterBuildError> {
        self.build_inner(None, true).await
    }

    pub async fn build_video_only(self) -> Result<ExporterBase, ExporterBuildError> {
        self.build_inner(None, false).await
    }

    pub async fn build_for_mp4(
        self,
        cancellation: Arc<AtomicBool>,
    ) -> Result<Mp4ExporterBase, ExporterBuildError> {
        self.with_cancellation(cancellation.clone())
            .build_inner(Some(cancellation), true)
            .await
            .map(Mp4ExporterBase)
    }

    fn load_project_config(&mut self) -> Result<ProjectConfiguration, ExporterBuildError> {
        let project_config = if let Some(config) = self.config.take() {
            config
        } else {
            ProjectConfiguration::load(&self.project_path)
                .map_err(|error| ExporterBuildError::ConfigLoad(error.into()))?
        };
        Ok(project_config)
    }

    async fn build_inner(
        mut self,
        cancellation: Option<Arc<AtomicBool>>,
        include_audio: bool,
    ) -> Result<ExporterBase, ExporterBuildError> {
        type Error = ExporterBuildError;
        let media_activity = frameever_editor::MediaActivity::begin();

        if frameever_rendering::input_presets::presets_dir().is_none() {
            frameever_rendering::input_presets::use_presets_dir(
                frameever_utils::storage::input_presets_dir(),
            );
        }
        let mut project_config = self.load_project_config()?;

        let recording_meta =
            RecordingMeta::load_for_project(&self.project_path).map_err(Error::MetaLoad)?;
        let studio_meta = recording_meta
            .studio_meta()
            .ok_or(Error::NotStudioRecording)?;

        let recordings = Arc::new(
            ProjectRecordingsMeta::new(&recording_meta.project_path, studio_meta)
                .map_err(Error::RecordingsMeta)?,
        );

        synthesize_default_timeline(&mut project_config, &recordings);
        let display_durations = recordings
            .segments
            .iter()
            .map(|segment| segment.display.duration)
            .collect::<Vec<_>>();
        fill_clip_offsets(
            &mut project_config,
            &recording_meta.project_path,
            studio_meta,
            &display_durations,
        );

        frameever_project::clamp_timeline_to_sources(
            &mut project_config,
            &frameever_project::late_audio_trim_limits(studio_meta, &display_durations),
        );
        frameever_project::synchronize_legacy_keyboard(&recording_meta, &mut project_config);
        frameever_project::synchronize_captions(
            &mut project_config,
            &recordings
                .segments
                .iter()
                .map(|segment| segment.display.duration)
                .collect::<Vec<_>>(),
        );

        let duration = frameever_rendering::get_duration(
            &recordings,
            &recording_meta,
            studio_meta,
            &project_config,
        );
        if duration.is_nan()
            || duration <= 0.0
            || self.range.is_some_and(|range| !range.overlaps(duration))
        {
            return Err(Error::NothingToExport);
        }

        let output_path = self
            .output_path
            .unwrap_or_else(|| recording_meta.output_path());
        let streaming_output = prepare_streaming_output(&output_path, cancellation.is_some());
        let stream_audio = streaming_output.is_some()
            && self.range.is_none()
            && ExportAudioRenderer::eligible(&project_config, studio_meta);

        let render_constants = Arc::new(
            RenderVideoConstants::new(
                &recordings.segments,
                recording_meta.clone(),
                studio_meta.clone(),
            )
            .await
            .map_err(Error::RendererSetup)?,
        );
        if studio_meta.is_audio_only()
            && project_config
                .audio_visuals
                .as_ref()
                .is_some_and(|visuals| visuals.enabled)
        {
            let levels = Box::pin(load_audio_levels(
                recording_meta.clone(),
                studio_meta.clone(),
                cancellation.clone().unwrap_or_default(),
            ))
            .await?;
            render_constants.set_audio_levels(Some(Arc::new(levels)));
        }

        let audio_cancellation = if stream_audio {
            cancellation.map(ExportAudioCancellation::new)
        } else {
            None
        };
        let (segments, streaming_audio) = if let Some(control) = &audio_cancellation {
            let recording = recording_meta.clone();
            let studio = studio_meta.clone();
            let cancellation = control.user.clone();
            let abort = control.stop.clone();
            let preparation = tokio::task::spawn_blocking(move || {
                ExportAudioPreparation::open(&recording, &studio, cancellation, abort)
            });
            let segments = frameever_editor::create_segments_without_audio(
                &recording_meta,
                studio_meta,
                self.force_ffmpeg_decoder,
            )
            .await;
            let (segments, audio) =
                finish_audio_preparation(segments, preparation, &control.stop).await?;
            (segments, Some(audio))
        } else if !include_audio {
            let segments = frameever_editor::create_segments_without_audio(
                &recording_meta,
                studio_meta,
                self.force_ffmpeg_decoder,
            )
            .await
            .map_err(Error::MediaLoad)?;
            (segments, None)
        } else {
            let segments = frameever_editor::create_segments(
                &recording_meta,
                studio_meta,
                self.force_ffmpeg_decoder,
            )
            .await
            .map_err(Error::MediaLoad)?;
            for segment in &segments {
                segment.audio.get().await.map_err(Error::MediaLoad)?;
                segment.system_audio.get().await.map_err(Error::MediaLoad)?;
            }
            (segments, None)
        };

        if reads_recordings_forward(&project_config) {
            for segment in &segments {
                segment.decoders.prefer_sequential_access();
            }
        }

        if let Some(parent) = output_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| ExporterBuildError::IO(parent.to_path_buf(), e))?;
        }

        Ok(ExporterBase {
            output_path,
            studio_meta: studio_meta.clone(),
            recordings,
            render_constants,
            segments,
            recording_meta,
            project_config,
            project_path: self.project_path,
            streaming_audio,
            streaming_output,
            audio_cancellation,
            range: self.range,
            cancel: self.cancel,
            sample_windows: None,
            sample_timing: None,
            _media_activity: media_activity,
        })
    }
}

async fn load_audio_levels(
    recording: RecordingMeta,
    studio: StudioRecordingMeta,
    cancel: Arc<AtomicBool>,
) -> Result<frameever_rendering::AudioLevels, ExporterBuildError> {
    tokio::task::spawn_blocking(move || {
        frameever_editor::compute_audio_levels(&recording, &studio, &cancel)
    })
    .await
    .map_err(|error| ExporterBuildError::MediaLoad(error.to_string()))?
    .map_err(ExporterBuildError::MediaLoad)
}

async fn finish_audio_preparation(
    segments: Result<Vec<SegmentMedia>, String>,
    preparation: tokio::task::JoinHandle<
        Result<ExportAudioPreparation, frameever_editor::ExportAudioError>,
    >,
    abort: &AtomicBool,
) -> Result<(Vec<SegmentMedia>, ExportAudioRenderer), ExporterBuildError> {
    if segments.is_err() {
        abort.store(true, Ordering::Relaxed);
    }
    let preparation = preparation.await;
    let segments = segments.map_err(ExporterBuildError::MediaLoad)?;
    let audio = preparation
        .map_err(|error| ExporterBuildError::MediaLoad(error.to_string()))?
        .map_err(|error| ExporterBuildError::MediaLoad(error.to_string()))?
        .finish(&segments)
        .map_err(|error| ExporterBuildError::MediaLoad(error.to_string()))?;
    Ok((segments, audio))
}

pub fn synthesize_default_timeline(
    project_config: &mut ProjectConfiguration,
    recordings: &ProjectRecordingsMeta,
) {
    if project_config.timeline.is_some() {
        return;
    }
    let segments: Vec<TimelineSegment> = recordings
        .segments
        .iter()
        .enumerate()
        .filter_map(|(i, segment)| {
            let duration = segment.duration();
            (duration > 0.0).then_some(TimelineSegment {
                recording_clip: i as u32,
                start: 0.0,
                end: duration,
                timescale: 1.0,
                name: None,
                speed_audio_mode: None,
                hide_cursor: None,
                voice_eq: None,
                volume: None,
            })
        })
        .collect();
    if !segments.is_empty() {
        project_config.timeline = Some(TimelineConfiguration {
            segments,
            transitions: Vec::new(),
            zoom_segments: Vec::new(),
            scene_segments: Vec::new(),
            style_segments: Vec::new(),
            image_segments: Vec::new(),
            shape_segments: Vec::new(),
            mask_segments: Vec::new(),
            text_segments: Vec::new(),
            caption_segments: Vec::new(),
            keyboard_segments: Vec::new(),
            audio_segments: Vec::new(),
            camera3d_segments: Vec::new(),
            video: Default::default(),
        });
    }
}

/// Whether export requests every recording's frames front to back: each
/// recording's timeline segments advance through its source without
/// overlapping, and no transition renders two timeline segments at once.
fn reads_recordings_forward(project_config: &ProjectConfiguration) -> bool {
    let Some(timeline) = &project_config.timeline else {
        return true;
    };
    if !timeline.transitions.is_empty() {
        return false;
    }
    let mut source_ends = std::collections::HashMap::<u32, f64>::new();
    timeline.segments.iter().all(|segment| {
        let source_end = source_ends
            .entry(segment.recording_clip)
            .or_insert(f64::NEG_INFINITY);
        let forward = segment.start >= *source_end && segment.end >= segment.start;
        *source_end = segment.end;
        forward
    })
}

pub fn make_cursor_only_project(mut project_config: ProjectConfiguration) -> ProjectConfiguration {
    fn clear_background_pixels(background: &mut frameever_project::BackgroundConfiguration) {
        background.source = BackgroundSource::Color {
            value: [0, 0, 0],
            alpha: 0,
        };
        background.blur = 0.0;
        background.shadow = 0.0;
        background.advanced_shadow = None;
        background.border = None;
    }

    clear_background_pixels(&mut project_config.background);
    project_config.captions = None;
    project_config.keyboard = None;
    project_config.input_display = None;

    if let Some(timeline) = project_config.timeline.as_mut() {
        timeline.video = Default::default();
        timeline.mask_segments.clear();
        timeline.image_segments.clear();
        for style in &mut timeline.style_segments {
            if let Some(background) = style.overrides.background.as_mut() {
                clear_background_pixels(background);
            }
        }
        // Fullscreen text segments pause the recording clock (holds), which
        // shapes the frame count and cursor motion. Split titles also move
        // the cursor with the display, so both need invisible placeholders.
        timeline
            .text_segments
            .retain(|text| text.layout != frameever_project::TextLayout::Overlay);
        for text in &mut timeline.text_segments {
            text.content.clear();
        }
        timeline.caption_segments.clear();
        timeline.keyboard_segments.clear();
    }

    project_config
}

fn prepare_streaming_output(
    output: &std::path::Path,
    eligible: bool,
) -> Option<mp4::TemporaryExportOutput> {
    if !eligible || output.extension().and_then(|extension| extension.to_str()) != Some("mp4") {
        return None;
    }
    mp4::TemporaryExportOutput::stage(output).ok()
}

struct ExportAudioCancellation {
    user: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

impl ExportAudioCancellation {
    fn new(user: Arc<AtomicBool>) -> Self {
        Self {
            user,
            stop: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl Drop for ExportAudioCancellation {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

pub struct Mp4ExporterBase(ExporterBase);

impl Mp4ExporterBase {
    pub fn total_frames(&self, fps: u32) -> u32 {
        self.0.total_frames(fps)
    }

    pub fn uses_streaming_audio(&self) -> bool {
        self.0.streaming_audio.is_some()
    }
}

pub struct ExporterBase {
    project_path: PathBuf,
    recording_meta: RecordingMeta,
    project_config: ProjectConfiguration,
    studio_meta: StudioRecordingMeta,
    recordings: Arc<ProjectRecordingsMeta>,
    render_constants: Arc<RenderVideoConstants>,
    segments: Vec<SegmentMedia>,
    output_path: PathBuf,
    streaming_audio: Option<ExportAudioRenderer>,
    streaming_output: Option<mp4::TemporaryExportOutput>,
    audio_cancellation: Option<ExportAudioCancellation>,
    range: Option<ExportRange>,
    cancel: Option<Arc<AtomicBool>>,
    sample_windows: Option<frameever_rendering::FrameWindows>,
    sample_timing: Option<Arc<estimates::SampleTiming>>,
    _media_activity: frameever_editor::MediaActivity,
}

impl ExporterBase {
    pub fn total_frames(&self, fps: u32) -> u32 {
        let timeline_frames = self.timeline_frames(fps);
        self.range.map_or(timeline_frames, |range| {
            range.frame_count(fps, timeline_frames)
        })
    }

    fn require_frames(&self, fps: u32) -> Result<(), String> {
        if self.total_frames(fps) == 0 {
            return Err(ExporterBuildError::NothingToExport.to_string());
        }
        Ok(())
    }

    fn publish(
        &self,
        staged: Arc<mp4::TemporaryExportOutput>,
        output: &std::path::Path,
        encoded_frames: u32,
    ) -> Result<PathBuf, String> {
        if self
            .cancel
            .as_ref()
            .is_some_and(|cancel| cancel.load(Ordering::Relaxed))
        {
            return Err("Export cancelled".to_string());
        }
        if encoded_frames == 0 {
            return Err(
                "Export rendered no frames; the recording may be unplayable. No output written."
                    .to_string(),
            );
        }
        Arc::try_unwrap(staged)
            .map_err(|_| "Export output is still in use".to_string())?
            .publish_or_rename(output)
    }

    fn timeline_frames(&self, fps: u32) -> u32 {
        let duration = frameever_rendering::get_duration(
            &self.recordings,
            &self.recording_meta,
            &self.studio_meta,
            &self.project_config,
        );

        (fps as f64 * duration).ceil() as u32
    }

    fn frame_windows(&self, fps: u32) -> Option<frameever_rendering::FrameWindows> {
        self.sample_windows.clone().or_else(|| {
            self.range.map(|range| {
                frameever_rendering::FrameWindows::new(vec![
                    range.frames(fps, self.timeline_frames(fps)),
                ])
            })
        })
    }

    pub fn builder(project_path: PathBuf) -> ExporterBuilder {
        ExporterBuilder {
            project_path,
            config: None,
            output_path: None,
            force_ffmpeg_decoder: false,
            range: None,
            cancel: None,
        }
    }
}

#[cfg(test)]
mod cursor_only_tests {
    use super::*;
    use frameever_project::TextLayout;

    #[test]
    fn cursor_only_leaves_out_the_input_display() {
        let project = ProjectConfiguration {
            input_display: Some(frameever_project::InputDisplay {
                enabled: true,
                ..Default::default()
            }),
            ..Default::default()
        };

        assert!(make_cursor_only_project(project).input_display.is_none());
    }

    #[test]
    fn cursor_only_leaves_out_the_video_tracks() {
        let project = ProjectConfiguration {
            timeline: Some(
                serde_json::from_value(serde_json::json!({
                    "segments": [], "zoomSegments": [],
                    "comparison": { "clips": [
                        { "recordingSegment": 1, "start": 0.0, "trimStart": 0.0, "trimEnd": 2.0 }
                    ] }
                }))
                .expect("timed configuration"),
            ),
            ..Default::default()
        };

        let cursor_only = make_cursor_only_project(project);
        assert!(cursor_only.timeline.expect("timeline").video.is_empty());
    }

    #[test]
    fn cursor_only_preserves_style_geometry_without_image_or_background_pixels() {
        let project = ProjectConfiguration {
            timeline: Some(serde_json::from_value(serde_json::json!({
            "segments": [], "zoomSegments": [],
            "imageSegments": [{ "start": 1.0, "end": 2.0, "path": "content/images/example.png" }],
            "styleSegments": [{ "start": 1.0, "end": 2.0, "overrides": {
                "background": { "source": { "type": "color", "value": [255, 0, 0], "alpha": 255 },
                    "crop": { "position": { "x": 40, "y": 20 }, "size": { "x": 800, "y": 600 } },
                    "padding": 15.0
                }
            } }]
            })).expect("timed configuration")),
            ..Default::default()
        };
        let cursor_only = make_cursor_only_project(project);
        let timeline = cursor_only.timeline.as_ref().expect("timeline");
        assert!(timeline.image_segments.is_empty());
        let styled = cursor_only.style_at(1.5);
        assert_eq!(styled.background.padding, 15.0);
        assert_eq!(
            styled.background.crop.as_ref().expect("crop").size,
            frameever_project::XY::new(800, 600)
        );
        assert!(matches!(
            styled.background.source,
            BackgroundSource::Color { alpha: 0, .. }
        ));
    }

    #[test]
    fn cursor_only_preserves_layout_and_recording_time_without_title_pixels() {
        for hide_camera in [false, true] {
            let mut project = ProjectConfiguration::default();
            project.camera.hide = hide_camera;
            project.timeline = Some(
                serde_json::from_value(serde_json::json!({
                    "segments": [{ "start": 0.0, "end": 8.0, "timescale": 1.0 }],
                    "zoomSegments": [],
                    "sceneSegments": [{ "start": 1.0, "end": 3.0, "mode": "splitScreen" }],
                    "textSegments": [
                        { "start": 0.0, "end": 1.0, "layout": "overlay" },
                        { "start": 1.0, "end": 2.0, "layout": "fullscreen" },
                        { "start": 2.0, "end": 3.0, "layout": "splitLeft" },
                        { "start": 3.0, "end": 4.0, "layout": "splitRight" }
                    ]
                }))
                .unwrap(),
            );
            let duration = project.timeline.as_ref().unwrap().duration();
            let cursor_only = make_cursor_only_project(project);
            let timeline = cursor_only.timeline.unwrap();
            assert_eq!(cursor_only.camera.hide, hide_camera);
            assert_eq!(timeline.duration(), duration);
            assert_eq!(
                timeline
                    .text_segments
                    .iter()
                    .map(|text| text.layout)
                    .collect::<Vec<_>>(),
                [
                    TextLayout::Fullscreen,
                    TextLayout::SplitLeft,
                    TextLayout::SplitRight
                ],
            );
            assert!(
                timeline
                    .text_segments
                    .iter()
                    .all(|text| text.content.is_empty())
            );
            assert!(matches!(
                timeline.scene_segments[0].mode,
                frameever_project::SceneMode::SplitScreen
            ));
        }
    }
}

#[cfg(test)]
mod cancellation_tests {
    use super::*;

    #[tokio::test(flavor = "current_thread")]
    async fn segment_failure_aborts_and_joins_preparation_before_returning() {
        use std::time::{Duration, Instant};

        let user = Arc::new(AtomicBool::new(false));
        let control = ExportAudioCancellation::new(user.clone());
        let abort = control.stop.clone();
        let completed = Arc::new(AtomicBool::new(false));
        let worker_completed = completed.clone();
        let (started, entered) = tokio::sync::oneshot::channel();
        let preparation = tokio::task::spawn_blocking(move || {
            started.send(()).unwrap();
            let start = Instant::now();
            while !abort.load(Ordering::Relaxed) && start.elapsed() < Duration::from_secs(2) {
                std::thread::yield_now();
            }
            assert!(abort.load(Ordering::Relaxed));
            worker_completed.store(true, Ordering::Release);
            Err(frameever_editor::ExportAudioError::Sink(
                "audio preparation error".into(),
            ))
        });
        entered.await.unwrap();
        let result = finish_audio_preparation(
            Err("segment setup error".into()),
            preparation,
            &control.stop,
        )
        .await;
        assert!(
            matches!(result, Err(ExporterBuildError::MediaLoad(error)) if error == "segment setup error")
        );
        assert!(completed.load(Ordering::Acquire));
        assert!(!user.load(Ordering::Relaxed));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn preparation_error_or_panic_is_returned_after_successful_segment_setup() {
        let abort = AtomicBool::new(false);
        for panic in [false, true] {
            let preparation = tokio::task::spawn_blocking(move || {
                assert!(!panic, "preparation panic");
                Err(frameever_editor::ExportAudioError::Sink(
                    "preparation error".into(),
                ))
            });
            let result = finish_audio_preparation(Ok(Vec::new()), preparation, &abort).await;
            let Err(ExporterBuildError::MediaLoad(error)) = result else {
                panic!("preparation failure was lost");
            };
            assert!(error.contains(if panic {
                "preparation panic"
            } else {
                "preparation error"
            }));
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn dropped_builder_aborts_preparation_without_user_cancellation() {
        use std::time::{Duration, Instant};

        let user = Arc::new(AtomicBool::new(false));
        let worker_user = user.clone();
        let (started, entered) = tokio::sync::oneshot::channel();
        let (finished, observed) = std::sync::mpsc::channel();
        let builder = tokio::spawn(async move {
            let control = ExportAudioCancellation::new(worker_user);
            let abort = control.stop.clone();
            let preparation = tokio::task::spawn_blocking(move || {
                started.send(()).unwrap();
                let start = Instant::now();
                while !abort.load(Ordering::Relaxed) && start.elapsed() < Duration::from_secs(2) {
                    std::thread::yield_now();
                }
                finished.send(abort.load(Ordering::Relaxed)).unwrap();
                Err(frameever_editor::ExportAudioError::Cancelled)
            });
            finish_audio_preparation(Ok(Vec::new()), preparation, &control.stop)
                .await
                .map(|_| ())
                .map_err(|error| error.to_string())
        });
        entered.await.unwrap();
        builder.abort();
        assert!(builder.await.is_err_and(|error| error.is_cancelled()));
        let stopped =
            tokio::task::spawn_blocking(move || observed.recv_timeout(Duration::from_secs(2)))
                .await
                .unwrap()
                .unwrap();
        assert!(stopped);
        assert!(!user.load(Ordering::Relaxed));
        assert_eq!(Arc::strong_count(&user), 1);
    }

    #[test]
    fn unavailable_streaming_destination_falls_back_without_creating_directories() {
        let directory = tempfile::tempdir().unwrap();
        let missing_parent = directory.path().join("missing");
        assert!(prepare_streaming_output(&missing_parent.join("export.mp4"), true).is_none());
        assert!(!missing_parent.exists());
        let existing = directory.path().join("existing.mp4");
        std::fs::write(&existing, b"existing").unwrap();
        let staged = prepare_streaming_output(&existing, true).unwrap();
        assert_ne!(staged.to_path_buf(), existing);
        drop(staged);
        assert_eq!(std::fs::read(existing).unwrap(), b"existing");
    }

    #[test]
    fn new_gif_destinations_are_staged_beside_the_output() {
        let directory = tempfile::tempdir().unwrap();
        let output = directory.path().join("export.gif");
        let staged = mp4::TemporaryExportOutput::stage(&output).unwrap();
        let staged_path = staged.to_path_buf();
        assert_eq!(staged_path.parent(), Some(directory.path()));
        assert_eq!(staged_path.extension(), output.extension());
        assert!(!output.exists());
        staged.publish(&output).unwrap();
        assert!(output.exists());
        assert!(!staged_path.exists());

        assert!(
            mp4::TemporaryExportOutput::stage(&directory.path().join("missing/export.gif"))
                .is_err()
        );
    }

    #[test]
    fn prepared_destination_is_removed_when_preparation_is_dropped() {
        let directory = tempfile::tempdir().unwrap();
        let output = directory.path().join("export.mp4");
        assert!(prepare_streaming_output(&output, false).is_none());
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 0);
        let prepared = prepare_streaming_output(&output, true).unwrap();
        let temporary_path = prepared.to_path_buf();
        assert!(temporary_path.exists());
        assert!(!output.exists());
        drop(prepared);
        assert!(!temporary_path.exists());
        assert!(!output.exists());
    }

    #[test]
    fn pipeline_stop_does_not_change_user_cancellation() {
        let user = Arc::new(AtomicBool::new(false));
        let cancellation = ExportAudioCancellation::new(user.clone());
        let stop = cancellation.stop.clone();
        drop(cancellation);
        assert!(stop.load(Ordering::Relaxed));
        assert!(!user.load(Ordering::Relaxed));
    }

    #[test]
    fn user_cancellation_does_not_change_pipeline_abort() {
        let user = Arc::new(AtomicBool::new(false));
        let cancellation = ExportAudioCancellation::new(user.clone());
        user.store(true, Ordering::Relaxed);
        assert!(cancellation.user.load(Ordering::Relaxed));
        assert!(!cancellation.stop.load(Ordering::Relaxed));
    }
}

#[cfg(test)]
mod forward_read_tests {
    use super::*;

    fn project(timeline: serde_json::Value) -> ProjectConfiguration {
        serde_json::from_value(serde_json::json!({ "timeline": timeline })).unwrap()
    }

    fn segment(clip: u32, start: f64, end: f64) -> serde_json::Value {
        serde_json::json!({ "recordingSegment": clip, "start": start, "end": end, "timescale": 1.0 })
    }

    #[test]
    fn forward_reads_require_advancing_segments_without_transitions() {
        assert!(reads_recordings_forward(&ProjectConfiguration::default()));
        assert!(reads_recordings_forward(&project(serde_json::json!({
            "segments": [segment(0, 0.0, 4.0), segment(0, 4.0, 6.0), segment(1, 0.0, 2.0), segment(0, 9.0, 12.0)],
            "zoomSegments": []
        }))));
        assert!(!reads_recordings_forward(&project(serde_json::json!({
            "segments": [segment(0, 5.0, 8.0), segment(0, 2.0, 4.0)],
            "zoomSegments": []
        }))));
        assert!(!reads_recordings_forward(&project(serde_json::json!({
            "segments": [segment(0, 0.0, 4.0), segment(0, 3.5, 6.0)],
            "zoomSegments": []
        }))));
        assert!(!reads_recordings_forward(&project(serde_json::json!({
            "segments": [segment(0, 0.0, 4.0), segment(1, 0.0, 4.0)],
            "transitions": [{ "segmentIndex": 1, "type": "cross-fade", "duration": 0.5 }],
            "zoomSegments": []
        }))));
    }
}

/// A Studio recording with a camera is saved without clip offsets: the
/// editor fills them in from the tracks' start times (and the devices'
/// calibration) when it first opens the project. An export of a project the
/// editor never opened would otherwise play every audio track from its own
/// start, late against the screen by how much earlier it started.
fn fill_clip_offsets(
    config: &mut ProjectConfiguration,
    project_path: &std::path::Path,
    studio_meta: &StudioRecordingMeta,
    recording_durations: &[f64],
) {
    frameever_project::migrate_late_audio_alignment(config, studio_meta, || {
        recording_durations.to_vec()
    });
    if config.clips.is_empty() {
        config.clips = frameever_editor::initial_clip_configuration(project_path, studio_meta);
    }
}

#[cfg(test)]
mod clip_offset_tests {
    use super::*;
    use frameever_project::{
        AudioMeta, ClipConfiguration, ClipOffsets, Cursors, MultipleSegment, MultipleSegments,
        VideoMeta,
    };

    fn camera_recording() -> StudioRecordingMeta {
        let video = |path: &str, start: f64| VideoMeta {
            path: path.into(),
            fps: 30,
            start_time: Some(start),
            device_id: None,
        };
        let audio = |path: &str, start: f64| AudioMeta {
            path: path.into(),
            start_time: Some(start),
            device_id: None,
            gap_summary: None,
        };
        StudioRecordingMeta::MultipleSegments {
            inner: MultipleSegments {
                segments: vec![MultipleSegment {
                    display: video("display.mp4", 0.2026),
                    camera: Some(video("camera.mp4", 0.0331)),
                    mic: Some(audio("audio-input.ogg", 0.0331)),
                    system_audio: Some(audio("system_audio.ogg", 0.0)),
                    cursor: None,
                    keyboard: None,
                    display_notch: None,
                    cursor_shape_version: None,
                }],
                cursors: Cursors::default(),
                status: None,
                cursor_shape_version: 0,
                audio_only: false,
                blank: false,
            },
        }
    }

    #[test]
    fn a_project_without_clip_offsets_gets_the_editors() {
        let dir = tempfile::tempdir().unwrap();
        let meta = camera_recording();
        let mut config = ProjectConfiguration::default();
        assert!(config.clips.is_empty());
        fill_clip_offsets(&mut config, dir.path(), &meta, &[10.0]);
        let offsets = config.clips[0].offsets;
        assert!((offsets.mic - 0.1695).abs() < 1e-4, "mic {}", offsets.mic);
        assert!(
            (offsets.system_audio - 0.2026).abs() < 1e-4,
            "system {}",
            offsets.system_audio
        );
        assert_eq!(offsets.camera, 0.0);
    }

    #[test]
    fn saved_clip_offsets_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = ProjectConfiguration {
            clips: vec![ClipConfiguration {
                index: 0,
                offsets: ClipOffsets {
                    camera: 0.0,
                    mic: 0.5,
                    system_audio: 0.0,
                },
                offsets_auto_calculated: false,
            }],
            ..Default::default()
        };
        fill_clip_offsets(&mut config, dir.path(), &camera_recording(), &[10.0]);
        assert_eq!(config.clips[0].offsets.mic, 0.5);
    }

    fn late_mic_recording(mic_start: f64) -> StudioRecordingMeta {
        let mut meta = camera_recording();
        let StudioRecordingMeta::MultipleSegments { inner } = &mut meta else {
            unreachable!()
        };
        inner.segments[0].mic.as_mut().unwrap().start_time = Some(mic_start);
        meta
    }

    fn auto_clip(mic: f32, system_audio: f32, auto: bool) -> ProjectConfiguration {
        ProjectConfiguration {
            clips: vec![ClipConfiguration {
                index: 0,
                offsets: ClipOffsets {
                    camera: 0.0,
                    mic,
                    system_audio,
                },
                offsets_auto_calculated: auto,
            }],
            clip_alignment_version: 0,
            ..Default::default()
        }
    }

    #[test]
    fn saved_auto_offsets_of_a_late_mic_are_recomputed() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = auto_clip(0.0, 5.2026, true);
        fill_clip_offsets(
            &mut config,
            dir.path(),
            &late_mic_recording(5.2026),
            &[10.0],
        );
        let offsets = config.clips[0].offsets;
        assert!((offsets.mic - -5.0).abs() < 1e-4, "mic {}", offsets.mic);
        assert!((offsets.system_audio - 0.2026).abs() < 1e-4);
        assert_eq!(offsets.camera, 0.0);
        assert!(config.clips[0].offsets_auto_calculated);
    }

    #[test]
    fn user_offsets_of_a_late_mic_keep_their_sync() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = auto_clip(0.25, 5.2026, false);
        fill_clip_offsets(
            &mut config,
            dir.path(),
            &late_mic_recording(5.2026),
            &[10.0],
        );
        let offsets = config.clips[0].offsets;
        assert!((offsets.mic - -4.75).abs() < 1e-4, "mic {}", offsets.mic);
        assert!((offsets.system_audio - 0.2026).abs() < 1e-4);
        assert!(!config.clips[0].offsets_auto_calculated);
    }

    #[test]
    fn current_projects_are_not_moved_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = auto_clip(-5.0, 0.2026, true);
        config.clip_alignment_version = frameever_project::CLIP_ALIGNMENT_VERSION;
        fill_clip_offsets(
            &mut config,
            dir.path(),
            &late_mic_recording(5.2026),
            &[10.0],
        );
        assert_eq!(config.clips[0].offsets.mic.to_bits(), (-5.0f32).to_bits());
        assert_eq!(
            config.clips[0].offsets.system_audio.to_bits(),
            0.2026f32.to_bits()
        );
    }

    #[test]
    fn saved_auto_offsets_of_a_normal_recording_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = auto_clip(0.123, 0.456, true);
        fill_clip_offsets(&mut config, dir.path(), &camera_recording(), &[10.0]);
        assert_eq!(config.clips[0].offsets.mic.to_bits(), 0.123f32.to_bits());
        assert_eq!(
            config.clips[0].offsets.system_audio.to_bits(),
            0.456f32.to_bits()
        );
    }
}

#[cfg(test)]
mod subtitle_export_tests {
    use super::*;

    fn project(enabled: bool, export: bool) -> ProjectConfiguration {
        serde_json::from_value(serde_json::json!({
            "textSizeVersion": 1,
            "textAnimVersion": 1,
            "captions": {
                "segments": [{"id": "source", "start": 0.0, "end": 2.0, "text": "Keep this caption"}],
                "sourceTimed": true,
                "settings": {"enabled": enabled, "exportWithSubtitles": export, "font": "System Sans-Serif"}
            },
            "timeline": {
                "segments": [{"start": 0.0, "end": 4.0, "timescale": 1.0}],
                "zoomSegments": [],
                "captionSegments": [{"id": "projected", "start": 0.0, "end": 2.0, "text": "Keep this caption"}]
            }
        }))
        .unwrap()
    }

    #[test]
    fn subtitle_export_builder_preserves_caption_visibility_for_disk_and_explicit_configs() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("project-config.json");
        for enabled in [false, true] {
            for export in [false, true] {
                let editor = project(enabled, export);
                let original = serde_json::to_value(&editor).unwrap();
                std::fs::write(&path, serde_json::to_vec(&editor).unwrap()).unwrap();
                let mut disk = ExporterBase::builder(temp.path().to_path_buf());
                let mut explicit =
                    ExporterBase::builder(temp.path().to_path_buf()).with_config(editor);
                for output in [
                    disk.load_project_config().unwrap(),
                    explicit.load_project_config().unwrap(),
                ] {
                    assert_eq!(output.captions.as_ref().unwrap().settings.enabled, enabled);
                    assert_eq!(serde_json::to_value(output).unwrap(), original);
                }
                let persisted: ProjectConfiguration =
                    serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
                assert_eq!(serde_json::to_value(persisted).unwrap(), original);
            }
        }
    }

    #[test]
    fn subtitle_export_includes_legacy_captions_without_an_export_setting() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("project-config.json");
        let mut value = serde_json::to_value(project(true, true)).unwrap();
        assert!(
            value["captions"]["settings"]
                .as_object_mut()
                .unwrap()
                .remove("exportWithSubtitles")
                .is_some()
        );
        std::fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
        let mut builder = ExporterBase::builder(temp.path().to_path_buf());
        let output = builder.load_project_config().unwrap();
        let settings = output.captions.unwrap().settings;
        assert!(settings.enabled);
        assert!(!settings.export_with_subtitles);
    }

    #[test]
    fn an_export_follows_the_saved_enhance_quality_choice() {
        for chosen in [false, true] {
            let temp = tempfile::tempdir().unwrap();
            let saved = ProjectConfiguration {
                enhance_quality: chosen,
                ..Default::default()
            };
            saved.write(temp.path()).unwrap();
            let mut builder = ExporterBase::builder(temp.path().to_path_buf());
            assert_eq!(
                builder.load_project_config().unwrap().enhance_quality,
                chosen
            );
        }
    }

    #[test]
    fn subtitle_export_keeps_missing_captions_missing() {
        let mut builder = ExporterBase::builder(PathBuf::from("unused-project"))
            .with_config(ProjectConfiguration::default());
        assert!(builder.load_project_config().unwrap().captions.is_none());
    }

    #[test]
    fn subtitle_export_never_reintroduces_cursor_only_captions() {
        for export in [false, true] {
            let mut builder = ExporterBase::builder(PathBuf::from("unused-project"))
                .with_config(make_cursor_only_project(project(true, export)));
            let output = builder.load_project_config().unwrap();
            assert!(output.captions.is_none());
            assert!(output.timeline.unwrap().caption_segments.is_empty());
        }
    }
}
