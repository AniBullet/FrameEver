//! The screenshot editor window -- `screenshot_editor.rs` +
//! `routes/screenshot-editor/` in the Tauri app, natively.
//!
//! The Tauri editor styles a still PNG through the same GPU renderer the
//! video editor uses: one `DecodedFrame`, `preserve_screen_alpha: true`, no
//! camera, re-rendered whenever `ProjectConfiguration` changes and pushed to
//! the webview over a websocket (`screenshot_editor.rs:316-476` over there).
//! Here the loop is the same -- `FrameRenderer::render_immediate` on a
//! `tokio::sync::watch` of config revisions -- and the frame skips the
//! websocket: it is un-padded by the pump, kept once as tight RGBA (which is
//! what the Phase 2 mask overlay resamples) and once BGRA-swapped for gpui's
//! atlas.
//!
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use frameever_project::{
    BackgroundSource, BorderConfiguration, CornerStyle, ProjectConfiguration, RecordingMeta,
    RecordingMetaInner, ShadowConfiguration, StudioRecordingMeta,
};
use frameever_rendering::{
    DecodedFrame, DecodedSegmentFrames, FrameRenderer, ProjectUniforms, RenderOptions,
    RenderVideoConstants, RenderedFrame, RendererLayers, ZoomTransformTimeline,
};
use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, Entity, FontWeight, Hsla,
    InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement as _, Pixels, Point, Render, RenderImage,
    StatefulInteractiveElement as _, Styled, StyledImage as _, Window, WindowHandle, canvas, div,
    img, linear_color_stop, linear_gradient, prelude::FluentBuilder as _, px, svg,
};

use crate::editor_chrome;
use crate::editor_edits::ProjectHistory;
use crate::editor_sidebar::{
    self, BACKGROUND_COLORS, BACKGROUND_IMAGE_EXTENSIONS, BACKGROUND_THEMES, DEFAULT_GRADIENT_FROM,
    DEFAULT_GRADIENT_TO, GRADIENT_PRESETS, color_to_hsla, hex_to_rgb,
};
use crate::i18n::{n, t, tr};
use crate::screenshot_annotations::{self as annotations, AnnotationState, Tool};
use crate::screenshot_layout::InspectorPage;
use crate::theme::Theme;
use crate::ui;

/// `ShowCapWindow::ScreenshotEditor`: 1240x800, min 800x600, resizable.
pub const SCREENSHOT_EDITOR_WIDTH: f32 = 1240.;
pub const SCREENSHOT_EDITOR_HEIGHT: f32 = 800.;
pub const SCREENSHOT_EDITOR_MIN_WIDTH: f32 = 800.;
pub const SCREENSHOT_EDITOR_MIN_HEIGHT: f32 = 600.;

/// `MAX_DIMENSION` (`screenshot_editor.rs:38` over there).
const MAX_DIMENSION: u32 = 16_384;

/// `saveConfig`'s debounce (`context.tsx:427-438`) -- 1000ms, not the video
/// editor's 250.
const SAVE_DEBOUNCE: Duration = Duration::from_millis(1000);

/// `Preview.tsx:52`.
const PREVIEW_PADDING: f32 = 20.;
const TOOLBAR_HEIGHT: f32 = 40.;
const STATUS_BAR_HEIGHT: f32 = 36.;
/// `clampZoom` (`Preview.tsx:193`).
const MIN_ZOOM: f32 = 0.1;
const MAX_ZOOM: f32 = 3.;
/// `DEFAULT_BACKGROUND_SHADOW` (`BackgroundSettingsPopover.tsx:29`).
const DEFAULT_BACKGROUND_SHADOW: f32 = 73.6;
/// `solid-toast`'s default duration.
const TOAST_DURATION: Duration = Duration::from_millis(3500);

struct LoadedScreenshot {
    config: ProjectConfiguration,
    image_size: (u32, u32),
    config_tx: tokio::sync::watch::Sender<ConfigUpdate>,
    export_tx: tokio::sync::mpsc::Sender<ExportRequest>,
}
/// The checkerboard tile: 24 cells of 10px, so it repeats seamlessly.
const CHECKER_TILE: u32 = 240;
const CHECKER_CELL: u32 = 10;

pub fn resolve_bundle(path: &Path) -> Option<PathBuf> {
    let is_bundle = |path: &Path| {
        path.extension()
            .is_some_and(|ext| ext == frameever_utils::brand::PROJECT_EXTENSION)
    };
    if is_bundle(path) {
        return Some(path.to_path_buf());
    }
    let parent = path.parent()?;
    is_bundle(parent).then(|| parent.to_path_buf())
}

// ---------------------------------------------------------------------------
// Source loading
// ---------------------------------------------------------------------------

/// Everything the window and the renderer need off disk.
pub struct LoadedSource {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub pretty_name: String,
    pub config: ProjectConfiguration,
    pub meta: RecordingMeta,
    pub studio_meta: StudioRecordingMeta,
}

/// The bundle's source PNG: `original.png`, or the first PNG the directory
/// scan finds -- `create_standalone_instance`'s resolution. Shared with the
/// crop dialog, whose cropper draws this exact file.
pub(crate) fn bundle_image_path(bundle: &Path) -> Option<PathBuf> {
    let original = bundle.join("original.png");
    if original.exists() {
        return Some(original);
    }
    std::fs::read_dir(bundle).ok().and_then(|dir| {
        dir.flatten()
            .find(|entry| entry.path().extension().and_then(|ext| ext.to_str()) == Some("png"))
            .map(|entry| entry.path())
    })
}

/// Read `original.png` (or the first PNG in the bundle), the recording meta
/// and the project config -- the disk half of `create_standalone_instance`.
pub fn load_source(bundle: &Path) -> Result<LoadedSource, String> {
    let image_path = bundle_image_path(bundle)
        .ok_or_else(|| t!("No PNG found in {path}", path = bundle.display()))?;

    let image =
        image::open(&image_path).map_err(|e| t!("Failed to open image: {error}", error = e))?;
    let (width, height) = (image.width(), image.height());
    if width > MAX_DIMENSION || height > MAX_DIMENSION {
        return Err(t!(
            "Image dimensions exceed maximum: {width}x{height}",
            width = width,
            height = height
        ));
    }

    let meta = RecordingMeta::load_for_project(bundle)
        .map_err(|e| t!("Failed to load screenshot meta: {error}", error = e))?;
    let studio_meta = match &meta.inner {
        RecordingMetaInner::Studio(inner) => (**inner).clone(),
        RecordingMetaInner::Instant(_) => {
            return Err(t!("Not a screenshot bundle").to_string());
        }
    };
    let config = ProjectConfiguration::load(bundle).unwrap_or_default();

    Ok(LoadedSource {
        rgba: image.to_rgba8().into_raw(),
        width,
        height,
        pretty_name: meta.pretty_name.clone(),
        config,
        meta,
        studio_meta,
    })
}

// ---------------------------------------------------------------------------
// The still renderer
// ---------------------------------------------------------------------------

/// One config revision for the render loop. The revision rides along so a
/// frame can be matched back to the edit that produced it.
#[derive(Clone)]
pub struct ConfigUpdate {
    pub revision: u64,
    pub config: ProjectConfiguration,
}

/// A one-off render on the loop's GPU device -- `render_screenshot_png` in
/// the Tauri app, which rebuilds the whole device per export because it is a
/// stateless command; here the loop already owns one. The reply is the raw
/// styled frame; the annotation composite (`crate::screenshot_export`) runs on
/// the caller's background executor, the way the webview's canvas pass runs
/// outside the Tauri command.
pub enum ExportRequest {
    Render {
        config: ProjectConfiguration,
        reply: tokio::sync::oneshot::Sender<Result<crate::screenshot_export::RawFrame, String>>,
    },
}

/// The render loop, on the tokio runtime: build the GPU constants, then
/// re-render the still whenever the config changes and serve export requests
/// on the same device. Ends when the window goes away (both senders drop).
pub async fn run_still_renderer(
    source: LoadedSource,
    mut config_rx: tokio::sync::watch::Receiver<ConfigUpdate>,
    mut export_rx: tokio::sync::mpsc::Receiver<ExportRequest>,
    frame_tx: flume::Sender<(RenderedFrame, u64)>,
    setup_tx: flume::Sender<Result<(), String>>,
) {
    let original = Arc::new(source.rgba);
    let original_size = (source.width, source.height);
    let mut update = config_rx.borrow_and_update().clone();
    let mut setup_tx = Some(setup_tx);
    let mut waiting: Option<ExportRequest> = None;

    'source: loop {
        let cuts = match &waiting {
            Some(ExportRequest::Render { config, .. }) => config.image_cuts.clone(),
            None => update.config.image_cuts.clone(),
        };
        let (rgba, (width, height)) =
            crate::screenshot_cut::cut_source(&original, original_size, &cuts);
        let options = RenderOptions {
            screen_size: frameever_project::XY::new(width, height),
            camera_size: None,
            preserve_screen_alpha: true,
        };

        let constants = match match crate::app_windows::shared_wgpu_device().await {
            Some(shared) => Ok(RenderVideoConstants::from_shared_device(
                shared,
                options,
                source.studio_meta.clone(),
                source.meta.clone(),
                Arc::new(frameever_rendering::BackgroundTextureCache::default()),
            )),
            None => {
                RenderVideoConstants::new_with_options(
                    options,
                    source.meta.clone(),
                    source.studio_meta.clone(),
                )
                .await
            }
        } {
            Ok(constants) => constants,
            Err(error) => {
                let message = t!("The GPU renderer failed to start: {error}", error = error);
                match setup_tx.take() {
                    Some(setup_tx) => {
                        let _ = setup_tx.send(Err(message));
                    }
                    None => tracing::error!("{message}"),
                }
                return;
            }
        };
        if let Some(setup_tx) = setup_tx.take() {
            let _ = setup_tx.send(Ok(()));
        }

        let decoded = DecodedFrame::new_with_arc(rgba, width, height);

        let mut frame_renderer = FrameRenderer::new(&constants);
        let mut layers = RendererLayers::new_with_options(
            &constants.device,
            &constants.queue,
            constants.is_software_adapter,
        );

        if let Some(ExportRequest::Render { config, reply }) = waiting.take() {
            let result = render_export_rgba(
                &constants,
                &mut frame_renderer,
                &mut layers,
                &decoded,
                &config,
            )
            .await;
            let _ = reply.send(result);
        }

        let mut dirty = true;
        loop {
            if dirty {
                dirty = false;
                update = config_rx.borrow_and_update().clone();
                if update.config.image_cuts != cuts {
                    continue 'source;
                }
                match render_still(
                    &constants,
                    &mut frame_renderer,
                    &mut layers,
                    &decoded,
                    &update.config,
                    None,
                )
                .await
                {
                    Ok(frame) => {
                        if frame_tx.send_async((frame, update.revision)).await.is_err() {
                            return;
                        }
                    }
                    Err(error) => tracing::error!("screenshot render failed: {error}"),
                }
            }

            tokio::select! {
                changed = config_rx.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    dirty = true;
                }
                request = export_rx.recv() => {
                    let Some(ExportRequest::Render { config, reply }) = request else {
                        return;
                    };
                    if config.image_cuts != cuts {
                        waiting = Some(ExportRequest::Render { config, reply });
                        continue 'source;
                    }
                    let result = render_export_rgba(
                        &constants,
                        &mut frame_renderer,
                        &mut layers,
                        &decoded,
                        &config,
                    )
                    .await;
                    let _ = reply.send(result);
                }
            }
        }
    }
}

pub(crate) async fn export_saved(bundle: PathBuf, output: PathBuf) -> Result<(), String> {
    let source = tokio::task::spawn_blocking({
        let bundle = bundle.clone();
        move || load_source(&bundle)
    })
    .await
    .map_err(|error| error.to_string())??;
    let config = source.config.clone();
    let (config_tx, config_rx) = tokio::sync::watch::channel(ConfigUpdate {
        revision: 0,
        config: config.clone(),
    });
    let (export_tx, export_rx) = tokio::sync::mpsc::channel(1);
    let (frame_tx, _frame_rx) = flume::bounded(1);
    let (setup_tx, setup_rx) = flume::bounded(1);
    let (reply, rendered) = tokio::sync::oneshot::channel();
    let renderer = tokio::spawn(run_still_renderer(
        source, config_rx, export_rx, frame_tx, setup_tx,
    ));
    let raw = async {
        setup_rx
            .recv_async()
            .await
            .map_err(|error| error.to_string())??;
        export_tx
            .send(ExportRequest::Render {
                config: config.clone(),
                reply,
            })
            .await
            .map_err(|error| error.to_string())?;
        rendered.await.map_err(|error| error.to_string())?
    }
    .await;
    drop((config_tx, export_tx));
    if renderer.await.is_err() {
        tracing::warn!("the screenshot renderer ended early");
    }
    let raw = raw?;
    tokio::task::spawn_blocking(move || {
        let images = crate::screenshot_images::export_images(&bundle, &config);
        let out = crate::screenshot_export::composite_with_images(&raw, &config, &images);
        let bytes = crate::screenshot_export::encode_for_save(&out)?;
        std::fs::write(&output, bytes).map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

/// One `render_immediate` of the still -- the body of the Tauri loop
/// (`screenshot_editor.rs:385-430` over there): frame 0 at 30fps, empty
/// cursor events, a zoom timeline precomputed to one frame. The preview
/// renders at the config's base size; an export passes the upscaled
/// `resolution_base`.
async fn render_still(
    constants: &RenderVideoConstants,
    frame_renderer: &mut FrameRenderer<'_>,
    layers: &mut RendererLayers,
    source: &DecodedFrame,
    config: &ProjectConfiguration,
    resolution_base: Option<frameever_project::XY<u32>>,
) -> Result<RenderedFrame, String> {
    let segment_frames = DecodedSegmentFrames {
        screen_size: frameever_project::XY::new(source.width(), source.height()),
        screen_frame: Some(source.clone()),
        camera_frame: None,
        segment_time: 0.0,
        recording_time: 0.0,
        segment_has_camera: false,
        display_placeholder: false,
        videos: Vec::new(),
    };

    let resolution_base = resolution_base.unwrap_or_else(|| {
        let (base_w, base_h) = ProjectUniforms::get_base_size(&constants.options, config);
        frameever_project::XY::new(base_w, base_h)
    });
    let cursor_events = frameever_project::CursorEvents::default();
    let mut zoom_timeline = ZoomTransformTimeline::from_project(
        config,
        &cursor_events,
        0.0,
        constants.options.screen_size,
    );
    zoom_timeline.ensure_precomputed_until(1.0 / 30.0);

    let uniforms = ProjectUniforms::new(
        constants,
        config,
        0,
        30,
        resolution_base,
        &cursor_events,
        &segment_frames,
        0.0,
        &zoom_timeline,
    );

    frame_renderer
        .render_immediate(segment_frames, uniforms, &cursor_events, true, layers)
        .await
        .map_err(|e| e.to_string())
}

/// The export render -- `render_screenshot_png`'s upscale + unpad
/// (`screenshot_editor.rs:1618-1742` over there): scale the output so a crop
/// is not downsampled, align the dimensions the way the exporter does, and
/// strip the wgpu row padding into tight straight-alpha RGBA. The preview's
/// own dimensions for the same config ride along, because that is the space
/// the annotations live in and the compositor's scale denominator.
async fn render_export_rgba(
    constants: &RenderVideoConstants,
    frame_renderer: &mut FrameRenderer<'_>,
    layers: &mut RendererLayers,
    source: &DecodedFrame,
    config: &ProjectConfiguration,
) -> Result<crate::screenshot_export::RawFrame, String> {
    let (base_width, base_height) = ProjectUniforms::get_base_size(&constants.options, config);
    let display_size = ProjectUniforms::display_size(
        &constants.options,
        config,
        frameever_project::XY::new(base_width, base_height),
    )
    .coord;
    let crop = ProjectUniforms::get_crop(&constants.options, config);
    let export_scale = f64::max(
        f64::max(
            crop.size.x as f64 / f64::max(display_size.x, 1.0),
            crop.size.y as f64 / f64::max(display_size.y, 1.0),
        ),
        1.0,
    );

    let resolution_base = frameever_project::XY::new(
        (((base_width as f64 * export_scale).ceil() as u32) + 3) & !3,
        (((base_height as f64 * export_scale).ceil() as u32) + 1) & !1,
    );
    if resolution_base.x > MAX_DIMENSION || resolution_base.y > MAX_DIMENSION {
        return Err(t!(
            "Export dimensions exceed maximum: {width}x{height}",
            width = resolution_base.x,
            height = resolution_base.y
        ));
    }

    let frame = render_still(
        constants,
        frame_renderer,
        layers,
        source,
        config,
        Some(resolution_base),
    )
    .await?;

    let row_bytes = frame.width as usize * 4;
    let padded = frame.padded_bytes_per_row as usize;
    if padded < row_bytes || frame.data.len() < padded * frame.height as usize {
        return Err(t!(
            "Invalid export buffer: {bytes} bytes, stride {stride} for {width}x{height}",
            bytes = frame.data.len(),
            stride = padded,
            width = frame.width,
            height = frame.height
        ));
    }
    let rgba = frameever_gpui_kernels::frame::unpad_rows(
        &frame.data,
        row_bytes,
        padded,
        frame.height as usize,
    )
    .ok_or_else(|| t!("Invalid export buffer rows").to_string())?;

    // What the preview renders this config at: `get_base_size`, then the
    // uniforms' own alignment -- `get_output_size` at scale 1. That is what
    // `latestFrame()`'s width/height would be after `waitForSyncedPreview`,
    // and the compositor's `canvas.width / frame.width` denominator.
    let preview = ProjectUniforms::get_output_size(
        &constants.options,
        config,
        frameever_project::XY::new(base_width, base_height),
    );

    Ok(crate::screenshot_export::RawFrame {
        rgba,
        width: frame.width,
        height: frame.height,
        base_width: preview.0,
        base_height: preview.1,
    })
}

/// The Phase 1/2 export shape -- the styled frame straight to PNG, no
/// annotation composite. Nothing in the shipping window calls it any more
/// (every destination composites first), but the seam stays callable for
/// probes that want the renderer's own output, hence the allow.
#[allow(dead_code)]
async fn render_export_png(
    constants: &RenderVideoConstants,
    frame_renderer: &mut FrameRenderer<'_>,
    layers: &mut RendererLayers,
    source: &DecodedFrame,
    config: &ProjectConfiguration,
) -> Result<Vec<u8>, String> {
    let raw = render_export_rgba(constants, frame_renderer, layers, source, config).await?;
    crate::screenshot_export::encode_rgba_png(&raw.rgba, raw.width, raw.height)
}

// ---------------------------------------------------------------------------
// The window
// ---------------------------------------------------------------------------

/// The debounced `project-config.json` write -- the same shape the video
/// editor's `PendingProjectSave` has, kept separate because that one lives on
/// `EditorWindow` and this window has no reason to share its cell.
#[derive(Default)]
pub struct PendingConfigSave {
    path: Option<PathBuf>,
    config: Option<ProjectConfiguration>,
}

impl PendingConfigSave {
    /// Drop a scheduled write without performing it -- the delete path, where
    /// the bundle the write would land in is already gone.
    pub fn discard(&mut self) {
        self.config = None;
    }

    pub fn flush(&mut self) {
        let (Some(path), Some(config)) = (self.path.as_ref(), self.config.as_ref()) else {
            return;
        };
        if crate::screenshot_cut::uses_current_format(config)
            && let Err(error) = frameever_utils::storage::stamp_format_version(path)
        {
            tracing::error!(path = %path.display(), "failed to stamp the project format: {error}");
        }
        match config.write(path) {
            Ok(()) => {
                tracing::debug!(path = %path.display(), "screenshot config written");
                self.config = None;
            }
            Err(error) => {
                tracing::error!(path = %path.display(), "failed to persist screenshot config: {error}")
            }
        }
    }
}

/// The background popover's source tabs, in `BACKGROUND_SOURCES_LIST` order
/// (`BackgroundSettingsPopover.tsx:48-53`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum BgTab {
    Wallpaper,
    Image,
    Color,
    Gradient,
}

impl BgTab {
    const ALL: [(Self, &'static str); 4] = [
        (Self::Wallpaper, n!("Wallpaper")),
        (Self::Image, n!("Image")),
        (Self::Color, n!("Color")),
        (Self::Gradient, n!("Gradient")),
    ];

    fn for_source(source: &BackgroundSource) -> Self {
        match source {
            BackgroundSource::Color { .. } => Self::Color,
            BackgroundSource::Gradient { .. } | BackgroundSource::AnimatedGradient { .. } => {
                Self::Gradient
            }
            BackgroundSource::Wallpaper { .. } => Self::Wallpaper,
            BackgroundSource::Image { .. } => Self::Image,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum InspectorGroup {
    Source,
    Blur,
    Layout,
    Shadow,
    Border,
}

impl InspectorGroup {
    const ALL: [Self; 5] = [
        Self::Source,
        Self::Blur,
        Self::Layout,
        Self::Shadow,
        Self::Border,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Source => n!("Source"),
            Self::Blur => n!("Blur"),
            Self::Layout => n!("Layout"),
            Self::Shadow => n!("Shadow"),
            Self::Border => n!("Border"),
        }
    }
}

/// Every element whose painted rect a popover or menu is positioned against.
/// gpui has no `getBoundingClientRect`; each one writes its prepaint bounds
/// into a shared cell, the way `ui::Slider` does with its track.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Anchor {
    Aspect,
    CornerStyle,
}

impl Anchor {
    const ALL: [Anchor; 2] = [Anchor::Aspect, Anchor::CornerStyle];
}

/// The three `KSelect` / `KDropdownMenu` popups on the chrome.
#[derive(Clone, Copy, PartialEq, Eq)]
enum MenuKind {
    Aspect,
    CornerStyle,
}

/// The screenshot editor's border fallback -- `BorderPopover.tsx:42-45`,
/// black at 50%, not `BorderConfiguration::default()`'s white at 80%.
const BORDER_FALLBACK: BorderConfiguration = BorderConfiguration {
    enabled: false,
    width: 5.0,
    color: [0, 0, 0],
    opacity: 50.0,
};

/// `{ size: 50, opacity: 18, blur: 50 }` -- what `ShadowPopover.tsx:41-45`
/// seeds the advanced block with, and what its three sliders read through when
/// the block is absent.
const ADVANCED_SHADOW_FALLBACK: ShadowConfiguration = ShadowConfiguration {
    size: 50.,
    opacity: 18.,
    blur: 50.,
};

/// Every slider in the chrome, with the popovers' exact ranges.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum StyleSlider {
    Blur,
    Padding,
    Rounding,
    Shadow,
    ShadowSize,
    ShadowOpacity,
    ShadowBlur,
    BorderWidth,
    BorderOpacity,
    /// The preview's zoom HUD. Window state only -- it never touches the
    /// project, so `apply` is never called for it.
    Zoom,
}

impl StyleSlider {
    const ALL: [StyleSlider; 10] = [
        StyleSlider::Blur,
        StyleSlider::Padding,
        StyleSlider::Rounding,
        StyleSlider::Shadow,
        StyleSlider::ShadowSize,
        StyleSlider::ShadowOpacity,
        StyleSlider::ShadowBlur,
        StyleSlider::BorderWidth,
        StyleSlider::BorderOpacity,
        StyleSlider::Zoom,
    ];

    /// `(min, max, step)` -- `BackgroundSettingsPopover` blur,
    /// `PaddingPopover`, `RoundingPopover`, `ShadowPopover` + `ShadowSettings`,
    /// `BorderPopover`, and `Preview.tsx`'s HUD.
    fn range(self) -> (f32, f32, f32) {
        match self {
            Self::Padding | Self::Rounding | Self::Shadow => (0., 100., 1.),
            Self::Blur | Self::ShadowSize | Self::ShadowOpacity | Self::ShadowBlur => {
                (0., 100., 0.1)
            }
            Self::BorderWidth => (1., 20., 0.1),
            Self::BorderOpacity => (0., 100., 0.1),
            Self::Zoom => (MIN_ZOOM, MAX_ZOOM, 0.1),
        }
    }

    fn value(self, project: &ProjectConfiguration) -> f32 {
        let background = &project.background;
        let advanced = background
            .advanced_shadow
            .as_ref()
            .unwrap_or(&ADVANCED_SHADOW_FALLBACK);
        match self {
            Self::Blur => background.blur as f32,
            Self::Padding => background.padding as f32,
            Self::Rounding => background.rounding as f32,
            Self::Shadow => background.shadow,
            Self::ShadowSize => advanced.size,
            Self::ShadowOpacity => advanced.opacity,
            Self::ShadowBlur => advanced.blur,
            Self::BorderWidth => background
                .border
                .as_ref()
                .map_or(BORDER_FALLBACK.width, |border| border.width),
            Self::BorderOpacity => background
                .border
                .as_ref()
                .map_or(BORDER_FALLBACK.opacity, |border| border.opacity),
            // Never read: the HUD reads `self.zoom` directly.
            Self::Zoom => 1.,
        }
    }

    fn apply(self, project: &mut ProjectConfiguration, value: f32) -> bool {
        let background = &mut project.background;
        match self {
            Self::Blur => {
                if background.blur == value as f64 {
                    return false;
                }
                background.blur = value as f64;
            }
            Self::Padding => {
                if background.padding == value as f64 {
                    return false;
                }
                // `handlePaddingChange` (`PaddingPopover.tsx:25-46`): padding
                // over an invisible background would render as nothing, so the
                // first non-zero value also lights the background up.
                if value > 0. && has_no_visible_background(&background.source) {
                    background.source = BackgroundSource::Color {
                        value: [255, 255, 255],
                        alpha: 255,
                    };
                }
                background.padding = value as f64;
            }
            Self::Rounding => {
                if background.rounding == value as f64 {
                    return false;
                }
                background.rounding = value as f64;
            }
            Self::Shadow => {
                if background.shadow == value {
                    return false;
                }
                background.shadow = value;
                // `ShadowPopover.tsx:37-48` seeds the advanced block in the
                // same batch, so the first drag off zero has something to
                // shape the shadow with.
                if value > 0. && background.advanced_shadow.is_none() {
                    background.advanced_shadow = Some(ADVANCED_SHADOW_FALLBACK);
                }
            }
            Self::ShadowSize | Self::ShadowOpacity | Self::ShadowBlur => {
                let shadow = background
                    .advanced_shadow
                    .get_or_insert(ADVANCED_SHADOW_FALLBACK);
                let field = match self {
                    Self::ShadowSize => &mut shadow.size,
                    Self::ShadowOpacity => &mut shadow.opacity,
                    _ => &mut shadow.blur,
                };
                if *field == value {
                    return false;
                }
                *field = value;
            }
            Self::BorderWidth => {
                let border = background.border.get_or_insert(BorderConfiguration {
                    enabled: true,
                    ..BORDER_FALLBACK
                });
                if border.width == value {
                    return false;
                }
                border.width = value;
            }
            Self::BorderOpacity => {
                let border = background.border.get_or_insert(BorderConfiguration {
                    enabled: true,
                    ..BORDER_FALLBACK
                });
                if border.opacity == value {
                    return false;
                }
                border.opacity = value;
            }
            Self::Zoom => return false,
        }
        true
    }
}

/// `hasNoVisibleBackground` (`context.tsx:30-42`) -- also what the export
/// compositor's white fill and transparency scan key off
/// (`screenshotExport.ts:15-27`).
pub(crate) fn has_no_visible_background(source: &BackgroundSource) -> bool {
    match source {
        BackgroundSource::Color { alpha, .. } => *alpha == 0,
        BackgroundSource::Wallpaper { path } | BackgroundSource::Image { path } => path.is_none(),
        BackgroundSource::Gradient { .. } | BackgroundSource::AnimatedGradient { .. } => false,
    }
}

/// The four `RgbInput`s the popovers carry (`ColorPicker.tsx:27-103`).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum HexTarget {
    BackgroundColor,
    GradientFrom,
    GradientTo,
    BorderColor,
}

impl HexTarget {
    const ALL: [HexTarget; 4] = [
        HexTarget::BackgroundColor,
        HexTarget::GradientFrom,
        HexTarget::GradientTo,
        HexTarget::BorderColor,
    ];

    fn id(self) -> &'static str {
        match self {
            Self::BackgroundColor => "screenshot-hex-background",
            Self::GradientFrom => "screenshot-hex-gradient-from",
            Self::GradientTo => "screenshot-hex-gradient-to",
            Self::BorderColor => "screenshot-hex-border",
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
enum ExportDestination {
    Clipboard,
    File,
    /// `FRAMEEVER_GPUI_AUTO_SCREENSHOT_EXPORT=<path>`: the harness destination --
    /// the same GPU export, written straight to the path (a save panel
    /// cannot be driven without Accessibility).
    Harness(PathBuf),
}

/// `exportStatus` (`useScreenshotExport.ts`), which is what the Share button's
/// tooltip reads. Copy and Save walk Rendering -> Encoding.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ExportStatus {
    Idle,
    Rendering,
    Encoding,
}

/// One `solid-toast` bubble. `Loading` is the share flow's
/// (`useScreenshotExport.ts:153-239` posts one and updates it in place);
/// copy and save go straight to a success bubble.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ToastKind {
    Loading,
    Success,
    Error,
}

struct Toast {
    id: u64,
    kind: ToastKind,
    message: String,
}

/// A live pan drag on the preview (`Preview.tsx:402-442`).
#[derive(Clone, Copy)]
struct PanDrag {
    start: Point<Pixels>,
    origin: (f32, f32),
    button: MouseButton,
}

/// The measured geometry `Preview.tsx` derives from the container's bounds.
/// Recomputed each frame from last frame's prepaint, which is the same
/// one-frame lag `createElementBounds` has on a resize.
#[derive(Clone, Copy)]
struct PreviewGeometry {
    /// The letterboxed viewport, centred in the area.
    size: (f32, f32),
    fit_scale: f32,
    scaled: (f32, f32),
    content: (f32, f32),
}

/// `handleWheel`'s pan arm (`Preview.tsx:317-320`), in gpui's sign convention.
/// The webview's `deltaY` is AppKit's `scrollingDeltaY` negated, so the
/// source's `pan - delta` is `pan + delta` here: an AppKit-positive delta --
/// fingers sweeping down/right on a natural-scroll trackpad -- carries the
/// content down/right with them.
fn wheel_pan(pan: (f32, f32), delta: (f32, f32)) -> (f32, f32) {
    (pan.0 + delta.0, pan.1 + delta.1)
}

/// The ctrl+wheel arm's zoom step (`Preview.tsx:303-315`), sign-flipped for
/// the same reason: wheel-up is DOM-negative but AppKit-positive, and either
/// way it zooms in. The 8px floor keeps a gentle tick moving, and 0.005 is
/// the source's `zoomStep`.
fn ctrl_wheel_zoom_step(delta_y: f32) -> f32 {
    delta_y.signum() * delta_y.abs().max(8.) * 0.005
}

type BoundsCell = Rc<Cell<Option<Bounds<Pixels>>>>;

pub struct ScreenshotEditorWindow {
    pub(crate) theme: Theme,
    pub(crate) bundle: PathBuf,
    pretty_name: String,
    error: Option<String>,
    /// The live config, published to the render loop on every edit.
    pub(crate) project: ProjectConfiguration,
    /// `projectHistory` (`context.tsx:549-659`), reusing the video editor's.
    pub(crate) history: ProjectHistory,
    revision: u64,
    render_gate: RenderInputGate,
    config_tx: Option<tokio::sync::watch::Sender<ConfigUpdate>>,
    export_tx: Option<tokio::sync::mpsc::Sender<ExportRequest>>,
    /// One export at a time: the copy/save buttons grey out while the GPU
    /// renders.
    exporting: bool,
    export_status: ExportStatus,
    /// The latest GPU frame, already BGRA in gpui's atlas format.
    pub(crate) frame: Option<Arc<RenderImage>>,
    pub(crate) mask_frame_revision: u64,
    pub(crate) frame_size: (f32, f32),
    /// `originalImageSize` -- the source PNG's dimensions, which the crop
    /// button gates on and the frame-space transform needs.
    pub(crate) image_size: Option<(u32, u32)>,
    original_size: Option<(u32, u32)>,
    /// `prevState` in the resize effect (`context.tsx:465-472`).
    previous_transform: Option<((f32, f32), annotations::ImageTransform)>,
    /// `isRenderReady`: the skeleton stands in until the first frame lands.
    ready: bool,
    pending_save: Rc<RefCell<PendingConfigSave>>,
    save_task: Option<gpui::Task<()>>,
    renderer: Option<gpui::Task<()>>,

    // -- Chrome state --------------------------------------------------------
    pub(crate) tool: Tool,
    pub(crate) selected_annotation: Option<String>,
    /// Everything the annotation engine keeps ([`crate::screenshot_annotations`]).
    pub(crate) annotation_state: AnnotationState,
    inspector_page: InspectorPage,
    groups: HashMap<InspectorGroup, ui::CollapsibleState>,
    /// The crop dialog ([`crate::screenshot_crop`]). `None` means closed.
    pub(crate) crop: Option<crate::screenshot_crop::ScreenshotCropDialog>,
    menu: Option<(MenuKind, ui::MenuState)>,
    anchors: HashMap<Anchor, BoundsCell>,
    bg_tab: BgTab,
    wallpaper_theme: usize,
    wallpapers: HashMap<&'static str, Arc<RenderImage>>,
    wallpaper_task: Option<gpui::Task<()>>,
    /// The Image tab's `h-48` preview, decoded off-thread and keyed by path.
    bg_image: Option<(String, Arc<RenderImage>)>,
    bg_image_task: Option<gpui::Task<()>>,
    shadow_advanced: ui::CollapsibleState,
    border_body: ui::CollapsibleState,
    hex_inputs: HashMap<HexTarget, Entity<ui::TextInputState>>,
    pub(crate) text_subscriptions: Vec<gpui::Subscription>,
    slider_tracks: HashMap<StyleSlider, ui::SliderTrack>,
    active_slider: Option<StyleSlider>,

    // -- Preview state -------------------------------------------------------
    zoom: f32,
    pan: (f32, f32),
    preview_area: BoundsCell,
    viewport: BoundsCell,
    panning: Option<PanDrag>,
    /// The one cached checkerboard tile the preview paints under everything.
    checker: Option<Arc<RenderImage>>,

    toasts: Vec<Toast>,
    palette: crate::command_palette::view::Slot,
    next_toast: u64,
    toast_tasks: HashMap<u64, gpui::Task<()>>,
    pub(crate) focus: gpui::FocusHandle,
}

impl ScreenshotEditorWindow {
    pub(crate) fn export_in_flight(&self) -> bool {
        self.exporting
    }

    pub fn new(bundle: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        crate::theme::bind_window(window, cx);
        let close_bundle = bundle.clone();
        window.on_window_should_close(cx, move |_window, cx| {
            let bundle = close_bundle.clone();
            cx.defer(move |cx| crate::app_windows::screenshot_editor_closed(&bundle, cx));
            true
        });

        let pretty_name = bundle
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("Screenshot")
            .to_string();

        let mut this = Self {
            theme: Theme::for_window(window, cx, false),
            bundle,
            pretty_name,
            error: None,
            project: ProjectConfiguration::default(),
            history: ProjectHistory::new(ProjectConfiguration::default()),
            revision: 0,
            render_gate: RenderInputGate::default(),
            config_tx: None,
            export_tx: None,
            exporting: false,
            export_status: ExportStatus::Idle,
            frame: None,
            mask_frame_revision: 0,
            frame_size: (1., 1.),
            image_size: None,
            original_size: None,
            previous_transform: None,
            ready: false,
            pending_save: Rc::new(RefCell::new(PendingConfigSave::default())),
            save_task: None,
            renderer: None,

            tool: Tool::Select,
            selected_annotation: None,
            annotation_state: AnnotationState::default(),
            inspector_page: crate::store::load().screenshot_inspector_page,
            groups: InspectorGroup::ALL
                .into_iter()
                .map(|group| (group, ui::CollapsibleState::new(true)))
                .collect(),
            crop: None,
            menu: None,
            anchors: Anchor::ALL
                .into_iter()
                .map(|anchor| (anchor, BoundsCell::default()))
                .collect(),
            bg_tab: BgTab::Color,
            wallpaper_theme: 0,
            wallpapers: HashMap::new(),
            wallpaper_task: None,
            bg_image: None,
            bg_image_task: None,
            shadow_advanced: ui::CollapsibleState::new(false),
            border_body: ui::CollapsibleState::new(false),
            hex_inputs: HashMap::new(),
            text_subscriptions: Vec::new(),
            slider_tracks: StyleSlider::ALL
                .into_iter()
                .map(|slider| (slider, ui::SliderTrack::default()))
                .collect(),
            active_slider: None,

            zoom: 1.,
            pan: (0., 0.),
            preview_area: BoundsCell::default(),
            viewport: BoundsCell::default(),
            panning: None,
            checker: Some(checkerboard_tile()),

            toasts: Vec::new(),
            next_toast: 0,
            toast_tasks: HashMap::new(),
            focus: cx.focus_handle(),
            palette: Default::default(),
        };

        for target in HexTarget::ALL {
            let input = cx.new(|cx| ui::TextInputState::single_line(window, cx));
            let subscription = cx.subscribe_in(
                &input,
                window,
                move |this: &mut Self, _input, event: &ui::TextInputEvent, window, cx| {
                    this.on_hex_event(target, event, window, cx);
                },
            );
            this.text_subscriptions.push(subscription);
            this.hex_inputs.insert(target, input);
        }
        this.init_annotation_inputs(window, cx);
        cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active()
                && let Some(dialog) = this.crop.as_mut()
                && dialog.state.keys.release()
            {
                cx.notify();
            }
        })
        .detach();
        window.focus(&this.focus, cx);

        this
    }

    pub fn set_error(&mut self, message: String, cx: &mut Context<Self>) {
        self.error = Some(message);
        self.ready = true;
        cx.notify();
    }

    fn set_loaded(
        &mut self,
        pretty_name: String,
        loaded: LoadedScreenshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let LoadedScreenshot {
            config,
            image_size,
            config_tx,
            export_tx,
        } = loaded;
        self.pretty_name = pretty_name;
        self.bg_tab = BgTab::for_source(&config.background.source);
        self.border_body
            .set_open(config.background.border.as_ref().is_some_and(|b| b.enabled));
        self.history = ProjectHistory::new(config.clone());
        self.project = config;
        self.render_gate = RenderInputGate::published(&mut self.project);
        self.original_size = Some(image_size);
        self.image_size = Some(crate::screenshot_cut::cut_size(
            image_size,
            &self.project.image_cuts,
        ));
        self.config_tx = Some(config_tx);
        self.export_tx = Some(export_tx);
        self.pending_save.borrow_mut().path = Some(self.bundle.clone());
        if self.bg_tab == BgTab::Wallpaper {
            self.ensure_wallpapers(cx);
        }
        self.ensure_background_image(window, cx);
        self.ensure_annotation_images(window, cx);
        if let Ok(dest) = std::env::var("FRAMEEVER_GPUI_AUTO_SCREENSHOT_EXPORT")
            && !dest.trim().is_empty()
        {
            self.export_image(ExportDestination::Harness(PathBuf::from(dest)), window, cx);
        }
        // `FRAMEEVER_GPUI_AUTO_SCREENSHOT_CROP=1`: open the crop dialog once the
        // image size is known -- the same reason as `FRAMEEVER_GPUI_AUTO_CROP` on
        // the video editor: unprivileged synthetic clicks are dropped, and the
        // dialog has to be up before a real drag inside it can be posted.
        if std::env::var("FRAMEEVER_GPUI_AUTO_SCREENSHOT_CROP").is_ok_and(|value| value == "1") {
            self.open_crop_dialog(window, cx);
        }
        cx.notify();
    }

    pub fn frame_arrived(
        &mut self,
        image: Arc<RenderImage>,
        size: (u32, u32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = (size.0.max(1) as f32, size.1.max(1) as f32);
        self.rescale_annotations_for(next);
        self.frame_size = next;
        self.mask_frame_revision = self
            .mask_frame_revision
            .checked_add(1)
            .expect("frame revision");
        self.ready = true;
        if let Some(previous) = self.frame.replace(image) {
            let _ = window.drop_image(previous);
        }
        // The content rect moves with the frame, so every mask is re-clipped
        // into it (`AnnotationLayer.tsx:88-141`) before the overlays resample.
        if self.clamp_masks() {
            self.publish();
            self.schedule_save(window, cx);
        }
        self.refresh_mask_overlays(window, cx);
        cx.notify();
    }

    pub(crate) fn prepare_for_deletion(&mut self) -> Option<gpui::Task<()>> {
        self.pending_save.borrow_mut().discard();
        self.save_task = None;
        self.config_tx = None;
        self.export_tx = None;
        self.renderer.take()
    }

    pub fn pending_save(&self) -> Rc<RefCell<PendingConfigSave>> {
        self.pending_save.clone()
    }

    /// The context's resize effect (`context.tsx:474-547`): a frame that has
    /// changed size by more than a pixel moves every annotation across from
    /// the old content rect to the new one.
    fn rescale_annotations_for(&mut self, frame_size: (f32, f32)) {
        let Some(image_size) = self.image_size else {
            return;
        };
        let changed = self
            .previous_transform
            .as_ref()
            .is_none_or(|(previous, _)| {
                (frame_size.0 - previous.0).abs() > 1. || (frame_size.1 - previous.1).abs() > 1.
            });
        if !changed {
            return;
        }

        let current = annotations::calculate_image_transform(
            (frame_size.0 as f64, frame_size.1 as f64),
            (image_size.0 as f64, image_size.1 as f64),
            self.project.background.padding,
            self.project.background.crop.as_ref(),
            self.project.aspect_ratio.as_ref(),
        );
        if let Some((_, previous)) = self.previous_transform {
            annotations::rescale_annotations(&mut self.project.annotations, &previous, &current);
        }
        self.previous_transform = Some((frame_size, current));
    }

    pub(crate) fn edit_project(
        &mut self,
        change: impl FnOnce(&mut ProjectConfiguration) -> bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !change(&mut self.project) {
            return;
        }
        // Padding, crop and aspect all move the content rect underneath the
        // masks; the clamp rides along in the same history entry.
        self.clamp_masks();
        self.history.record(&self.project);
        self.publish();
        self.schedule_save(window, cx);
        self.refresh_mask_overlays(window, cx);
        cx.notify();
    }

    pub(crate) fn publish(&mut self) {
        let Some(config_tx) = &self.config_tx else {
            return;
        };
        if !self.render_gate.admit(&mut self.project) {
            return;
        }
        self.revision += 1;
        let _ = config_tx.send(ConfigUpdate {
            revision: self.revision,
            config: self.project.clone(),
        });
    }

    pub(crate) fn schedule_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pending_save.borrow_mut().config = Some(self.project.clone());
        let pending = self.pending_save.clone();
        self.save_task = Some(cx.spawn_in(window, async move |_, cx| {
            cx.background_executor().timer(SAVE_DEBOUNCE).await;
            pending.borrow_mut().flush();
        }));
    }

    fn sync_appearance(&mut self, window: &Window, cx: &gpui::App) {
        self.theme.refresh(window, cx, false);
    }

    // -- History ---------------------------------------------------------------

    fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::command_palette::{Surface, view};
        if self.crop.is_some() {
            return;
        }
        let mut slot = std::mem::take(&mut self.palette);
        view::toggle(
            &mut slot,
            Surface::ScreenshotEditor,
            Self::on_palette_event,
            window,
            cx,
        );
        self.palette = slot;
    }

    fn on_palette_event(
        &mut self,
        palette: &Entity<crate::command_palette::view::CommandPalette>,
        event: &crate::command_palette::view::PaletteEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::command_palette::{Command, view};
        self.palette.close(window, cx);
        cx.notify();
        let view::PaletteEvent::Chosen(outcome) = event else {
            return;
        };
        match view::act(palette, outcome, cx) {
            Some(Command::CopyScreenshot) => {
                self.export_image(ExportDestination::Clipboard, window, cx);
            }
            Some(Command::SaveScreenshot) => {
                self.export_image(ExportDestination::File, window, cx);
            }
            Some(Command::Undo) => self.undo(window, cx),
            Some(Command::Redo) => self.redo(window, cx),
            _ => {}
        }
    }

    pub(crate) fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.end_slider(cx);
        self.finish_annotation_history_edit(window, cx);
        let Some(config) = self.history.undo().cloned() else {
            return;
        };
        self.apply_history(config, window, cx);
    }

    pub(crate) fn redo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.end_slider(cx);
        self.finish_annotation_history_edit(window, cx);
        let Some(config) = self.history.redo().cloned() else {
            return;
        };
        self.apply_history(config, window, cx);
    }

    fn apply_history(
        &mut self,
        config: ProjectConfiguration,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(original) = self.original_size {
            let image = crate::screenshot_cut::cut_size(original, &config.image_cuts);
            if self.image_size != Some(image) {
                let layout = crate::screenshot_cut::layout(image, &config);
                self.image_size = Some(image);
                self.frame_size = layout.frame_size;
                self.previous_transform = Some((layout.frame_size, layout.transform));
            }
        }
        self.project = config;
        self.bg_tab = BgTab::for_source(&self.project.background.source);
        if let Some(id) = &self.selected_annotation
            && !self
                .project
                .annotations
                .iter()
                .any(|annotation| &annotation.id == id)
        {
            self.selected_annotation = None;
        }
        self.ensure_background_image(window, cx);
        self.ensure_annotation_images(window, cx);
        self.publish();
        self.schedule_save(window, cx);
        self.refresh_mask_overlays(window, cx);
        cx.notify();
    }

    pub(crate) fn apply_cut(
        &mut self,
        band: crate::screenshot_cut::FrameBand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tool = Tool::Select;
        let Some(image) = self.image_size else {
            cx.notify();
            return;
        };
        let transform = annotations::calculate_image_transform(
            (f64::from(self.frame_size.0), f64::from(self.frame_size.1)),
            (f64::from(image.0), f64::from(image.1)),
            self.project.background.padding,
            self.project.background.crop.as_ref(),
            self.project.aspect_ratio.as_ref(),
        );
        let mut next = self.project.clone();
        let Some(after) = crate::screenshot_cut::cut_project(&mut next, image, &transform, band)
        else {
            cx.notify();
            return;
        };
        self.selected_annotation = None;
        self.image_size = Some(after.image_size);
        self.frame_size = after.frame_size;
        self.previous_transform = Some((after.frame_size, after.transform));
        self.edit_project(
            move |project| {
                *project = next;
                true
            },
            window,
            cx,
        );
    }

    fn cut_with_keyboard(&mut self, rows: bool, window: &mut Window, cx: &mut Context<Self>) {
        let content = self.annotation_image_rect();
        let (start, extent) = if rows {
            (content.y, content.height)
        } else {
            (content.x, content.width)
        };
        let length = crate::screenshot_cut::CLICK_BAND.min(extent / 2.);
        self.apply_cut(
            crate::screenshot_cut::FrameBand {
                axis: if rows {
                    frameever_project::ImageCutAxis::Rows
                } else {
                    frameever_project::ImageCutAxis::Columns
                },
                start: start + (extent - length) / 2.,
                length,
            },
            window,
            cx,
        );
    }

    fn choose_tool(&mut self, tool: Tool, window: &mut Window, cx: &mut Context<Self>) {
        if tool == Tool::Image {
            self.set_tool(Tool::Select, cx);
            self.pick_annotation_image(false, window, cx);
            return;
        }
        self.set_tool(tool, cx);
    }

    // -- Toasts -----------------------------------------------------------------

    /// `toast.loading(..)` -- the bubble posted before rendering starts and
    /// updated in place as it progresses.
    #[allow(dead_code)]
    fn toast_loading(&mut self, message: impl Into<String>, cx: &mut Context<Self>) -> u64 {
        let id = self.next_toast;
        self.next_toast += 1;
        self.toasts.push(Toast {
            id,
            kind: ToastKind::Loading,
            message: message.into(),
        });
        cx.notify();
        id
    }

    /// `toast.success(msg, { id })` -- replace a loading bubble in place.
    /// Success and error bubbles then time out; the loading one persists until
    /// it is updated.
    #[allow(dead_code)]
    fn toast_update(
        &mut self,
        id: u64,
        kind: ToastKind,
        message: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let message = message.into();
        match self.toasts.iter_mut().find(|toast| toast.id == id) {
            Some(toast) => {
                toast.kind = kind;
                toast.message = message;
            }
            None => self.toasts.push(Toast { id, kind, message }),
        }
        if kind != ToastKind::Loading {
            self.dismiss_after(id, window, cx);
        }
        cx.notify();
    }

    fn toast_success(
        &mut self,
        message: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.next_toast;
        self.next_toast += 1;
        self.toasts.push(Toast {
            id,
            kind: ToastKind::Success,
            message: message.into(),
        });
        self.dismiss_after(id, window, cx);
        cx.notify();
    }

    pub(crate) fn toast_error(
        &mut self,
        message: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.next_toast;
        self.next_toast += 1;
        self.toasts.push(Toast {
            id,
            kind: ToastKind::Error,
            message: message.into(),
        });
        self.dismiss_after(id, window, cx);
        cx.notify();
    }

    fn dismiss_after(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(TOAST_DURATION).await;
            this.update(cx, |this, cx| {
                this.toasts.retain(|toast| toast.id != id);
                this.toast_tasks.remove(&id);
                cx.notify();
            })
            .ok();
        });
        self.toast_tasks.insert(id, task);
    }

    // -- Styling ----------------------------------------------------------------

    fn anchor(&self, anchor: Anchor) -> BoundsCell {
        self.anchors.get(&anchor).cloned().unwrap_or_default()
    }

    fn track(&self, slider: StyleSlider) -> ui::SliderTrack {
        self.slider_tracks.get(&slider).cloned().unwrap_or_default()
    }

    /// A slider press or drag move: map the pointer to the slider's value and
    /// apply it.
    fn apply_slider(
        &mut self,
        slider: StyleSlider,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let track = self.track(slider);
        let (min, max, step) = slider.range();
        let Some(value) = ui::slider_value_at(&track, position, min, max, step) else {
            return;
        };
        self.set_slider_value(slider, value, window, cx);
    }

    fn slider_value(&self, slider: StyleSlider) -> f32 {
        if slider == StyleSlider::Zoom {
            self.zoom
        } else {
            slider.value(&self.project)
        }
    }

    fn set_slider_value(
        &mut self,
        slider: StyleSlider,
        value: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if slider == StyleSlider::Zoom {
            // The HUD's slider sets zoom outright and leaves the pan alone
            // (`Preview.tsx:484-492`).
            if self.zoom != value {
                self.zoom = value;
                cx.notify();
            }
            return;
        }
        self.edit_project(move |project| slider.apply(project, value), window, cx);
    }

    fn begin_slider(
        &mut self,
        slider: StyleSlider,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_slider.is_none() {
            self.history
                .begin(crate::editor_edits::Gesture::Slider, &self.project);
        }
        self.active_slider = Some(slider);
        self.apply_slider(slider, position, window, cx);
        cx.notify();
    }

    fn end_slider(&mut self, cx: &mut Context<Self>) {
        if self.active_slider.take().is_some() {
            self.history
                .end(crate::editor_edits::Gesture::Slider, &self.project);
        }
        cx.notify();
    }

    /// A collapsible's height animation has no frame loop of its own -- gpui
    /// only repaints on demand -- so a toggle pumps the ~220ms transition, the
    /// same way `editor_sidebar::animate_collapsibles` does.
    fn animate_collapsibles(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        window.refresh();
        cx.spawn_in(window, async move |this, cx| {
            for _ in 0..14 {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                if this
                    .update_in(cx, |_, window, cx| {
                        cx.notify();
                        window.refresh();
                    })
                    .is_err()
                {
                    return;
                }
            }
        })
        .detach();
    }

    /// `ensurePaddingForBackground` (`BackgroundSettingsPopover.tsx:205-223`):
    /// picking a visible background with everything at zero would render as a
    /// bare screenshot, so the first pick also gives it padding, a corner
    /// radius and a shadow -- as one history entry.
    fn ensure_padding_for_background(project: &mut ProjectConfiguration) {
        let background = &mut project.background;
        let padding_zero = background.padding == 0.;
        let rounding_zero = background.rounding == 0.;
        if padding_zero {
            background.padding = 10.;
        }
        if padding_zero && rounding_zero {
            background.rounding = 8.;
        }
        if background.shadow == 0. {
            background.shadow = DEFAULT_BACKGROUND_SHADOW;
        }
    }

    /// Decode the current theme's wallpaper tiles that are not cached yet --
    /// `ensure_wallpapers` on the video editor, against this window's own map.
    fn ensure_wallpapers(&mut self, cx: &mut Context<Self>) {
        let theme_name = BACKGROUND_THEMES[self.wallpaper_theme].0;
        let wanted: Vec<&'static str> = editor_sidebar::wallpapers_for_theme(theme_name)
            .into_iter()
            .filter(|id| !self.wallpapers.contains_key(id))
            .collect();
        if wanted.is_empty() {
            return;
        }
        self.wallpaper_task = Some(cx.spawn(async move |this, cx| {
            let decoded = cx
                .background_executor()
                .spawn(async move {
                    wanted
                        .into_iter()
                        .filter_map(|id| {
                            editor_sidebar::decode_wallpaper_thumbnail(id).map(|image| (id, image))
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            this.update(cx, |this, cx| {
                for (id, image) in decoded {
                    this.wallpapers.insert(id, image);
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// The Image tab's `h-48` preview. Decoded off-thread and cached by path,
    /// so switching tabs does not re-read the file.
    fn ensure_background_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let BackgroundSource::Image { path: Some(path) } = &self.project.background.source else {
            if let Some((_, previous)) = self.bg_image.take() {
                let _ = window.drop_image(previous);
            }
            return;
        };
        if self
            .bg_image
            .as_ref()
            .is_some_and(|(cached, _)| cached == path)
        {
            return;
        }
        let path = path.clone();
        self.bg_image_task = Some(cx.spawn_in(window, async move |this, cx| {
            let decoded = cx
                .background_executor()
                .spawn({
                    let path = path.clone();
                    async move { decode_preview_image(Path::new(&path)) }
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                let next = decoded.map(|image| (path, image));
                if let Some((_, previous)) = std::mem::replace(&mut this.bg_image, next) {
                    let _ = window.drop_image(previous);
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn pick_background_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = crate::platform::open_image_panel(&BACKGROUND_IMAGE_EXTENSIONS) else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                let path = path.to_string_lossy().to_string();
                this.edit_project(
                    move |project| {
                        project.background.source = BackgroundSource::Image { path: Some(path) };
                        Self::ensure_padding_for_background(project);
                        true
                    },
                    window,
                    cx,
                );
                this.ensure_background_image(window, cx);
            })
            .ok();
        })
        .detach();
    }

    // -- Hex fields -------------------------------------------------------------

    fn hex_color(&self, target: HexTarget) -> Option<frameever_project::Color> {
        match (target, &self.project.background.source) {
            (HexTarget::BackgroundColor, BackgroundSource::Color { value, .. }) => Some(*value),
            (HexTarget::GradientFrom, BackgroundSource::Gradient { from, .. }) => Some(*from),
            (HexTarget::GradientTo, BackgroundSource::Gradient { to, .. }) => Some(*to),
            (HexTarget::BorderColor, _) => Some(
                self.project
                    .background
                    .border
                    .as_ref()
                    .map_or(BORDER_FALLBACK.color, |border| border.color),
            ),
            _ => None,
        }
    }

    fn set_hex_color(
        &mut self,
        target: HexTarget,
        color: frameever_project::Color,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_project(
            move |project| {
                match (target, &mut project.background.source) {
                    (HexTarget::BackgroundColor, source) => {
                        let alpha = match source {
                            BackgroundSource::Color { alpha, .. } => *alpha,
                            _ => 255,
                        };
                        *source = BackgroundSource::Color {
                            value: color,
                            alpha,
                        };
                    }
                    (HexTarget::GradientFrom, BackgroundSource::Gradient { from, .. }) => {
                        *from = color;
                    }
                    (HexTarget::GradientTo, BackgroundSource::Gradient { to, .. }) => *to = color,
                    (HexTarget::BorderColor, _) => {
                        let border = project
                            .background
                            .border
                            .get_or_insert(BorderConfiguration {
                                enabled: true,
                                ..BORDER_FALLBACK
                            });
                        border.color = color;
                    }
                    _ => return false,
                }
                true
            },
            window,
            cx,
        );
    }

    /// `createWritableMemo(() => rgbToHex(props.value))`: the field re-derives
    /// from the colour whenever it moves underneath -- a preset, an undo -- but
    /// never while it has focus, or it would fight what is being typed. Runs
    /// from `render`, where the focus is knowable.
    fn sync_hex_inputs(&mut self, window: &Window, cx: &mut Context<Self>) {
        for target in HexTarget::ALL {
            let Some(value) = self.hex_color(target) else {
                continue;
            };
            let Some(input) = self.hex_inputs.get(&target).cloned() else {
                continue;
            };
            if input.read(cx).focus_handle().is_focused(window) {
                continue;
            }
            let hex = editor_sidebar::rgb_to_hex(value);
            if input.read(cx).text() != hex {
                input.update(cx, |input, cx| input.set_text(hex, cx));
            }
        }
    }

    /// `RgbInput`'s three handlers (`ColorPicker.tsx:35-100`): a complete 6- or
    /// 8-digit value commits live, Enter and blur commit whatever is in the
    /// box, and anything that does not parse snaps back.
    fn on_hex_event(
        &mut self,
        target: HexTarget,
        event: &ui::TextInputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ui::TextInputEvent::Changed => {
                let Some(input) = self.hex_inputs.get(&target) else {
                    return;
                };
                let text = input.read(cx).text().to_string();
                let digits = editor_sidebar::hex_digit_count(&text);
                if digits != 6 && digits != 8 {
                    return;
                }
                let Some(rgba) = hex_to_rgb(text.trim()) else {
                    return;
                };
                let color = [rgba[0] as u16, rgba[1] as u16, rgba[2] as u16];
                if self.hex_color(target) != Some(color) {
                    self.set_hex_color(target, color, window, cx);
                }
            }
            ui::TextInputEvent::Confirmed | ui::TextInputEvent::Cancelled => {
                self.commit_hex(target, window, cx);
                let focus = self.focus.clone();
                window.focus(&focus, cx);
            }
            ui::TextInputEvent::Blurred => self.commit_hex(target, window, cx),
        }
    }

    fn commit_hex(&mut self, target: HexTarget, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.hex_inputs.get(&target).cloned() else {
            return;
        };
        let text = input.read(cx).text().to_string();
        match hex_to_rgb(text.trim()) {
            Some(rgba) => {
                let color = [rgba[0] as u16, rgba[1] as u16, rgba[2] as u16];
                if self.hex_color(target) != Some(color) {
                    self.set_hex_color(target, color, window, cx);
                }
                input.update(cx, |input, cx| {
                    input.set_text(editor_sidebar::rgb_to_hex(color), cx)
                });
            }
            None => {
                if let Some(value) = self.hex_color(target) {
                    input.update(cx, |input, cx| {
                        input.set_text(editor_sidebar::rgb_to_hex(value), cx)
                    });
                }
            }
        }
    }

    // -- Preview geometry -------------------------------------------------------

    /// `Preview.tsx:88-139`: letterbox the frame into the padded area, cap it
    /// at the frame's native size (no upscale past 100%), then place the
    /// content wrapper inside the centred viewport.
    fn preview_geometry(&self) -> Option<PreviewGeometry> {
        let area = self.preview_area.get()?;
        let available_width = (f32::from(area.size.width) - PREVIEW_PADDING * 2.).max(0.);
        let available_height = (f32::from(area.size.height) - PREVIEW_PADDING * 2.).max(0.);
        if available_width <= 0. || available_height <= 0. {
            return None;
        }
        let container_aspect = available_width / available_height;
        let (frame_width, frame_height) = self.frame_size;
        let content_aspect = if frame_width == 0. || frame_height == 0. {
            container_aspect
        } else {
            frame_width / frame_height
        };

        let (mut width, mut height) = if content_aspect < container_aspect {
            (available_height * content_aspect, available_height)
        } else {
            (available_width, available_width / content_aspect)
        };
        width = width.min(frame_width);
        height = height.min(frame_height);

        let fit_scale = if frame_width == 0. {
            1.
        } else {
            width / frame_width
        };
        // `cssScale` (`Preview.tsx:129-131`).
        let css_scale = fit_scale * self.zoom;
        let scaled = (frame_width * css_scale, frame_height * css_scale);
        Some(PreviewGeometry {
            size: (width, height),
            fit_scale,
            scaled,
            content: (
                (width - scaled.0) / 2. + self.pan.0,
                (height - scaled.1) / 2. + self.pan.1,
            ),
        })
    }

    fn clamp_zoom(zoom: f32) -> f32 {
        zoom.clamp(MIN_ZOOM, MAX_ZOOM)
    }

    /// `zoomAtPoint` (`Preview.tsx:221-264`), with `bounds.x`/`bounds.y` zero
    /// because the preview's content bounds are always the whole frame here.
    /// `pointer` is relative to the viewport's top-left.
    fn zoom_at_point(&mut self, pointer: (f32, f32), new_zoom: f32, cx: &mut Context<Self>) {
        let Some(geometry) = self.preview_geometry() else {
            self.zoom = new_zoom;
            cx.notify();
            return;
        };
        let current_scale = geometry.fit_scale * self.zoom;
        let next_scale = geometry.fit_scale * new_zoom;
        if current_scale > 0. && next_scale > 0. && geometry.size.0 > 0. && geometry.size.1 > 0. {
            let content_x =
                (pointer.0 - (geometry.size.0 - geometry.size.0 * self.zoom) / 2. - self.pan.0)
                    / current_scale;
            let content_y =
                (pointer.1 - (geometry.size.1 - geometry.size.1 * self.zoom) / 2. - self.pan.1)
                    / current_scale;
            self.pan = (
                pointer.0
                    - (geometry.size.0 - geometry.size.0 * new_zoom) / 2.
                    - content_x * next_scale,
                pointer.1
                    - (geometry.size.1 - geometry.size.1 * new_zoom) / 2.
                    - content_y * next_scale,
            );
        }
        self.zoom = new_zoom;
        cx.notify();
    }

    /// `zoomIn` / `zoomOut` (`Preview.tsx:183-191`): a tenth either way, and
    /// the pan resets.
    fn nudge_zoom(&mut self, delta: f32, cx: &mut Context<Self>) {
        self.zoom = Self::clamp_zoom(self.zoom + delta);
        self.pan = (0., 0.);
        cx.notify();
    }

    /// `handleWheel` (`Preview.tsx:300-322`): a plain scroll pans, ctrl+scroll
    /// zooms at the pointer. gpui's `Lines` delta is the browser's
    /// `deltaMode === 1`, so it takes the same x16 -- but gpui hands AppKit's
    /// `scrollingDelta` through unchanged, and AppKit's sign convention is the
    /// DOM's negated, so both of the source's uses of `delta` flip sign here
    /// ([`wheel_pan`], [`ctrl_wheel_zoom_step`]).
    fn preview_wheel(
        &mut self,
        event: &gpui::ScrollEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (delta_x, delta_y) = match event.delta {
            gpui::ScrollDelta::Pixels(delta) => (f32::from(delta.x), f32::from(delta.y)),
            gpui::ScrollDelta::Lines(delta) => (delta.x * 16., delta.y * 16.),
        };
        if event.modifiers.control {
            if delta_y == 0. {
                return;
            }
            let zoom = Self::clamp_zoom(self.zoom + ctrl_wheel_zoom_step(delta_y));
            let pointer = self.viewport_pointer(event.position);
            self.zoom_at_point(pointer, zoom, cx);
            return;
        }
        self.pan = wheel_pan(self.pan, (delta_x, delta_y));
        cx.notify();
    }

    /// The trackpad pinch the webview would have delivered as `gesturechange`
    /// (`Preview.tsx:341-350`): `delta` is already the fractional scale change.
    fn preview_pinch(
        &mut self,
        event: &gpui::PinchEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let zoom = Self::clamp_zoom(self.zoom * (1. + event.delta));
        let pointer = self.viewport_pointer(event.position);
        self.zoom_at_point(pointer, zoom, cx);
    }

    /// A window-space pointer, made viewport-local -- `getBoundingClientRect`'s
    /// job over there.
    fn viewport_pointer(&self, position: Point<Pixels>) -> (f32, f32) {
        match self.viewport.get() {
            Some(bounds) => (
                f32::from(position.x - bounds.origin.x),
                f32::from(position.y - bounds.origin.y),
            ),
            None => (f32::from(position.x), f32::from(position.y)),
        }
    }

    fn preview_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The image surface hands the press to the annotation layer first; a
        // press it does not want falls through to the pan, which is what
        // `onBackgroundMouseDown` does over there.
        if event.button == MouseButton::Left && self.annotation_mouse_down(event, window, cx) {
            // `onMouseDown={dismissActivePopover}` sits on the viewport itself
            // (`Preview.tsx:711`), so a press that draws still closes whatever
            // styling popover was open.
            return;
        }
        if event.button != MouseButton::Left && event.button != MouseButton::Middle {
            return;
        }
        self.panning = Some(PanDrag {
            start: event.position,
            origin: self.pan,
            button: event.button,
        });
        cx.notify();
    }

    fn preview_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.annotation_mouse_move(event.position, window, cx) {
            return;
        }
        let Some(drag) = self.panning else {
            return;
        };
        self.pan = (
            drag.origin.0 + f32::from(event.position.x - drag.start.x),
            drag.origin.1 + f32::from(event.position.y - drag.start.y),
        );
        cx.notify();
    }

    fn preview_mouse_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.annotation_mouse_up(window, cx);
        if self.panning.take().is_some() {
            cx.notify();
        }
    }

    // -- Export actions -------------------------------------------------------

    /// Render at export resolution, bake the annotations in
    /// (`renderScreenshotExportCanvas` -- `crate::screenshot_export`), and hand
    /// the encoded bytes to their destination -- `exportImage`'s Copy and Save
    /// arms (`useScreenshotExport.ts:139-253`). The composite and the encode
    /// both run on the background executor.
    fn export_image(
        &mut self,
        destination: ExportDestination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.exporting {
            return;
        }
        let Some(export_tx) = self.export_tx.clone() else {
            return;
        };
        self.exporting = true;
        self.export_status = ExportStatus::Rendering;
        cx.notify();

        let config = self.project.clone();
        let name = self.pretty_name.clone();
        let bundle = self.bundle.clone();
        cx.spawn_in(window, async move |this, cx| {
            let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();
            let request = ExportRequest::Render {
                config: config.clone(),
                reply: reply_tx,
            };
            let rendered = if export_tx.send(request).await.is_ok() {
                match reply_rx.await {
                    Ok(result) => result,
                    Err(_) => Err(t!("The renderer stopped before the export finished").into()),
                }
            } else {
                Err(t!("The screenshot renderer is not running").into())
            };

            // The canvas pass counts as "rendering" over there too
            // (`setExportStatus("encoding")` only lands after
            // `renderExportCanvas` returns).
            let composited = match rendered {
                Ok(raw) => {
                    let composite_config = config.clone();
                    Ok(cx
                        .background_executor()
                        .spawn(async move {
                            let images =
                                crate::screenshot_images::export_images(&bundle, &composite_config);
                            crate::screenshot_export::composite_with_images(
                                &raw,
                                &composite_config,
                                &images,
                            )
                        })
                        .await)
                }
                Err(error) => Err(error),
            };

            let result = match composited {
                Ok(out) => {
                    this.update_in(cx, |this, _window, cx| {
                        this.export_status = ExportStatus::Encoding;
                        cx.notify();
                    })
                    .ok();
                    let encode_config = config.clone();
                    let for_clipboard = destination == ExportDestination::Clipboard;
                    cx.background_executor()
                        .spawn(async move {
                            if for_clipboard {
                                crate::screenshot_export::encode_for_copy(&out, &encode_config)
                            } else {
                                crate::screenshot_export::encode_for_save(&out)
                            }
                        })
                        .await
                }
                Err(error) => Err(error),
            };

            match result {
                Ok(bytes) => match destination {
                    ExportDestination::Clipboard => {
                        let image = cx
                            .background_executor()
                            .spawn(async move { crate::platform::prepare_clipboard_image(bytes) })
                            .await;
                        this.update_in(cx, |this, window, cx| {
                            match image
                                .and_then(|image| crate::platform::write_clipboard_image(image, cx))
                            {
                                Ok(()) => {
                                    this.toast_success(
                                        t!("Screenshot copied to clipboard!"),
                                        window,
                                        cx,
                                    );
                                }
                                Err(error) => {
                                    tracing::error!("copying the screenshot failed: {error}");
                                    this.toast_error(error, window, cx);
                                }
                            }
                        })
                        .ok();
                    }
                    ExportDestination::File => {
                        let dest = crate::platform::save_file_panel_async(
                            &format!("{name}.png"),
                            &["png"],
                            cx,
                        )
                        .await;
                        if this.update_in(cx, |_, _, _| ()).is_err() {
                            return;
                        }
                        if let Some(dest) = dest {
                            let written = cx
                                .background_executor()
                                .spawn(async move { std::fs::write(&dest, &bytes) })
                                .await;
                            match written {
                                Ok(()) => {
                                    this.update_in(cx, |this, window, cx| {
                                        this.toast_success(t!("Screenshot saved!"), window, cx)
                                    })
                                    .ok();
                                }
                                Err(error) => {
                                    tracing::error!("saving the screenshot failed: {error}");
                                    this.update_in(cx, |this, window, cx| {
                                        this.toast_error(error.to_string(), window, cx)
                                    })
                                    .ok();
                                }
                            }
                        }
                    }
                    ExportDestination::Harness(dest) => match std::fs::write(&dest, &bytes) {
                        Ok(()) => {
                            tracing::info!(path = %dest.display(), "harness export written")
                        }
                        Err(error) => tracing::error!("harness export failed: {error}"),
                    },
                },
                Err(error) => {
                    tracing::error!("screenshot export failed: {error}");
                    this.update_in(cx, |this, window, cx| this.toast_error(error, window, cx))
                        .ok();
                }
            }

            this.update_in(cx, |this, _window, cx| {
                this.exporting = false;
                this.export_status = ExportStatus::Idle;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The header's Delete: confirm, remove the bundle, close this window --
    /// `Header.tsx`'s delete (`remove(path)` then close).
    fn delete_screenshot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let bundle = self.bundle.clone();
        let name = self.pretty_name.clone();
        cx.spawn_in(window, async move |_this, cx| {
            if !crate::platform::confirm_dialog(
                "FrameEver",
                t!("Are you sure you want to delete this screenshot?"),
                t!("Yes"),
                t!("No"),
                false,
            ) {
                return;
            }
            let deleted = cx
                .background_executor()
                .spawn({
                    let bundle = bundle.clone();
                    async move { crate::library::delete_screenshot(&bundle) }
                })
                .await;
            if let Err(error) = deleted {
                tracing::error!(path = %bundle.display(), "deleting the screenshot failed: {error}");
                crate::platform::alert_dialog(
                    "FrameEver",
                    &t!("Couldn't delete “{name}”", name = name),
                );
                return;
            }
            cx.update(move |_, cx| {
                cx.defer(move |cx| {
                    crate::app_windows::close_screenshot_editor_after_delete(&bundle, cx)
                })
            })
            .ok();
        })
        .detach();
    }

    // -- Aspect ratio -------------------------------------------------------

    const ASPECT_OPTIONS: [(Option<frameever_project::AspectRatio>, &'static str); 6] = [
        (None, n!("Auto")),
        (Some(frameever_project::AspectRatio::Wide), n!("Wide ⋅16:9")),
        (
            Some(frameever_project::AspectRatio::Vertical),
            n!("Vertical ⋅9:16"),
        ),
        (
            Some(frameever_project::AspectRatio::Square),
            n!("Square ⋅1:1"),
        ),
        (
            Some(frameever_project::AspectRatio::Classic),
            n!("Classic ⋅4:3"),
        ),
        (Some(frameever_project::AspectRatio::Tall), n!("Tall ⋅3:4")),
    ];

    /// `KSelect.Value` (`AspectRatioSelect.tsx:78-88`) -- the trigger shows the
    /// bare ratio, not the option's name.
    fn aspect_label(&self) -> &'static str {
        match &self.project.aspect_ratio {
            None => t!("Auto"),
            Some(frameever_project::AspectRatio::Wide) => "16:9",
            Some(frameever_project::AspectRatio::Vertical) => "9:16",
            Some(frameever_project::AspectRatio::Square) => "1:1",
            Some(frameever_project::AspectRatio::Classic) => "4:3",
            Some(frameever_project::AspectRatio::Tall) => "3:4",
        }
    }

    fn aspect_menu_items(&self) -> Vec<ui::MenuItem> {
        Self::ASPECT_OPTIONS
            .iter()
            .map(|(value, label)| {
                ui::MenuItem::new(tr(label), aspect_eq(value, &self.project.aspect_ratio))
            })
            .collect()
    }

    fn choose_aspect(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        let Some((next, _)) = Self::ASPECT_OPTIONS.get(index) else {
            return;
        };
        let next = next.clone();
        self.edit_project(
            move |project| {
                if aspect_eq(&project.aspect_ratio, &next) {
                    return false;
                }
                project.aspect_ratio = next;
                true
            },
            window,
            cx,
        );
    }

    const CORNER_STYLES: [(CornerStyle, &'static str); 2] = [
        (CornerStyle::Squircle, n!("Squircle")),
        (CornerStyle::Rounded, n!("Rounded")),
    ];

    fn corner_style_label(&self) -> &'static str {
        match self.project.background.rounding_type {
            CornerStyle::Squircle => t!("Squircle"),
            CornerStyle::Rounded => t!("Rounded"),
        }
    }

    fn menu_items(&self, kind: MenuKind) -> Vec<ui::MenuItem> {
        match kind {
            MenuKind::Aspect => self.aspect_menu_items(),
            MenuKind::CornerStyle => Self::CORNER_STYLES
                .iter()
                .map(|(style, label)| {
                    ui::MenuItem::new(tr(label), *style == self.project.background.rounding_type)
                })
                .collect(),
        }
    }

    fn commit_menu(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((kind, _)) = self.menu else {
            return;
        };
        match kind {
            MenuKind::Aspect => self.choose_aspect(index, window, cx),
            MenuKind::CornerStyle => {
                self.menu = None;
                let Some((style, _)) = Self::CORNER_STYLES.get(index) else {
                    return;
                };
                let style = *style;
                self.edit_project(
                    move |project| {
                        if project.background.rounding_type == style {
                            return false;
                        }
                        project.background.rounding_type = style;
                        true
                    },
                    window,
                    cx,
                );
            }
        }
    }

    /// Open a menu under `anchor`, or close it if it is already the open one.
    fn toggle_menu(
        &mut self,
        kind: MenuKind,
        anchor: Anchor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.menu.as_ref().is_some_and(|(open, _)| *open == kind) {
            self.menu = None;
            cx.notify();
            return;
        }
        let items = self.menu_items(kind);
        let origin = self
            .anchor(anchor)
            .get()
            .map(|bounds| {
                let x = match kind {
                    // `placement="bottom-end"` (`Header.tsx:168`).
                    _ => bounds.origin.x,
                };
                gpui::point(x.max(px(8.)), bounds.origin.y + bounds.size.height + px(4.))
            })
            .unwrap_or_else(|| {
                gpui::point(
                    px(16.),
                    px(editor_chrome::TITLE_BAR_HEIGHT + TOOLBAR_HEIGHT),
                )
            });
        self.menu = Some((kind, ui::MenuState::new(origin, &items)));
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Close the styling popover and any chrome menu -- what opening a modal
    /// (the crop dialog) does to the layers beneath it.
    pub(crate) fn dismiss_chrome_popups(&mut self) {
        self.menu = None;
    }

    fn set_tool(&mut self, tool: Tool, cx: &mut Context<Self>) {
        self.tool = tool;
        if tool != Tool::Select {
            self.selected_annotation = None;
        }
        cx.notify();
    }

    pub(crate) fn show_page(&mut self, page: InspectorPage, cx: &mut Context<Self>) {
        self.selected_annotation = None;
        self.close_color_popover();
        self.menu = None;
        if self.inspector_page != page {
            self.inspector_page = page;
            if !cfg!(test) {
                cx.background_executor()
                    .spawn(async move {
                        crate::store::update(|state| {
                            state.screenshot_inspector_page = page;
                        });
                    })
                    .detach();
            }
        }
        cx.notify();
    }

    fn toggle_group(&mut self, group: InspectorGroup, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(state) = self.groups.get(&group) {
            state.toggle();
        }
        self.animate_collapsibles(window, cx);
    }

    // -- Keyboard ---------------------------------------------------------------

    /// `Editor.tsx:56-176` plus `Header.tsx:49-82` and `Preview.tsx:195-219`,
    /// which are three `window` listeners over there and one handler here.
    fn on_key(&mut self, event: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.is_held {
            return;
        }
        if self.crop.is_none() && crate::editor_window::traverse_editor_focus(event, window, cx) {
            return;
        }
        // Every one of the three listeners bails on a focused input first.
        if ui::text_input_has_focus(window, cx) {
            return;
        }

        // The crop dialog is modal: it takes its own keys (the options menu,
        // Escape, the arrow nudge) and everything else stops at it -- no tool
        // switching or popover toggling under the overlay.
        if self.crop.is_some() {
            if self.crop_dialog_key_down(event, window, cx) {
                cx.stop_propagation();
            }
            return;
        }

        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        let modified = modifiers.platform || modifiers.control;

        // An open menu takes its own keys -- arrows, Home/End, Enter, Escape.
        if self.menu.is_some() {
            let action = self
                .menu
                .as_mut()
                .map(|(_, state)| state.on_key(key))
                .unwrap_or(ui::MenuKey::Ignored);
            match action {
                ui::MenuKey::Moved => {
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                ui::MenuKey::Commit(index) => {
                    cx.stop_propagation();
                    self.commit_menu(index, window, cx);
                    return;
                }
                ui::MenuKey::Dismiss => {
                    cx.stop_propagation();
                    self.menu = None;
                    cx.notify();
                    return;
                }
                ui::MenuKey::Ignored => {}
            }
        }

        if let Some((delta, action)) =
            annotations::Nudge::for_keys(key, modified, modifiers.shift, modifiers.alt)
            && self.nudge_selected(delta, action, window, cx)
        {
            cx.stop_propagation();
            return;
        }

        if modified {
            match key {
                "z" => {
                    cx.stop_propagation();
                    if modifiers.shift {
                        self.redo(window, cx);
                    } else {
                        self.undo(window, cx);
                    }
                }
                "y" => {
                    cx.stop_propagation();
                    self.redo(window, cx);
                }
                "c" => {
                    cx.stop_propagation();
                    if !self.copy_selected_annotation(cx) {
                        self.export_image(ExportDestination::Clipboard, window, cx);
                    }
                }
                "v" => {
                    cx.stop_propagation();
                    if !self.paste_clipboard_image(window, cx) {
                        self.paste_annotation(window, cx);
                    }
                }
                "s" => {
                    cx.stop_propagation();
                    self.export_image(ExportDestination::File, window, cx);
                }
                "-" => {
                    cx.stop_propagation();
                    self.nudge_zoom(-0.1, cx);
                }
                "=" | "+" => {
                    cx.stop_propagation();
                    self.nudge_zoom(0.1, cx);
                }
                _ => {}
            }
            return;
        }
        if self.tool == Tool::Cut
            && key == "enter"
            && !modifiers.alt
            && (self.focus.is_focused(window) || window.focused(cx).is_none())
        {
            cx.stop_propagation();
            self.cut_with_keyboard(modifiers.shift, window, cx);
            return;
        }
        if modifiers.shift || modifiers.alt {
            return;
        }

        if let Some(tool) = Tool::for_key(key) {
            self.choose_tool(tool, window, cx);
            if tool == Tool::Select {
                self.selected_annotation = None;
                cx.notify();
            }
            return;
        }
        if let Some(page) = InspectorPage::for_key(key) {
            self.show_page(page, cx);
            return;
        }
        match key {
            "escape" => {
                if self.menu.take().is_some() || self.close_color_popover() {
                    cx.notify();
                    return;
                }
                self.set_tool(Tool::Select, cx);
                self.selected_annotation = None;
                cx.notify();
            }
            "backspace" | "delete" => self.delete_selected_annotation(window, cx),
            "enter" if self.focus.is_focused(window) || window.focused(cx).is_none() => {
                if self.edit_selected_text(window, cx) || self.place_with_keyboard(window, cx) {
                    cx.stop_propagation();
                }
            }
            _ => {}
        }
    }

    // -- Header -----------------------------------------------------------------

    /// The shared-cell capture every anchored trigger wraps itself in. gpui has
    /// no `getBoundingClientRect`; this is the same shape `ui::Slider` uses for
    /// its track and `editor_crop` for its crop box.
    fn anchored(&self, anchor: Anchor, child: impl IntoElement) -> impl IntoElement {
        let cell = self.anchor(anchor);
        div()
            .relative()
            .flex_shrink_0()
            .child(
                canvas(
                    move |bounds, _window, _cx| cell.set(Some(bounds)),
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .child(child)
    }

    fn render_annotation_tools(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let mut row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(2.))
            .flex_none();
        for (index, group) in Tool::TOOLBAR_GROUPS.iter().enumerate() {
            if index > 0 {
                row = row.child(divider(&theme, 16.));
            }
            row = row.children(group.iter().map(|&tool| {
                tool_button(
                    &theme,
                    gpui::SharedString::from(format!("screenshot-tool-{}", tool.label())),
                    tool.icon(),
                    tool.title(),
                    tool.shortcut(),
                    self.tool == tool,
                    cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.choose_tool(tool, window, cx);
                    }),
                )
            }));
        }
        row
    }

    fn history_button(
        &self,
        id: &'static str,
        icon: &'static str,
        undo: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;
        let enabled = if undo {
            self.history.can_undo()
        } else {
            self.history.can_redo()
        };
        kbd_tooltip(
            &theme,
            if undo { n!("Undo") } else { n!("Redo") },
            if undo { &["meta", "z"] } else { &["meta", "y"] },
            ui::EditorButton::plain(&theme, id)
                .left_icon(icon)
                .disabled(!enabled)
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    if undo {
                        this.undo(window, cx);
                    } else {
                        this.redo(window, cx);
                    }
                })),
        )
    }

    fn render_title_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let exporting = self.exporting;
        let name = div()
            .flex()
            .flex_row()
            .items_center()
            .min_w_0()
            .flex_shrink(1.)
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .child(
                div()
                    .min_w_0()
                    .max_w(px(220.))
                    .truncate()
                    .text_color(Hsla::from(theme.editor.text_1))
                    .child(self.pretty_name.clone()),
            )
            .child(editor_chrome::project_extension_suffix(&theme));
        let file = editor_chrome::title_bar_group()
            .child(
                ui::EditorButton::plain(&theme, "screenshot-show-in-explorer")
                    .left_icon("icons/folder.svg")
                    .tooltip(&theme, t!("Show in Explorer"))
                    .on_click(cx.listener(|this, _, _window, cx| {
                        cx.stop_propagation();
                        crate::library::reveal_path(&this.bundle.join("original.png"), cx);
                    })),
            )
            .child(
                ui::EditorButton::plain(&theme, "screenshot-delete")
                    .left_icon("icons/trash.svg")
                    .tooltip(&theme, t!("Delete screenshot"))
                    .disabled(exporting)
                    .on_click(cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        if !this.exporting {
                            this.delete_screenshot(window, cx);
                        }
                    })),
            );
        let actions = editor_chrome::title_bar_group()
            .child(self.history_button("screenshot-undo", "icons/undo-2.svg", true, cx))
            .child(self.history_button("screenshot-redo", "icons/redo-2.svg", false, cx))
            .child(editor_chrome::title_bar_divider(&theme))
            .child(kbd_tooltip(
                &theme,
                n!("Save"),
                &["meta", "s"],
                ui::EditorButton::plain(&theme, "screenshot-save")
                    .left_icon("icons/download.svg")
                    .label(t!("Save"))
                    .disabled(exporting)
                    .on_click(cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        if !this.exporting {
                            this.export_image(ExportDestination::File, window, cx);
                        }
                    })),
            ))
            .child(div().w(px(4.)))
            .child(kbd_tooltip(
                &theme,
                n!("Copy"),
                &["meta", "c"],
                editor_chrome::primary_button(
                    &theme,
                    "screenshot-copy",
                    None,
                    t!("Copy"),
                    !exporting,
                )
                .when(!exporting, |button| {
                    button.on_click(cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        if !this.exporting {
                            this.export_image(ExportDestination::Clipboard, window, cx);
                        }
                    }))
                }),
            ));

        editor_chrome::title_bar(
            theme,
            window,
            false,
            vec![name.into_any_element(), file.into_any_element()],
            actions.into_any_element(),
        )
    }

    fn render_preview_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let crop_enabled = self.image_size.is_some();
        div()
            .id("screenshot-preview-toolbar")
            .flex()
            .flex_row()
            .items_center()
            .gap(px(2.))
            .w_full()
            .h(px(TOOLBAR_HEIGHT))
            .flex_none()
            .px(px(8.))
            .overflow_x_scroll()
            .child(
                self.anchored(
                    Anchor::Aspect,
                    ui::EditorButton::plain(&theme, "screenshot-aspect")
                        .left_icon("icons/ratio.svg")
                        .label(self.aspect_label())
                        .right_icon("icons/chevron-down.svg")
                        .pressed(
                            self.menu
                                .as_ref()
                                .is_some_and(|(kind, _)| *kind == MenuKind::Aspect),
                        )
                        .tooltip(&theme, t!("Aspect Ratio"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            this.toggle_menu(MenuKind::Aspect, Anchor::Aspect, window, cx);
                        })),
                ),
            )
            .child(
                ui::EditorButton::plain(&theme, "screenshot-crop")
                    .left_icon("icons/crop.svg")
                    .label(t!("Crop"))
                    .disabled(!crop_enabled)
                    .tooltip(&theme, t!("Crop Image"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        this.open_crop_dialog(window, cx);
                    })),
            )
            .child(
                ui::EditorButton::plain(&theme, "screenshot-cut")
                    .left_icon(Tool::Cut.icon())
                    .label(t!("Cut out"))
                    .disabled(!crop_enabled)
                    .pressed(self.tool == Tool::Cut)
                    .tooltip(
                        &theme,
                        format!("{}  {}", t!("Cut out"), Tool::Cut.shortcut()),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        this.choose_tool(Tool::Cut, window, cx);
                    })),
            )
            .child(div().flex_1().min_w(px(12.)))
            .child(self.render_annotation_tools(cx))
            .child(div().flex_1().min_w(px(12.)))
    }

    fn render_status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let output = self.frame.as_ref().map(|_| {
            format!(
                "{} \u{d7} {}",
                self.frame_size.0.round() as u32,
                self.frame_size.1.round() as u32
            )
        });
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.))
            .w_full()
            .h(px(STATUS_BAR_HEIGHT))
            .flex_none()
            .px(px(8.))
            .text_size(px(12.))
            .text_color(Hsla::from(theme.editor.text_2))
            .child(kbd_tooltip(
                &theme,
                n!("Zoom Out"),
                &["meta", "-"],
                ui::EditorButton::plain(&theme, "screenshot-zoom-out")
                    .left_icon("icons/zoom-out.svg")
                    .on_click(cx.listener(|this, _, _window, cx| {
                        cx.stop_propagation();
                        this.nudge_zoom(-0.1, cx);
                    })),
            ))
            .child(self.slider(StyleSlider::Zoom, Some(px(96.)), cx))
            .child(kbd_tooltip(
                &theme,
                n!("Zoom In"),
                &["meta", "+"],
                ui::EditorButton::plain(&theme, "screenshot-zoom-in")
                    .left_icon("icons/zoom-in.svg")
                    .on_click(cx.listener(|this, _, _window, cx| {
                        cx.stop_propagation();
                        this.nudge_zoom(0.1, cx);
                    })),
            ))
            .child(
                div()
                    .w(px(44.))
                    .flex_none()
                    .child(format!("{}%", (self.zoom * 100.).round() as i64)),
            )
            .child(div().flex_1())
            .children(output.map(|size| div().flex_none().child(t!("Output {size}", size = size))))
    }

    fn render_inspector(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let selected = self.selected_annotation.is_some();
        let rail = InspectorPage::ALL
            .into_iter()
            .enumerate()
            .map(|(index, page)| {
                editor_chrome::rail_item(
                    &theme,
                    ("screenshot-page", index),
                    page.icon(),
                    tr(page.label()).into(),
                    !selected && page == self.inspector_page,
                    false,
                    cx.listener(move |this, _, _window, cx| {
                        cx.stop_propagation();
                        this.show_page(page, cx);
                    }),
                )
                .into_any_element()
            })
            .collect();
        let panel = match self.render_selection_panel(cx) {
            Some(panel) => panel,
            None => {
                let page = self.inspector_page;
                let body = match page {
                    InspectorPage::Background => self.render_background_page(cx),
                    InspectorPage::Screen => self.render_screen_page(cx),
                    InspectorPage::Layers => self.render_layers_page(cx),
                };
                vec![
                    editor_chrome::panel_head(&theme, tr(page.label()), None).into_any_element(),
                    body,
                ]
            }
        };
        div()
            .w(px(editor_chrome::INSPECTOR_WIDTH))
            .h_full()
            .flex_none()
            .border_l_1()
            .border_color(theme.border)
            .child(editor_chrome::inspector(
                &theme,
                "screenshot-rail",
                rail,
                panel,
            ))
    }

    fn inspector_body(&self, id: &'static str, content: impl IntoElement) -> AnyElement {
        div()
            .id(id)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_x_hidden()
            .overflow_y_scroll()
            .text_size(px(13.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .pt(px(14.))
                    .px(px(16.))
                    .pb(px(16.))
                    .child(content),
            )
            .into_any_element()
    }

    fn group(&self, group: InspectorGroup, body: AnyElement, cx: &mut Context<Self>) -> AnyElement {
        let Some(state) = self.groups.get(&group) else {
            return body;
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(editor_sidebar::disclosure_row(
                &self.theme,
                gpui::SharedString::from(format!("screenshot-group-{}", group.label())),
                tr(group.label()),
                state.is_open(),
                cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.toggle_group(group, window, cx);
                }),
            ))
            .child(editor_sidebar::collapsible(state, body, cx.reduce_motion()))
            .into_any_element()
    }

    fn render_selection_panel(&self, cx: &mut Context<Self>) -> Option<Vec<AnyElement>> {
        let annotation = self
            .project
            .annotations
            .iter()
            .find(|annotation| Some(&annotation.id) == self.selected_annotation.as_ref())?;
        let theme = self.theme;
        let actions = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(2.))
            .flex_none()
            .child(kbd_tooltip(
                &theme,
                n!("Delete"),
                &["delete"],
                ui::EditorButton::plain(&theme, "screenshot-annotation-delete")
                    .left_icon("icons/trash.svg")
                    .on_click(cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        this.delete_selected_annotation(window, cx);
                    })),
            ))
            .child(
                ui::EditorButton::plain(&theme, "screenshot-annotation-done")
                    .label(t!("Done"))
                    .on_click(cx.listener(|this, _, _window, cx| {
                        cx.stop_propagation();
                        this.selected_annotation = None;
                        this.close_color_popover();
                        cx.notify();
                    })),
            );
        let controls = self.render_annotation_config_controls(cx)?;
        Some(vec![
            editor_chrome::panel_head(
                &theme,
                tr(annotations::annotation_label(annotation.annotation_type)),
                Some(actions.into_any_element()),
            )
            .into_any_element(),
            self.inspector_body("screenshot-selection-scroll", controls),
        ])
    }

    fn render_layers_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme;
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .id("screenshot-layers-list")
                    .flex_1()
                    .min_h_0()
                    .py(px(4.))
                    .overflow_y_scroll()
                    .child(self.render_layer_rows(cx)),
            )
            .when(!self.project.annotations.is_empty(), |page| {
                page.child(
                    div()
                        .px(px(16.))
                        .py(px(8.))
                        .flex_none()
                        .border_t_1()
                        .border_color(theme.border)
                        .text_size(px(11.))
                        .text_color(Hsla::from(theme.editor.text_3))
                        .child(t!("Drag to reorder. Top is in front.")),
                )
            })
            .into_any_element()
    }

    // -- Popovers ---------------------------------------------------------------

    fn slider(
        &self,
        slider: StyleSlider,
        width: Option<Pixels>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;
        let (min, max, step) = slider.range();
        let value = self.slider_value(slider);
        let fraction = ((value - min) / (max - min)).clamp(0., 1.);
        let track = self.track(slider);

        div()
            .id(gpui::SharedString::from(format!(
                "screenshot-slider-row-{}",
                slider_id(slider)
            )))
            .tab_index(0)
            .focus_visible(move |style| style.bg(theme.selection))
            .rounded(px(4.))
            .px(px(2.))
            .when(width.is_none(), |row| row.flex_1().min_w_0())
            .on_key_down(
                cx.listener(move |this, event: &gpui::KeyDownEvent, window, cx| {
                    if let Some(value) = ui::keyboard_slider_value(
                        event.keystroke.key.as_str(),
                        this.slider_value(slider),
                        min,
                        max,
                        step,
                    ) {
                        window.prevent_default();
                        cx.stop_propagation();
                        this.set_slider_value(slider, value, window, cx);
                    }
                }),
            )
            .child(
                ui::Slider::new(
                    gpui::SharedString::from(format!("screenshot-slider-{}", slider_id(slider))),
                    fraction,
                    track,
                )
                .when(width.is_none(), |this| this.flex())
                .when_some(width, |this, width| this.row_width(width))
                .track(px(3.), Hsla::from(theme.editor.ctl_active))
                .fill(Hsla::from(theme.editor.accent))
                .thumb(
                    px(14.),
                    Hsla::from(theme.editor.thumb),
                    Some(gpui::hsla(0., 0., 0., 0.12)),
                )
                .on_drag_start(cx.listener(
                    move |this, event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.begin_slider(slider, event.position, window, cx);
                    },
                )),
            )
    }

    /// The `text-xs font-medium text-gray-11` caption every popover slider
    /// carries, with the live value on the right -- gpui's tooltip is
    /// hover-driven only, so the readout is a label rather than a bubble
    /// (the same substitution `ui::Tooltip` documents).
    fn slider_row(
        &self,
        label: &'static str,
        slider: StyleSlider,
        suffix: &'static str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme;
        let value = slider.value(&self.project);
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.muted_foreground)
                    .child(label)
                    .child(format!("{}{suffix}", value.round() as i64)),
            )
            .child(self.slider(slider, None, cx))
    }

    /// `RgbInput` (`ColorPicker.tsx:47-102`): a `size-8 rounded-lg` swatch
    /// beside a hex field. The swatch opens `<input type="color">` over there;
    /// there is no native colour panel wired to this window yet, so it is inert
    /// here (README deviation).
    fn render_rgb_input(
        &self,
        target: HexTarget,
        value: frameever_project::Color,
    ) -> impl IntoElement {
        let theme = self.theme;
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .size(px(32.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(theme.secondary_hover)
                    .bg(color_to_hsla(value)),
            )
            .children(self.hex_inputs.get(&target).map(|input| {
                ui::TextInput::plain(&theme, target.id(), input)
                    .width(px(73.6))
                    .padding_x(px(6.))
                    .padding_y(px(6.))
                    .height(px(30.))
                    .radius(px(8.))
                    .bg(Hsla::from(theme.background))
                    .border(Hsla::from(theme.foreground))
                    .text_size(px(13.))
                    .text_color(Hsla::from(theme.foreground))
            }))
    }

    /// `KTabs.List` (`BackgroundSettingsPopover.tsx:296-309`).
    fn render_bg_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let current = self.bg_tab;
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .children(BgTab::ALL.map(|(tab, label)| {
                let selected = tab == current;
                div()
                    .id(gpui::SharedString::from(format!(
                        "screenshot-bg-tab-{label}"
                    )))
                    .flex_1()
                    .flex()
                    .justify_center()
                    .py(px(10.))
                    .px(px(8.))
                    .rounded(px(10.))
                    .border_1()
                    .cursor_pointer()
                    .tab_index(0)
                    .text_size(px(12.))
                    .when(selected, |this| {
                        this.bg(theme.secondary)
                            .border_color(theme.secondary)
                            .text_color(theme.foreground)
                    })
                    .when(!selected, |this| {
                        this.border_color(gpui::transparent_black())
                            .text_color(theme.muted_foreground)
                            .hover(|style| style.border_color(theme.border_strong))
                    })
                    .child(tr(label))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.choose_bg_tab(tab, window, cx);
                    }))
            }))
    }

    /// `KTabs`' `onChange` (`BackgroundSettingsPopover.tsx:256-294`): a tab
    /// switch installs a default source of that type unless the current source
    /// already is one, and the three visible kinds also light the frame up.
    fn choose_bg_tab(&mut self, tab: BgTab, window: &mut Window, cx: &mut Context<Self>) {
        // `KTabs.onChange` does not fire for the tab already in force, so
        // re-clicking it must not seed padding or push a history entry.
        if self.bg_tab == tab {
            return;
        }
        self.bg_tab = tab;
        if tab == BgTab::Wallpaper {
            self.ensure_wallpapers(cx);
        }
        self.edit_project(
            move |project| {
                if BgTab::for_source(&project.background.source) != tab {
                    project.background.source = match tab {
                        BgTab::Wallpaper => BackgroundSource::Wallpaper { path: None },
                        BgTab::Image => BackgroundSource::Image { path: None },
                        BgTab::Color => BackgroundSource::Color {
                            value: DEFAULT_GRADIENT_FROM,
                            alpha: 255,
                        },
                        BgTab::Gradient => BackgroundSource::Gradient {
                            from: DEFAULT_GRADIENT_FROM,
                            to: DEFAULT_GRADIENT_TO,
                            angle: 90,
                            noise_intensity: None,
                            noise_scale: None,
                            animated: None,
                            animation_speed: None,
                        },
                    };
                }
                if matches!(tab, BgTab::Wallpaper | BgTab::Image | BgTab::Gradient) {
                    Self::ensure_padding_for_background(project);
                }
                true
            },
            window,
            cx,
        );
        self.ensure_background_image(window, cx);
    }

    fn render_wallpaper_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme;
        let current = match &self.project.background.source {
            BackgroundSource::Wallpaper { path: Some(path) } => {
                editor_sidebar::wallpaper_id_for_path(path)
            }
            _ => None,
        };
        let theme_name = BACKGROUND_THEMES[self.wallpaper_theme].0;

        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(8.))
                    .text_size(px(12.))
                    .children(
                        BACKGROUND_THEMES
                            .iter()
                            .enumerate()
                            .map(|(index, (_, label))| {
                                let selected = index == self.wallpaper_theme;
                                div()
                                    .id(("screenshot-wallpaper-theme", index))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .px(px(16.))
                                    .py(px(8.))
                                    .rounded(px(8.))
                                    .border_1()
                                    .cursor_pointer()
                                    .tab_index(0)
                                    .when(selected, |this| {
                                        this.bg(theme.secondary)
                                            .border_color(theme.secondary)
                                            .text_color(theme.foreground)
                                    })
                                    .when(!selected, |this| {
                                        this.border_color(gpui::transparent_black())
                                            .text_color(theme.muted_foreground)
                                            .hover(|style| style.border_color(theme.border_strong))
                                    })
                                    .child(tr(label))
                                    .on_click(cx.listener(move |this, _, _window, cx| {
                                        cx.stop_propagation();
                                        this.wallpaper_theme = index;
                                        this.ensure_wallpapers(cx);
                                        cx.notify();
                                    }))
                            }),
                    ),
            )
            .child(
                // `grid grid-cols-7 gap-2` over the first 21 tiles
                // (`BackgroundSettingsPopover.tsx:356-358`).
                div().flex().flex_row().flex_wrap().gap(px(8.)).children(
                    editor_sidebar::wallpapers_for_theme(theme_name)
                        .into_iter()
                        .take(21)
                        .enumerate()
                        .map(|(index, id)| {
                            let selected = current == Some(id);
                            div()
                                .id(("screenshot-wallpaper", index))
                                .size(px(44.))
                                .rounded(px(8.))
                                .overflow_hidden()
                                .cursor_pointer()
                                .tab_index(0)
                                .bg(theme.secondary)
                                .when(selected, |this| {
                                    this.border_2().border_color(theme.foreground)
                                })
                                .when(!selected, |this| {
                                    this.border_2()
                                        .border_color(gpui::transparent_black())
                                        .hover(|style| style.border_color(theme.border_strong))
                                })
                                .when_some(self.wallpapers.get(id).cloned(), |this, image| {
                                    this.child(
                                        img(image).size_full().object_fit(gpui::ObjectFit::Cover),
                                    )
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    let Some(path) = editor_sidebar::wallpaper_path(id) else {
                                        tracing::error!(id, "wallpaper asset not found");
                                        return;
                                    };
                                    let path = path.to_string_lossy().into_owned();
                                    this.edit_project(
                                        move |project| {
                                            project.background.source =
                                                BackgroundSource::Wallpaper { path: Some(path) };
                                            Self::ensure_padding_for_background(project);
                                            true
                                        },
                                        window,
                                        cx,
                                    );
                                }))
                        }),
                ),
            )
            .into_any_element()
    }

    fn render_image_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme;
        let path = match &self.project.background.source {
            BackgroundSource::Image { path } => path.clone(),
            _ => None,
        };

        let Some(_) = path else {
            return div()
                .id("screenshot-bg-image-pick")
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .w_full()
                .p(px(24.))
                .rounded(px(8.))
                .border_1()
                .border_dashed()
                .border_color(theme.border)
                .bg(theme.card)
                .cursor_pointer()
                .tab_index(0)
                .hover(|style| style.bg(theme.secondary))
                .child(
                    svg()
                        .path("icons/image.svg")
                        .size(px(24.))
                        .text_color(theme.muted_foreground),
                )
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(theme.foreground)
                        .child(t!("Click to select or drag and drop image")),
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    cx.stop_propagation();
                    this.pick_background_image(window, cx);
                }))
                .into_any_element();
        };

        div()
            .relative()
            .w_full()
            .h(px(192.))
            .rounded(px(6.))
            .overflow_hidden()
            .border_1()
            .border_color(theme.secondary)
            .bg(theme.card)
            .when_some(
                self.bg_image.as_ref().map(|(_, image)| image.clone()),
                |this, image| this.child(img(image).size_full().object_fit(gpui::ObjectFit::Cover)),
            )
            .child(
                div()
                    .id("screenshot-bg-image-clear")
                    .absolute()
                    .top(px(8.))
                    .right(px(8.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(32.))
                    .rounded_full()
                    .cursor_pointer()
                    .tab_index(0)
                    .bg(Theme::with_alpha(gpui::rgb(0x000000), 0.5))
                    .hover(|style| style.bg(Theme::with_alpha(gpui::rgb(0x000000), 0.7)))
                    .child(
                        svg()
                            .path("icons/circle-x.svg")
                            .size(px(16.))
                            .text_color(gpui::white()),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        this.edit_project(
                            |project| {
                                project.background.source = BackgroundSource::Image { path: None };
                                true
                            },
                            window,
                            cx,
                        );
                        this.ensure_background_image(window, cx);
                    })),
            )
            .into_any_element()
    }

    fn render_color_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme;
        let current = match &self.project.background.source {
            BackgroundSource::Color { value, alpha } => Some((*value, *alpha)),
            _ => None,
        };

        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(self.render_rgb_input(
                HexTarget::BackgroundColor,
                current.map_or(DEFAULT_GRADIENT_FROM, |(value, _)| value),
            ))
            .child(
                div().flex().flex_row().flex_wrap().gap(px(8.)).children(
                    BACKGROUND_COLORS
                        .iter()
                        .enumerate()
                        .filter_map(|(index, hex)| {
                            let rgba = hex_to_rgb(hex)?;
                            let value = [rgba[0] as u16, rgba[1] as u16, rgba[2] as u16];
                            let alpha = rgba[3];
                            let selected = current == Some((value, alpha));
                            Some(
                                div()
                                    .id(("screenshot-bg-color", index))
                                    .size(px(32.))
                                    .rounded(px(8.))
                                    .overflow_hidden()
                                    .cursor_pointer()
                                    .tab_index(0)
                                    .when(selected, |this| {
                                        this.border_2().border_color(theme.foreground)
                                    })
                                    .when(!selected, |this| {
                                        this.border_2().border_color(gpui::transparent_black())
                                    })
                                    // The transparent swatch reads as a
                                    // checkerboard, not as nothing.
                                    .when(alpha == 0, |this| this.children(mini_checker()))
                                    .when(alpha != 0, |this| this.bg(color_to_hsla(value)))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.edit_project(
                                            move |project| {
                                                project.background.source =
                                                    BackgroundSource::Color { value, alpha };
                                                true
                                            },
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                        }),
                ),
            )
            .into_any_element()
    }

    fn render_gradient_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme;
        if matches!(
            self.project.background.source,
            BackgroundSource::AnimatedGradient { .. }
        ) {
            return div()
                .text_size(px(12.))
                .text_color(theme.muted_foreground)
                .child(t!("Animated Gradient is rendered as a still image for screenshots. Choose another background to replace it."))
                .into_any_element();
        }
        let (from, to, angle) = match &self.project.background.source {
            BackgroundSource::Gradient {
                from, to, angle, ..
            } => (*from, *to, *angle),
            _ => (DEFAULT_GRADIENT_FROM, DEFAULT_GRADIENT_TO, 90),
        };

        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(20.))
                    .child(self.render_rgb_input(HexTarget::GradientFrom, from))
                    .child(self.render_rgb_input(HexTarget::GradientTo, to)),
            )
            .child(
                div().flex().flex_row().flex_wrap().gap(px(8.)).children(
                    GRADIENT_PRESETS
                        .iter()
                        .enumerate()
                        .map(|(index, (preset_from, preset_to))| {
                            let (preset_from, preset_to) = (*preset_from, *preset_to);
                            let selected = (from, to) == (preset_from, preset_to);
                            div()
                                .id(("screenshot-bg-gradient", index))
                                .size(px(32.))
                                .rounded(px(8.))
                                .cursor_pointer()
                                .tab_index(0)
                                .when(selected, |this| {
                                    this.border_2().border_color(theme.foreground)
                                })
                                .when(!selected, |this| {
                                    this.border_2().border_color(gpui::transparent_black())
                                })
                                .bg(linear_gradient(
                                    f32::from(angle),
                                    linear_color_stop(color_to_hsla(preset_from), 0.),
                                    linear_color_stop(color_to_hsla(preset_to), 1.),
                                ))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.edit_project(
                                        move |project| {
                                            project.background.source =
                                                BackgroundSource::Gradient {
                                                    from: preset_from,
                                                    to: preset_to,
                                                    angle,
                                                    noise_intensity: None,
                                                    noise_scale: None,
                                                    animated: None,
                                                    animation_speed: None,
                                                };
                                            Self::ensure_padding_for_background(project);
                                            true
                                        },
                                        window,
                                        cx,
                                    );
                                }))
                        }),
                ),
            )
            .into_any_element()
    }

    fn render_background_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme;
        let tab_content = match self.bg_tab {
            BgTab::Wallpaper => self.render_wallpaper_tab(cx),
            BgTab::Image => self.render_image_tab(cx),
            BgTab::Color => self.render_color_tab(cx),
            BgTab::Gradient => self.render_gradient_tab(cx),
        };
        let source = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(self.render_bg_tabs(cx))
            .child(editor_sidebar::dashed_divider(theme.border.into()))
            .child(tab_content)
            .into_any_element();
        let blur = self
            .slider_row(t!("Background blur"), StyleSlider::Blur, "%", cx)
            .into_any_element();
        self.inspector_body(
            "screenshot-background-scroll",
            div()
                .flex()
                .flex_col()
                .gap(px(18.))
                .child(self.group(InspectorGroup::Source, source, cx))
                .child(self.group(InspectorGroup::Blur, blur, cx)),
        )
    }

    fn render_screen_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let layout = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(self.slider_row(t!("Padding"), StyleSlider::Padding, "px", cx))
            .child(self.render_rounding_controls(cx))
            .into_any_element();
        self.inspector_body(
            "screenshot-screen-scroll",
            div()
                .flex()
                .flex_col()
                .gap(px(18.))
                .child(self.group(InspectorGroup::Layout, layout, cx))
                .child(self.group(InspectorGroup::Shadow, self.render_shadow_controls(cx), cx))
                .child(self.group(InspectorGroup::Border, self.render_border_controls(cx), cx)),
        )
    }

    fn render_rounding_controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme;
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(self.slider_row(t!("Rounding"), StyleSlider::Rounding, "px", cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_size(px(10.4))
                            .text_color(theme.muted_foreground)
                            .child(t!("Corner style")),
                    )
                    .child(
                        self.anchored(
                            Anchor::CornerStyle,
                            div()
                                .id("screenshot-corner-style")
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.))
                                .px(px(8.))
                                .w_full()
                                .h(px(32.))
                                .rounded(px(8.))
                                .cursor_pointer()
                                .tab_index(0)
                                .bg(theme.secondary)
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(14.))
                                        .text_color(theme.foreground)
                                        .child(self.corner_style_label()),
                                )
                                .child(
                                    svg()
                                        .path("icons/chevron-down.svg")
                                        .size(px(16.))
                                        .flex_shrink_0()
                                        .text_color(theme.foreground),
                                )
                                .on_click(cx.listener(|this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.toggle_menu(
                                        MenuKind::CornerStyle,
                                        Anchor::CornerStyle,
                                        window,
                                        cx,
                                    );
                                })),
                        ),
                    ),
            )
            .into_any_element()
    }

    fn render_shadow_controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme;
        let open = self.shadow_advanced.is_open();
        let body = div()
            .mt(px(16.))
            .flex()
            .flex_col()
            .gap(px(24.))
            .font_weight(FontWeight::MEDIUM)
            .child(ui::Field::plain(&theme, t!("Size")).child(self.slider(
                StyleSlider::ShadowSize,
                None,
                cx,
            )))
            .child(ui::Field::plain(&theme, t!("Opacity")).child(self.slider(
                StyleSlider::ShadowOpacity,
                None,
                cx,
            )))
            .child(ui::Field::plain(&theme, t!("Blur")).child(self.slider(
                StyleSlider::ShadowBlur,
                None,
                cx,
            )))
            .into_any_element();

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(self.slider_row(t!("Shadow"), StyleSlider::Shadow, "%", cx))
            .child(
                div()
                    .w_full()
                    .child(
                        div()
                            .id("screenshot-shadow-advanced")
                            .tab_index(0)
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.))
                            .w_full()
                            .cursor_pointer()
                            .tab_index(0)
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.foreground)
                            .hover(|style| style.text_color(theme.muted_foreground))
                            .child(t!("Advanced shadow settings"))
                            .child(
                                svg()
                                    .path("icons/chevron-down.svg")
                                    .size(px(20.))
                                    .text_color(theme.foreground)
                                    .when(open, |this| {
                                        this.with_transformation(gpui::Transformation::rotate(
                                            gpui::radians(std::f32::consts::PI),
                                        ))
                                    }),
                            )
                            .on_click(cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.shadow_advanced.toggle();
                                this.animate_collapsibles(window, cx);
                            })),
                    )
                    .child(editor_sidebar::collapsible(
                        &self.shadow_advanced,
                        body,
                        cx.reduce_motion(),
                    )),
            )
            .into_any_element()
    }

    fn render_border_controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme;
        let enabled = self
            .project
            .background
            .border
            .as_ref()
            .is_some_and(|border| border.enabled);
        let color = self
            .project
            .background
            .border
            .as_ref()
            .map_or(BORDER_FALLBACK.color, |border| border.color);

        let body = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                ui::Field::plain(&theme, t!("Width"))
                    .icon("icons/maximize-2.svg")
                    .icon_size(px(16.))
                    .child(self.slider(StyleSlider::BorderWidth, None, cx)),
            )
            .child(
                ui::Field::plain(&theme, t!("Color"))
                    .icon("icons/image.svg")
                    .icon_size(px(16.))
                    .child(self.render_rgb_input(HexTarget::BorderColor, color)),
            )
            .child(
                ui::Field::plain(&theme, t!("Opacity"))
                    .icon("icons/shadow.svg")
                    .icon_size(px(16.))
                    .child(self.slider(StyleSlider::BorderOpacity, None, cx)),
            )
            .into_any_element();

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.muted_foreground)
                            .child(t!("Show border")),
                    )
                    .child(
                        ui::Toggle::plain(&theme, "screenshot-border-toggle", enabled).on_click(
                            cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.border_body.set_open(!enabled);
                                this.animate_collapsibles(window, cx);
                                this.edit_project(
                                    move |project| {
                                        let border = project
                                            .background
                                            .border
                                            .get_or_insert(BORDER_FALLBACK);
                                        border.enabled = !enabled;
                                        true
                                    },
                                    window,
                                    cx,
                                );
                            }),
                        ),
                    ),
            )
            .child(editor_sidebar::collapsible(
                &self.border_body,
                body,
                cx.reduce_motion(),
            ))
            .into_any_element()
    }

    fn render_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (kind, state) = self.menu.as_ref()?;
        let items = self.menu_items(*kind);
        Some(
            ui::Menu::plain(&self.theme, "screenshot-menu", items, state)
                .min_width(px(200.))
                .on_select(cx.listener(|this, index: &usize, window, cx| {
                    this.commit_menu(*index, window, cx);
                }))
                .on_dismiss(cx.listener(|this, _, _window, cx| {
                    this.menu = None;
                    cx.notify();
                }))
                .into_any_element(),
        )
    }

    // -- Preview ----------------------------------------------------------------

    /// `Preview.tsx:467-794`.
    fn render_preview(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let geometry = self.preview_geometry();
        let frame = self.frame.clone();
        let checker = self.checker.clone();
        let area_cell = self.preview_area.clone();
        let viewport_cell = self.viewport.clone();
        let entity = cx.entity().downgrade();
        let zoom = self.zoom;
        let panning = self.panning.is_some();
        let image_rect = annotations::image_rect(
            (self.frame_size.0 as f64, self.frame_size.1 as f64),
            self.image_size
                .map(|(width, height)| (width as f64, height as f64)),
            self.project.background.padding,
            self.project.background.crop.as_ref(),
            self.project.aspect_ratio.as_ref(),
        );

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .bg(if theme.is_dark() {
                theme.card
            } else {
                theme.background
            })
            .child(
                div()
                    .id("screenshot-preview-area")
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .overflow_hidden()
                    .when(panning, |this| this.cursor(gpui::CursorStyle::ClosedHand))
                    .when(!panning, |this| this.cursor(gpui::CursorStyle::OpenHand))
                    // The checkerboard, and the area's own measurement. Both
                    // come off one canvas: prepaint writes the rect the layout
                    // maths reads next frame, paint tiles the cached tile.
                    .child(
                        canvas(
                            move |bounds, _window, cx| {
                                if area_cell.get() != Some(bounds) {
                                    area_cell.set(Some(bounds));
                                    if let Some(entity) = entity.upgrade() {
                                        cx.defer(move |cx| {
                                            entity.update(cx, |_, cx| cx.notify());
                                        });
                                    }
                                }
                                bounds
                            },
                            move |_, bounds, window, _cx| {
                                let Some(tile) = checker.clone() else {
                                    return;
                                };
                                paint_checkerboard(window, bounds, tile);
                            },
                        )
                        .absolute()
                        .size_full(),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            this.preview_mouse_down(event, window, cx);
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            this.preview_mouse_down(event, window, cx);
                        }),
                    )
                    .on_scroll(cx.listener(|this, event: &gpui::ScrollEvent, window, cx| {
                        this.preview_wheel(event, window, cx);
                    }))
                    .on_drop(
                        cx.listener(|this, paths: &gpui::ExternalPaths, window, cx| {
                            this.drop_image_files(paths, window, cx);
                        }),
                    )
                    .on_pinch(cx.listener(|this, event: &gpui::PinchEvent, window, cx| {
                        this.preview_pinch(event, window, cx);
                    }))
                    .children(match (&self.error, frame, geometry) {
                        (Some(message), _, _) => Some(
                            div()
                                .text_size(px(13.))
                                .text_color(theme.muted_foreground)
                                .child(message.clone())
                                .into_any_element(),
                        ),
                        (None, Some(frame), Some(geometry)) => Some(
                            // The `size`d viewport, centred, with the content
                            // wrapper placed inside it (`Preview.tsx:700-788`).
                            div()
                                .relative()
                                .w(px(geometry.size.0))
                                .h(px(geometry.size.1))
                                .child(
                                    canvas(
                                        move |bounds, _window, _cx| viewport_cell.set(Some(bounds)),
                                        |_, _, _, _| {},
                                    )
                                    .absolute()
                                    .size_full(),
                                )
                                .child(
                                    div()
                                        .absolute()
                                        .left(px(geometry.content.0))
                                        .top(px(geometry.content.1))
                                        .w(px(geometry.scaled.0))
                                        .h(px(geometry.scaled.1))
                                        .overflow_hidden()
                                        .rounded(px(4.))
                                        // `imageShadow()` -- dropped past 100%,
                                        // where the picture is bigger than its
                                        // viewport and the shadow would smear.
                                        .when(zoom <= 1., |this| {
                                            this.shadow(vec![
                                                gpui::BoxShadow {
                                                    color: Theme::with_alpha(
                                                        gpui::rgb(0x000000),
                                                        0.15,
                                                    ),
                                                    offset: gpui::point(px(0.), px(4.)),
                                                    blur_radius: px(20.),
                                                    spread_radius: px(0.),
                                                    inset: false,
                                                },
                                                gpui::BoxShadow {
                                                    color: Theme::with_alpha(
                                                        gpui::rgb(0x000000),
                                                        0.10,
                                                    ),
                                                    offset: gpui::point(px(0.), px(2.)),
                                                    blur_radius: px(8.),
                                                    spread_radius: px(0.),
                                                    inset: false,
                                                },
                                            ])
                                        })
                                        .child(img(frame).size_full())
                                        .children(self.render_annotation_layer(
                                            geometry.scaled,
                                            image_rect,
                                            cx,
                                        )),
                                )
                                .into_any_element(),
                        ),
                        // `fallback={<div class="text-gray-11">Loading
                        // preview...</div>}` (`Preview.tsx:503`).
                        (None, _, _) => Some(
                            div()
                                .text_size(px(13.))
                                .text_color(theme.muted_foreground)
                                .child(t!("Loading preview..."))
                                .into_any_element(),
                        ),
                    }),
            )
    }

    // -- Toasts -----------------------------------------------------------------

    fn render_toasts(&self) -> Option<AnyElement> {
        if self.toasts.is_empty() {
            return None;
        }
        let theme = self.theme;
        Some(
            div()
                .absolute()
                .right(px(16.))
                .bottom(px(16.))
                .flex()
                .flex_col()
                .items_end()
                .gap(px(8.))
                .children(self.toasts.iter().map(|toast| {
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .px(px(12.))
                        .py(px(10.))
                        .rounded(px(15.))
                        .border_1()
                        .border_color(theme.card)
                        .bg(theme.background)
                        .text_size(px(16.))
                        .text_color(match toast.kind {
                            ToastKind::Loading => theme.muted_foreground,
                            _ => theme.foreground,
                        })
                        .child(match toast.kind {
                            ToastKind::Success => svg()
                                .path("icons/check.svg")
                                .size(px(16.))
                                .flex_shrink_0()
                                .text_color(theme.success_text)
                                .into_any_element(),
                            ToastKind::Error => svg()
                                .path("icons/x.svg")
                                .size(px(16.))
                                .flex_shrink_0()
                                .text_color(theme.danger_text)
                                .into_any_element(),
                            ToastKind::Loading => div()
                                .size(px(10.))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(theme.muted_foreground)
                                .into_any_element(),
                        })
                        .child(toast.message.clone())
                }))
                .into_any_element(),
        )
    }

    fn render_skeleton(&self, window: &Window) -> impl IntoElement {
        let theme = self.theme;
        let block = move |width: f32| {
            div()
                .h(px(24.))
                .w(px(width))
                .flex_none()
                .rounded(px(6.))
                .bg(Hsla::from(theme.editor.ctl_hover))
        };
        let title = editor_chrome::title_bar(
            theme,
            window,
            false,
            vec![block(160.).into_any_element()],
            editor_chrome::title_bar_group()
                .gap(px(8.))
                .child(block(24.))
                .child(block(24.))
                .child(block(72.))
                .child(block(64.))
                .into_any_element(),
        );
        div().size_full().flex().flex_col().child(title).child(
            div()
                .flex()
                .flex_row()
                .flex_1()
                .min_h_0()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .bg(Hsla::from(theme.editor.card))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.))
                                .h(px(TOOLBAR_HEIGHT))
                                .px(px(8.))
                                .child(block(96.))
                                .child(block(64.))
                                .child(div().flex_1())
                                .children((0..7).map(|_| block(24.)))
                                .child(div().flex_1()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_h_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(theme.preview)
                                .child(spinning_logo(&theme)),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.))
                                .h(px(STATUS_BAR_HEIGHT))
                                .px(px(8.))
                                .child(block(120.)),
                        ),
                )
                .child(
                    div()
                        .w(px(editor_chrome::INSPECTOR_WIDTH))
                        .h_full()
                        .flex_none()
                        .border_l_1()
                        .border_color(theme.border)
                        .bg(theme.background),
                ),
        )
    }
}

impl Render for ScreenshotEditorWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_appearance(window, cx);
        self.sync_hex_inputs(window, cx);
        self.sync_annotation_inputs(window, cx);
        self.sync_crop_dialog_container(window);
        self.sync_crop_field_inputs(window, cx);
        let theme = self.theme;

        let root = div()
            .id("screenshot-editor-root")
            .track_focus(&self.focus)
            .key_context("ScreenshotEditor")
            .on_action(cx.listener(
                |this, _: &crate::command_palette::view::Toggle, window, cx| {
                    this.toggle_palette(window, cx);
                },
            ))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                this.on_key(event, window, cx);
            }))
            // Key-up only matters to the crop dialog's held-arrow nudge.
            .on_key_up(cx.listener(|this, event: &gpui::KeyUpEvent, _window, cx| {
                this.crop_dialog_key_up(event, cx);
            }))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .font_family(crate::theme::ui_font())
            .font_weight(FontWeight::MEDIUM)
            .bg(if theme.is_dark() {
                theme.background
            } else {
                theme.card
            })
            .text_color(theme.foreground);

        if !self.ready {
            return root.child(self.render_skeleton(window));
        }

        root.child(self.render_title_bar(window, cx))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .bg(Hsla::from(theme.editor.card))
                            .child(self.render_preview_toolbar(cx))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_1()
                                    .min_h_0()
                                    .child(self.render_preview(cx)),
                            )
                            .child(self.render_status_bar(cx)),
                    )
                    .child(self.render_inspector(cx)),
            )
            .children(self.render_annotation_overlays(window, cx))
            .children(self.render_menu(cx))
            // The crop dialog is a modal over everything except the toasts
            // (`solid-toast` floats over Kobalte's dialog too).
            .children(self.render_crop_dialog_overlay(cx))
            .children(self.render_crop_dialog_drag_layer(cx))
            .children(self.render_toasts())
            .children(self.palette.view())
            .when_some(self.active_slider, |root, slider| {
                root.child(ui::Slider::drag_layer(
                    "screenshot-slider-drag",
                    cx.listener(move |this, event: &MouseMoveEvent, window, cx| {
                        this.apply_slider(slider, event.position, window, cx);
                    }),
                    cx.listener(|this, _: &MouseUpEvent, _window, cx| {
                        this.end_slider(cx);
                    }),
                ))
            })
            .when_some(self.panning.map(|drag| drag.button), |root, button| {
                root.child(ui::Slider::drag_layer_for(
                    "screenshot-pan-drag",
                    button,
                    cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                        this.preview_mouse_move(event, window, cx);
                    }),
                    cx.listener(|this, _: &MouseUpEvent, window, cx| {
                        this.preview_mouse_up(window, cx);
                    }),
                ))
            })
    }
}

// ---------------------------------------------------------------------------
// Chrome helpers
// ---------------------------------------------------------------------------

/// `<div class="w-px h-N bg-gray-4 mx-1" />`.
fn divider(theme: &Theme, height: f32) -> impl IntoElement {
    div()
        .w(px(1.))
        .h(px(height))
        .mx(px(4.))
        .flex_shrink_0()
        .bg(theme.secondary_hover)
}

/// `Tooltip`'s `kbd` prop (`components/Tooltip.tsx`). `ui::EditorButton`'s own
/// `tooltip` builder carries a label only, so a trigger that needs key chips
/// wears the tooltip on a wrapper instead.
fn kbd_tooltip(
    theme: &Theme,
    label: &'static str,
    keys: &'static [&'static str],
    child: impl IntoElement,
) -> gpui::Stateful<gpui::Div> {
    let theme = *theme;
    div()
        // gpui hangs tooltips off `StatefulInteractiveElement`, so the wrapper
        // needs an id of its own; the label is unique across the chrome.
        .id(gpui::SharedString::from(format!("{label}-tooltip")))
        .flex_shrink_0()
        .child(child)
        .tooltip_show_delay(ui::TOOLTIP_SHOW_DELAY)
        .tooltip(move |_window, cx| ui::Tooltip::new(&theme, tr(label)).keys(keys).view(cx))
}

fn tool_button(
    theme: &Theme,
    id: impl Into<gpui::ElementId>,
    icon: &'static str,
    label: &'static str,
    shortcut: &'static str,
    active: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let theme = *theme;
    let label: gpui::SharedString = label.into();
    let shortcut: gpui::SharedString = shortcut.into();
    div()
        .id(id.into())
        .flex()
        .items_center()
        .justify_center()
        .size(px(32.))
        .flex_shrink_0()
        .rounded(px(8.))
        .cursor_pointer()
        .tab_index(0)
        .focus_visible(move |style| style.border_1().border_color(theme.ring))
        .when(active, |this| this.bg(theme.selection))
        .when(!active, |this| {
            this.hover(|style| style.bg(theme.secondary))
        })
        .child(svg().path(icon).size(px(16.)).text_color(if active {
            theme.selection_foreground
        } else {
            theme.muted_foreground
        }))
        .tooltip_show_delay(ui::TOOLTIP_SHOW_DELAY)
        .tooltip(move |_window, cx| {
            ui::Tooltip::new(&theme, label.clone())
                .keys([shortcut.clone()])
                .view(cx)
        })
        .on_click(on_click)
}

/// The transparent swatch's mini checkerboard -- four 16px quarters, which is
/// what the CSS pattern reduces to at `size-8`.
fn mini_checker() -> Vec<AnyElement> {
    let light: Hsla = gpui::white();
    let dark: Hsla = gpui::rgb(0xf0f0f0).into();
    [
        (0., 0., light),
        (16., 0., dark),
        (0., 16., dark),
        (16., 16., light),
    ]
    .into_iter()
    .map(|(x, y, fill)| {
        div()
            .absolute()
            .left(px(x))
            .top(px(y))
            .size(px(16.))
            .bg(fill)
            .into_any_element()
    })
    .collect()
}

/// The skeleton's `<div class="animate-spin"><IconCapLogo /></div>`. The app
/// has no bare logo glyph -- only the full lockup -- so the wordmark would spin
/// with it; the lockup is drawn still instead, at the skeleton's opacity
/// (README deviation).
fn spinning_logo(theme: &Theme) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .justify_center()
        .opacity(0.5)
        .child(crate::logo::logo_mono(theme.border_strong.into(), 40.))
}

/// The preview's checkerboard: `background-color: white` under `#f0f0f0`
/// squares on a 20px period (`Preview.tsx:24-31`), identical in both
/// appearances because the Tauri style is hardcoded.
fn checkerboard_tile() -> Arc<RenderImage> {
    let mut tile = image::RgbaImage::new(CHECKER_TILE, CHECKER_TILE);
    for (x, y, pixel) in tile.enumerate_pixels_mut() {
        let dark = ((x / CHECKER_CELL) + (y / CHECKER_CELL)).is_multiple_of(2);
        *pixel = if dark {
            image::Rgba([240, 240, 240, 255])
        } else {
            image::Rgba([255, 255, 255, 255])
        };
    }
    crate::library::rgba_to_render_image(tile)
}

/// Tile the cached checkerboard across `bounds`. One `paint_image` per tile,
/// clipped by a content mask so the edges are cropped rather than squashed.
fn paint_checkerboard(window: &mut Window, bounds: Bounds<Pixels>, tile: Arc<RenderImage>) {
    let size = CHECKER_TILE as f32;
    let columns = (f32::from(bounds.size.width) / size).ceil() as i32;
    let rows = (f32::from(bounds.size.height) / size).ceil() as i32;
    if columns <= 0 || rows <= 0 {
        return;
    }
    window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
        for row in 0..rows {
            for column in 0..columns {
                let origin = gpui::point(
                    bounds.origin.x + px(column as f32 * size),
                    bounds.origin.y + px(row as f32 * size),
                );
                let cell = Bounds {
                    origin,
                    size: gpui::size(px(size), px(size)),
                };
                let _ = window.paint_image(
                    cell,
                    cell,
                    gpui::Corners::default(),
                    tile.clone(),
                    0,
                    false,
                );
            }
        }
    });
}

/// A stable element-id fragment per slider.
fn slider_id(slider: StyleSlider) -> &'static str {
    match slider {
        StyleSlider::Blur => "blur",
        StyleSlider::Padding => "padding",
        StyleSlider::Rounding => "rounding",
        StyleSlider::Shadow => "shadow",
        StyleSlider::ShadowSize => "shadow-size",
        StyleSlider::ShadowOpacity => "shadow-opacity",
        StyleSlider::ShadowBlur => "shadow-blur",
        StyleSlider::BorderWidth => "border-width",
        StyleSlider::BorderOpacity => "border-opacity",
        StyleSlider::Zoom => "zoom",
    }
}

/// The Image tab's `h-48` preview, at 2x.
fn decode_preview_image(path: &Path) -> Option<Arc<RenderImage>> {
    let bytes = std::fs::read(path).ok()?;
    let format = image::guess_format(&bytes).ok()?;
    let decoded = image::load_from_memory_with_format(&bytes, format).ok()?;
    let (width, height) = (decoded.width().max(1), decoded.height().max(1));
    let scale = (768. / width.max(height) as f32).min(1.);
    let scaled = if scale < 1. {
        decoded
            .thumbnail(
                ((width as f32 * scale) as u32).max(1),
                ((height as f32 * scale) as u32).max(1),
            )
            .into_rgba8()
    } else {
        decoded.into_rgba8()
    };
    Some(crate::library::rgba_to_render_image(scaled))
}

// ---------------------------------------------------------------------------
// Loading
// ---------------------------------------------------------------------------

/// Lets a config through to the still renderer only when something the
/// renderer reads has changed. Annotations are left out of the comparison
/// because the renderer never draws them: the editor paints them as gpui
/// overlays and `screenshot_export::composite` burns them into exports, so an
/// edit that only touches annotations would otherwise re-render, read back and
/// re-upload an identical full-resolution frame.
#[derive(Default)]
struct RenderInputGate {
    published: Option<Vec<u8>>,
}

impl RenderInputGate {
    fn published(project: &mut ProjectConfiguration) -> Self {
        Self {
            published: render_input_key(project),
        }
    }

    fn admit(&mut self, project: &mut ProjectConfiguration) -> bool {
        let key = render_input_key(project);
        if key.is_some() && key == self.published {
            return false;
        }
        self.published = key;
        true
    }
}

fn render_input_key(project: &mut ProjectConfiguration) -> Option<Vec<u8>> {
    let annotations = std::mem::take(&mut project.annotations);
    let key = serde_json::to_vec(&*project);
    project.annotations = annotations;
    let mut key = key.ok()?;
    key.extend(
        project
            .hidden_text_segments
            .iter()
            .flat_map(|index| index.to_le_bytes()),
    );
    Some(key)
}

fn latest_frame<T>(frame: T, frames: &flume::Receiver<T>) -> T {
    frames.drain().last().unwrap_or(frame)
}

/// Read the bundle, start the still renderer on tokio, pump frames back --
/// `load_editor_project`'s shape, without the playback half.
pub fn load_screenshot_project(
    bundle: PathBuf,
    handle: WindowHandle<ScreenshotEditorWindow>,
    cx: &mut App,
) {
    cx.spawn(async move |cx| {
        let load_bundle = bundle.clone();
        let source = cx
            .background_executor()
            .spawn(async move { load_source(&load_bundle) })
            .await;
        let source = match source {
            Ok(source) => source,
            Err(message) => {
                handle
                    .update(cx, |view, _window, cx| view.set_error(message, cx))
                    .ok();
                return;
            }
        };

        let (config_tx, config_rx) = tokio::sync::watch::channel(ConfigUpdate {
            revision: 0,
            config: source.config.clone(),
        });
        let (export_tx, export_rx) = tokio::sync::mpsc::channel(1);
        // Bounded and latest-wins like the video pump; stills only re-render
        // on edits, so it never actually fills.
        let (frame_tx, frame_rx) = flume::bounded(2);
        let (setup_tx, setup_rx) = flume::bounded(1);

        let image_size = (source.width, source.height);
        if handle
            .update(cx, |view, window, cx| {
                view.set_loaded(
                    source.pretty_name.clone(),
                    LoadedScreenshot {
                        config: source.config.clone(),
                        image_size,
                        config_tx,
                        export_tx,
                    },
                    window,
                    cx,
                )
            })
            .is_err()
        {
            return;
        }

        let attached = handle.update(cx, |view, _window, cx| {
            let running = gpui_tokio::Tokio::spawn(
                cx,
                run_still_renderer(source, config_rx, export_rx, frame_tx, setup_tx),
            );
            view.renderer = Some(cx.background_spawn(async move {
                if running.await.is_err() {
                    tracing::warn!("the screenshot renderer ended early");
                }
            }));
        });
        if attached.is_err() {
            return;
        }

        if let Ok(Err(message)) = setup_rx.recv_async().await {
            handle
                .update(cx, |view, _window, cx| view.set_error(message, cx))
                .ok();
            return;
        }

        while let Ok(frame) = frame_rx.recv_async().await {
            let (frame, revision) = latest_frame(frame, &frame_rx);
            let size = (frame.width, frame.height);
            let image = cx
                .background_executor()
                .spawn(async move { crate::editor_window::frame_image(&frame) })
                .await;
            let Some(image) = image else {
                tracing::warn!("a rendered screenshot frame could not be converted for display");
                continue;
            };
            tracing::debug!(
                revision,
                width = size.0,
                height = size.1,
                "screenshot frame"
            );
            if handle
                .update(cx, |view, window, cx| {
                    view.frame_arrived(image, size, window, cx)
                })
                .is_err()
            {
                return;
            }
        }
    })
    .detach();
}

/// `AspectRatio` derives no `PartialEq`; same discriminant comparison the
/// video editor's `aspect_ratio_eq` uses.
fn aspect_eq(
    a: &Option<frameever_project::AspectRatio>,
    b: &Option<frameever_project::AspectRatio>,
) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => std::mem::discriminant(a) == std::mem::discriminant(b),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(key: &'static str) -> gpui::KeyDownEvent {
        gpui::KeyDownEvent {
            keystroke: gpui::Keystroke::parse(key).unwrap(),
            is_held: false,
            prefer_character_input: false,
        }
    }

    #[gpui::test]
    fn keys_reach_every_inspector_page_and_tab_leaves_the_root(cx: &mut gpui::TestAppContext) {
        let bundle = tempfile::tempdir().unwrap();
        let path = bundle.path().to_path_buf();
        let (editor, cx) = cx.add_window_view(move |window, cx| {
            ScreenshotEditorWindow::new(path.clone(), window, cx)
        });
        editor.update_in(cx, |editor, window, cx| {
            editor.set_error("keyboard fixture".into(), cx);
            for (pressed, page) in [
                ("l", InspectorPage::Layers),
                ("b", InspectorPage::Background),
                ("p", InspectorPage::Screen),
                ("l", InspectorPage::Layers),
                ("h", InspectorPage::Screen),
                ("l", InspectorPage::Layers),
                ("e", InspectorPage::Screen),
            ] {
                editor.on_key(&key(pressed), window, cx);
                assert_eq!(editor.inspector_page, page, "{pressed}");
            }
            editor.selected_annotation = Some("annotation".into());
            editor.on_key(&key("b"), window, cx);
            assert_eq!(editor.selected_annotation, None);
            assert_eq!(editor.inspector_page, InspectorPage::Background);
            editor.on_key(&key("r"), window, cx);
            assert_eq!(editor.tool, Tool::Rectangle);
            editor.on_key(&key("escape"), window, cx);
            assert_eq!(editor.tool, Tool::Select);
            window.focus(&editor.focus, cx);
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("tab");
        editor.update_in(cx, |editor, window, _cx| {
            assert!(!editor.focus.is_focused(window));
        });
    }

    #[gpui::test]
    fn shortcuts_work_before_the_window_is_clicked(cx: &mut gpui::TestAppContext) {
        let bundle = tempfile::tempdir().unwrap();
        let path = bundle.path().to_path_buf();
        let (editor, cx) = cx.add_window_view(move |window, cx| {
            ScreenshotEditorWindow::new(path.clone(), window, cx)
        });
        editor.update_in(cx, |editor, _window, cx| {
            editor.set_error("keyboard fixture".into(), cx);
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("l");
        editor.update_in(cx, |editor, _window, _cx| {
            assert_eq!(editor.inspector_page, InspectorPage::Layers);
        });
    }

    #[gpui::test]
    fn deleting_waits_for_the_still_renderer_to_let_go(cx: &mut gpui::TestAppContext) {
        let bundle = tempfile::tempdir().unwrap();
        let path = bundle.path().to_path_buf();
        let (editor, cx) = cx.add_window_view(move |window, cx| {
            ScreenshotEditorWindow::new(path.clone(), window, cx)
        });
        let released = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let release = editor.update_in(cx, |editor, _window, cx| {
            let (config_tx, mut config_rx) = tokio::sync::watch::channel(ConfigUpdate {
                revision: 0,
                config: ProjectConfiguration::default(),
            });
            let renderer_released = released.clone();
            editor.config_tx = Some(config_tx);
            editor.renderer = Some(cx.background_spawn(async move {
                while config_rx.changed().await.is_ok() {}
                renderer_released.store(true, std::sync::atomic::Ordering::SeqCst);
            }));
            editor.pending_save.borrow_mut().config = Some(ProjectConfiguration::default());
            editor.prepare_for_deletion()
        });
        let release = release.expect("a loaded screenshot hands back its renderer");
        let finished = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let release_finished = finished.clone();
        let renderer_released = released.clone();
        editor.update_in(cx, |_editor, _window, cx| {
            cx.background_spawn(async move {
                release.await;
                assert!(renderer_released.load(std::sync::atomic::Ordering::SeqCst));
                release_finished.store(true, std::sync::atomic::Ordering::SeqCst);
            })
            .detach();
        });
        cx.run_until_parked();
        assert!(finished.load(std::sync::atomic::Ordering::SeqCst));
        editor.update_in(cx, |editor, _window, _cx| {
            assert!(editor.config_tx.is_none() && editor.export_tx.is_none());
            assert!(editor.pending_save.borrow().config.is_none());
        });
    }

    /// The checkerboard is one 240x240 tile of 10px cells -- an even number of
    /// cells per axis, so tiling it leaves no seam.
    #[test]
    fn saving_a_cut_moves_an_older_project_to_the_current_format() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = dir.path().join("Shot.ever");
        std::fs::create_dir_all(&bundle).unwrap();
        std::fs::write(bundle.join("frameever.json"), br#"{"formatVersion":1}"#).unwrap();

        let mut pending = PendingConfigSave {
            path: Some(bundle.clone()),
            config: Some(ProjectConfiguration::default()),
        };
        pending.flush();
        assert_eq!(frameever_utils::storage::format_version(&bundle), Some(1));

        let mut config = ProjectConfiguration::default();
        config.image_cuts.push(frameever_project::ImageCut {
            axis: frameever_project::ImageCutAxis::Rows,
            start: 1,
            length: 2,
        });
        pending.config = Some(config);
        pending.flush();
        assert_eq!(
            frameever_utils::storage::format_version(&bundle),
            Some(frameever_utils::storage::FORMAT_VERSION)
        );
        assert_eq!(
            ProjectConfiguration::load(&bundle)
                .unwrap()
                .image_cuts
                .len(),
            1
        );
    }

    #[test]
    fn the_checkerboard_tile_repeats_without_a_seam() {
        assert_eq!(CHECKER_TILE % (CHECKER_CELL * 2), 0);
    }

    #[test]
    fn the_displayed_frame_matches_unpadding_then_swapping_a_copy() {
        for (width, height) in [(1u32, 1u32), (3, 5), (7, 2), (33, 9), (1001, 3)] {
            let row_bytes = width * 4;
            for stride in [row_bytes, row_bytes + 4, row_bytes.next_multiple_of(256)] {
                let frame = RenderedFrame {
                    data: Arc::new(
                        (0..stride as usize * height as usize)
                            .map(|index| (index * 7 + index / 251) as u8)
                            .collect(),
                    ),
                    width,
                    height,
                    padded_bytes_per_row: stride,
                    frame_number: 0,
                    target_time_ns: 0,
                };
                let rgba = frameever_gpui_kernels::frame::unpad_rows(
                    &frame.data,
                    row_bytes as usize,
                    stride as usize,
                    height as usize,
                )
                .unwrap();
                let mut bgra = rgba.clone();
                frameever_gpui_kernels::frame::swap_red_blue(&mut bgra);

                let image = crate::editor_window::frame_image(&frame).unwrap();
                assert_eq!(
                    image.size(0),
                    gpui::size(
                        gpui::DevicePixels::from(width),
                        gpui::DevicePixels::from(height)
                    )
                );
                assert_eq!(image.as_bytes(0).unwrap(), bgra.as_slice());
            }
        }
    }

    #[test]
    fn only_the_newest_queued_frame_is_converted() {
        let (frame_tx, frame_rx) = flume::bounded(2);
        assert_eq!(latest_frame(1, &frame_rx), 1);
        frame_tx.send(2).unwrap();
        frame_tx.send(3).unwrap();
        assert_eq!(latest_frame(1, &frame_rx), 3);
        assert!(frame_rx.is_empty());
    }

    /// `PaddingPopover`'s guard (`context.tsx:30-42`).
    #[test]
    fn an_invisible_background_is_one_with_nothing_to_show() {
        assert!(has_no_visible_background(&BackgroundSource::Color {
            value: [255, 255, 255],
            alpha: 0
        }));
        assert!(!has_no_visible_background(&BackgroundSource::Color {
            value: [255, 255, 255],
            alpha: 255
        }));
        assert!(has_no_visible_background(&BackgroundSource::Wallpaper {
            path: None
        }));
        assert!(!has_no_visible_background(&BackgroundSource::Image {
            path: Some("/tmp/a.png".into())
        }));
    }

    /// `ensurePaddingForBackground` only fills in what is still at zero, and
    /// leaves a rounding the user already chose alone.
    #[test]
    fn choosing_a_background_seeds_padding_rounding_and_shadow() {
        let mut project = ProjectConfiguration::default();
        project.background.padding = 0.;
        project.background.rounding = 0.;
        project.background.shadow = 0.;
        ScreenshotEditorWindow::ensure_padding_for_background(&mut project);
        assert_eq!(project.background.padding, 10.);
        assert_eq!(project.background.rounding, 8.);
        assert_eq!(project.background.shadow, DEFAULT_BACKGROUND_SHADOW);

        let mut kept = ProjectConfiguration::default();
        kept.background.padding = 0.;
        kept.background.rounding = 24.;
        kept.background.shadow = 5.;
        ScreenshotEditorWindow::ensure_padding_for_background(&mut kept);
        assert_eq!(kept.background.padding, 10.);
        assert_eq!(kept.background.rounding, 24.);
        assert_eq!(kept.background.shadow, 5.);
    }

    /// `ShadowPopover.tsx:37-48`: the first drag off zero seeds the advanced
    /// block in the same edit.
    #[test]
    fn the_first_shadow_seeds_the_advanced_block() {
        let mut project = ProjectConfiguration::default();
        project.background.shadow = 0.;
        project.background.advanced_shadow = None;
        assert!(StyleSlider::Shadow.apply(&mut project, 40.));
        assert_eq!(
            project.background.advanced_shadow.map(|shadow| (
                shadow.size,
                shadow.opacity,
                shadow.blur
            )),
            Some((50., 18., 50.))
        );
    }

    /// `handlePaddingChange`: padding over an invisible background lights it up
    /// first, and padding back to zero leaves the colour alone.
    #[test]
    fn padding_over_an_invisible_background_makes_it_white() {
        let mut project = ProjectConfiguration::default();
        project.background.source = BackgroundSource::Color {
            value: [0, 0, 0],
            alpha: 0,
        };
        project.background.padding = 0.;
        assert!(StyleSlider::Padding.apply(&mut project, 20.));
        assert!(matches!(
            project.background.source,
            BackgroundSource::Color {
                value: [255, 255, 255],
                alpha: 255
            }
        ));
    }

    #[test]
    fn the_zoom_slider_never_writes_the_project() {
        let mut project = ProjectConfiguration::default();
        assert!(!StyleSlider::Zoom.apply(&mut project, 2.));
    }

    /// gpui hands AppKit's `scrollingDelta` through unchanged, and AppKit's
    /// sign convention is the DOM's negated -- so the source's `pan - delta`
    /// has to be `pan + delta` here for the content to follow the fingers.
    #[test]
    fn a_wheel_pan_carries_the_content_with_the_fingers() {
        // Fingers sweep down-right on a natural-scroll trackpad: AppKit
        // reports positive deltas, and the content moves down-right too.
        assert_eq!(wheel_pan((0., 0.), (12., 7.)), (12., 7.));
        assert_eq!(wheel_pan((100., -20.), (-4., -6.)), (96., -26.));
    }

    /// The same flip on the ctrl+wheel arm: wheel-up is DOM-negative but
    /// AppKit-positive, and either way it zooms in.
    #[test]
    fn ctrl_wheel_up_zooms_in() {
        assert!(ctrl_wheel_zoom_step(10.) > 0.);
        assert!(ctrl_wheel_zoom_step(-10.) < 0.);
        // The 8px floor keeps a gentle tick moving (`Preview.tsx:306`).
        assert_eq!(ctrl_wheel_zoom_step(1.), 8. * 0.005);
        assert_eq!(ctrl_wheel_zoom_step(-1.), -8. * 0.005);
    }

    #[test]
    fn failed_screenshot_save_keeps_edits_for_the_close_time_retry() {
        let root = tempfile::tempdir().unwrap();
        let config_path = root.path().join("project-config.json");
        let original = ProjectConfiguration::default();
        original.write(root.path()).unwrap();
        let mut edited = original.clone();
        edited.background.padding = 42.;
        let mut pending = PendingConfigSave {
            path: Some(root.path().to_path_buf()),
            config: Some(edited.clone()),
        };
        let backup = root.path().join("saved-config.json");
        std::fs::rename(&config_path, &backup).unwrap();
        std::fs::create_dir(&config_path).unwrap();

        pending.flush();
        assert!(pending.config.is_some(), "failed saves must stay pending");
        assert_eq!(
            serde_json::to_value(pending.config.as_ref().unwrap()).unwrap(),
            serde_json::to_value(&edited).unwrap()
        );

        std::fs::remove_dir(&config_path).unwrap();
        std::fs::rename(&backup, &config_path).unwrap();
        pending.flush();
        assert!(pending.config.is_none());
        let written: ProjectConfiguration =
            serde_json::from_slice(&std::fs::read(&config_path).unwrap()).unwrap();
        assert_eq!(written.background.padding, 42.);
    }

    fn new_screenshot_config() -> ProjectConfiguration {
        let mut config = ProjectConfiguration::default();
        config.background.source = BackgroundSource::Color {
            value: [255, 255, 255],
            alpha: 0,
        };
        config.background.shadow = 0.0;
        config
    }

    fn arrow(id: &str, stroke_width: f64) -> frameever_project::Annotation {
        frameever_project::Annotation {
            id: id.into(),
            annotation_type: frameever_project::AnnotationType::Arrow,
            x: 120.,
            y: 80.,
            width: 300.,
            height: 160.,
            stroke_color: "#F05656".into(),
            stroke_width,
            fill_color: "transparent".into(),
            opacity: 1.,
            rotation: 0.,
            text: None,
            mask_type: None,
            mask_level: None,
            points: None,
            number: None,
            font_size: None,
            tail: None,
            zoom: None,
            image: None,
            corner_radius: None,
        }
    }

    #[test]
    fn annotation_only_edits_never_reach_the_still_renderer() {
        let mut project = new_screenshot_config();
        let mut gate = RenderInputGate::published(&mut project);

        project.annotations.push(arrow("a", 4.));
        assert!(!gate.admit(&mut project));
        for width in 5..60 {
            project.annotations[0].stroke_width = width as f64;
            assert!(!gate.admit(&mut project));
        }
        project.annotations[0].stroke_color = "#2E7DF6".into();
        project.annotations.push(arrow("b", 8.));
        assert!(!gate.admit(&mut project));
        project.annotations.clear();
        assert!(!gate.admit(&mut project));
        assert_eq!(project.annotations.len(), 0);
    }

    #[test]
    fn renderer_inputs_still_reach_the_still_renderer() {
        let mut project = new_screenshot_config();
        project.annotations.push(arrow("a", 4.));
        let mut gate = RenderInputGate::published(&mut project);

        project.background.padding = 12.;
        assert!(gate.admit(&mut project));
        assert!(!gate.admit(&mut project));

        project.background.rounding = 8.;
        project.annotations[0].stroke_width = 9.;
        assert!(gate.admit(&mut project));
        assert_eq!(project.annotations[0].stroke_width, 9.);

        project.background.source = BackgroundSource::Color {
            value: [10, 20, 30],
            alpha: 255,
        };
        assert!(gate.admit(&mut project));

        project.hidden_text_segments.push(0);
        assert!(gate.admit(&mut project));
    }

    #[test]
    fn an_unloaded_editor_publishes_its_first_config() {
        let mut project = new_screenshot_config();
        assert!(RenderInputGate::default().admit(&mut project));
    }

    #[cfg(unix)]
    fn cpu_secs() -> f64 {
        let mut usage = std::mem::MaybeUninit::<libc::rusage>::zeroed();
        unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) };
        let usage = unsafe { usage.assume_init() };
        let secs = |time: libc::timeval| time.tv_sec as f64 + time.tv_usec as f64 / 1_000_000.0;
        secs(usage.ru_utime) + secs(usage.ru_stime)
    }

    #[cfg(windows)]
    fn cpu_secs() -> f64 {
        use windows_sys::Win32::{
            Foundation::FILETIME,
            System::Threading::{GetCurrentProcess, GetProcessTimes},
        };

        let empty = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut creation, mut exit, mut kernel, mut user) = (empty, empty, empty, empty);
        unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut creation,
                &mut exit,
                &mut kernel,
                &mut user,
            )
        };
        let secs = |time: FILETIME| {
            ((u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)) as f64
                / 10_000_000.0
        };
        secs(kernel) + secs(user)
    }

    fn synthetic_source(width: u32, height: u32) -> LoadedSource {
        let mut rgba = vec![0u8; width as usize * height as usize * 4];
        for (index, pixel) in rgba.chunks_exact_mut(4).enumerate() {
            let x = (index % width as usize) as u32;
            let y = (index / width as usize) as u32;
            pixel.copy_from_slice(&[
                (x * 255 / width) as u8,
                (y * 255 / height) as u8,
                ((x ^ y) & 0xff) as u8,
                255,
            ]);
        }
        let studio_meta = StudioRecordingMeta::SingleSegment {
            segment: frameever_project::SingleSegment {
                display: frameever_project::VideoMeta {
                    path: "original.png".into(),
                    fps: 0,
                    start_time: Some(0.0),
                    device_id: None,
                },
                camera: None,
                audio: None,
                cursor: None,
            },
        };
        let meta = RecordingMeta {
            platform: Some(frameever_project::Platform::default()),
            project_path: std::env::temp_dir().join("screenshot-annotation-bench.ever"),
            pretty_name: "bench".into(),
            inner: RecordingMetaInner::Studio(Box::new(studio_meta.clone())),
        };
        let mut config = new_screenshot_config();
        config.annotations.push(arrow("a", 4.));
        LoadedSource {
            rgba,
            width,
            height,
            pretty_name: "bench".into(),
            config,
            meta,
            studio_meta,
        }
    }

    struct DragResult {
        renders: usize,
        cpu_ms: f64,
        render_ms: Vec<f64>,
    }

    /// Drives the real `run_still_renderer` and frame pump with a 60 Hz
    /// stroke-width slider drag, publishing every tick the way `publish` did
    /// before the gate (`gated == false`) or through `RenderInputGate`.
    async fn drag_stroke_width(width: u32, height: u32, ticks: usize, gated: bool) -> DragResult {
        let source = synthetic_source(width, height);
        let mut project = source.config.clone();
        let (config_tx, config_rx) = tokio::sync::watch::channel(ConfigUpdate {
            revision: 0,
            config: project.clone(),
        });
        let (_export_tx, export_rx) = tokio::sync::mpsc::channel(1);
        let (frame_tx, frame_rx) = flume::bounded(2);
        let (setup_tx, setup_rx) = flume::bounded(1);
        tokio::spawn(run_still_renderer(
            source, config_rx, export_rx, frame_tx, setup_tx,
        ));
        setup_rx.recv_async().await.unwrap().unwrap();
        let (first, _) = frame_rx.recv_async().await.unwrap();
        assert!(crate::editor_window::frame_image(&first).is_some());

        let renders = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let render_ms = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sent_at = Arc::new(std::sync::Mutex::new(
            HashMap::<u64, std::time::Instant>::new(),
        ));
        let pump = {
            let (renders, render_ms, sent_at) =
                (renders.clone(), render_ms.clone(), sent_at.clone());
            tokio::spawn(async move {
                while let Ok((frame, revision)) = frame_rx.recv_async().await {
                    let image = tokio::task::spawn_blocking(move || {
                        crate::editor_window::frame_image(&frame)
                    })
                    .await
                    .unwrap();
                    assert!(image.is_some());
                    if let Some(sent) = sent_at.lock().unwrap().remove(&revision) {
                        render_ms
                            .lock()
                            .unwrap()
                            .push(sent.elapsed().as_secs_f64() * 1000.0);
                    }
                    renders.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
            })
        };

        let mut gate = RenderInputGate::published(&mut project);
        let mut revision = 0;
        let cpu_start = cpu_secs();
        let mut interval = tokio::time::interval(Duration::from_micros(16_667));
        for tick in 0..ticks {
            interval.tick().await;
            project.annotations[0].stroke_width = 4. + (tick % 40) as f64;
            if gated && !gate.admit(&mut project) {
                continue;
            }
            revision += 1;
            sent_at
                .lock()
                .unwrap()
                .insert(revision, std::time::Instant::now());
            config_tx
                .send(ConfigUpdate {
                    revision,
                    config: project.clone(),
                })
                .unwrap();
        }
        tokio::time::sleep(Duration::from_millis(750)).await;
        let cpu_ms = (cpu_secs() - cpu_start) * 1000.0;
        drop(config_tx);
        pump.await.unwrap();

        let render_ms = render_ms.lock().unwrap().clone();
        DragResult {
            renders: renders.load(std::sync::atomic::Ordering::Relaxed),
            cpu_ms,
            render_ms,
        }
    }

    fn median(values: &mut [f64]) -> f64 {
        if values.is_empty() {
            return 0.;
        }
        values.sort_by(f64::total_cmp);
        values[values.len() / 2]
    }

    /// `cargo test --bin frameever-gpui benchmark_annotation_slider_drag -- --ignored --nocapture`
    #[test]
    #[ignore = "GPU benchmark"]
    fn benchmark_annotation_slider_drag() {
        const TICKS: usize = 120;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        println!("| still | mode | renders | process CPU | CPU / tick | median edit-to-frame |");
        println!("| --- | --- | ---: | ---: | ---: | ---: |");
        for (width, height) in [(1920, 1080), (3024, 1964), (3840, 2160)] {
            for gated in [false, true] {
                let mut result = runtime.block_on(drag_stroke_width(width, height, TICKS, gated));
                println!(
                    "| {width}x{height} | {} | {} | {:.0} ms | {:.2} ms | {:.1} ms |",
                    if gated { "gated" } else { "main" },
                    result.renders,
                    result.cpu_ms,
                    result.cpu_ms / TICKS as f64,
                    median(&mut result.render_ms),
                );
            }
        }
    }
}
