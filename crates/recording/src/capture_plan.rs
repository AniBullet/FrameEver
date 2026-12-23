use crate::capture_engine::CaptureEngine;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum PlannedTarget {
    Display { refresh_hz: Option<f64> },
    AreaAcrossDisplays,
    Window,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CaptureApi {
    DesktopDuplication,
    GraphicsCapture,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GraphicsCaptureSupport {
    pub min_update_interval: bool,
    pub hidden_border: bool,
    pub hidden_cursor: bool,
}

impl GraphicsCaptureSupport {
    pub fn detect() -> Self {
        Self {
            min_update_interval: scap_direct3d::Settings::can_min_update_interval()
                .unwrap_or(false),
            hidden_border: scap_direct3d::Settings::can_is_border_required().unwrap_or(false),
            hidden_cursor: scap_direct3d::Settings::can_is_cursor_capture_enabled()
                .unwrap_or(false),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CapturePlan {
    pub engine: CaptureEngine,
    pub apis: &'static [CaptureApi],
    pub own_capture_device: bool,
    pub min_update_interval: Option<Duration>,
    pub border_required: Option<bool>,
    pub cursor_captured: Option<bool>,
    pub keep_composing: bool,
    pub smooth_encoding: bool,
}

impl CapturePlan {
    pub fn new(
        engine: CaptureEngine,
        target: PlannedTarget,
        fps: u32,
        show_cursor: bool,
        support: GraphicsCaptureSupport,
    ) -> Self {
        let smooth = engine == CaptureEngine::Smooth;
        let one_display = matches!(target, PlannedTarget::Display { .. });
        let interval = match target {
            PlannedTarget::Display {
                refresh_hz: Some(refresh_hz),
            } => wgc_min_update_interval(fps, refresh_hz),
            _ if smooth => Duration::from_secs_f64(0.5 / f64::from(fps.max(1))),
            _ => EVERY_COMPOSITOR_UPDATE,
        };
        Self {
            engine,
            apis: if smooth && one_display {
                &[CaptureApi::DesktopDuplication, CaptureApi::GraphicsCapture]
            } else {
                &[CaptureApi::GraphicsCapture]
            },
            own_capture_device: smooth && target != PlannedTarget::Window,
            min_update_interval: support.min_update_interval.then_some(interval),
            border_required: support.hidden_border.then_some(false),
            cursor_captured: support.hidden_cursor.then_some(show_cursor),
            keep_composing: smooth,
            smooth_encoding: smooth,
        }
    }
}

pub(crate) const EVERY_COMPOSITOR_UPDATE: Duration = Duration::from_millis(1);

pub(crate) fn wgc_min_update_interval(fps: u32, refresh_hz: f64) -> Duration {
    let fps = f64::from(fps.max(1));
    if !refresh_hz.is_finite() || refresh_hz < fps * 0.98 {
        return EVERY_COMPOSITOR_UPDATE;
    }
    let ratio = refresh_hz / fps;
    let whole = ratio.round();
    if (ratio - whole).abs() > 0.02 * whole || whole < 2.0 {
        return EVERY_COMPOSITOR_UPDATE;
    }
    Duration::from_secs_f64((whole - 0.5) / refresh_hz)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVERYTHING: GraphicsCaptureSupport = GraphicsCaptureSupport {
        min_update_interval: true,
        hidden_border: true,
        hidden_cursor: true,
    };
    const NOTHING: GraphicsCaptureSupport = GraphicsCaptureSupport {
        min_update_interval: false,
        hidden_border: false,
        hidden_cursor: false,
    };
    const DISPLAY: PlannedTarget = PlannedTarget::Display {
        refresh_hz: Some(120.0),
    };
    const LOST_DISPLAY: PlannedTarget = PlannedTarget::Display { refresh_hz: None };
    const DUPLICATION_FIRST: &[CaptureApi] =
        &[CaptureApi::DesktopDuplication, CaptureApi::GraphicsCapture];
    const GRAPHICS_ONLY: &[CaptureApi] = &[CaptureApi::GraphicsCapture];

    #[test]
    fn every_target_and_engine_has_one_written_down_plan() {
        use CaptureEngine::{Classic, Smooth};
        use PlannedTarget::{AreaAcrossDisplays, Window};
        let every_second_refresh = 1.5 / 120.0;
        let twice_a_frame = 0.5 / 60.0;
        for (engine, target, apis, own_device, interval) in [
            (
                Smooth,
                DISPLAY,
                DUPLICATION_FIRST,
                true,
                every_second_refresh,
            ),
            (Smooth, LOST_DISPLAY, DUPLICATION_FIRST, true, twice_a_frame),
            (
                Smooth,
                AreaAcrossDisplays,
                GRAPHICS_ONLY,
                true,
                twice_a_frame,
            ),
            (Smooth, Window, GRAPHICS_ONLY, false, twice_a_frame),
            (Classic, DISPLAY, GRAPHICS_ONLY, false, every_second_refresh),
            (Classic, LOST_DISPLAY, GRAPHICS_ONLY, false, 0.001),
            (Classic, AreaAcrossDisplays, GRAPHICS_ONLY, false, 0.001),
            (Classic, Window, GRAPHICS_ONLY, false, 0.001),
        ] {
            for show_cursor in [true, false] {
                let expected = CapturePlan {
                    engine,
                    apis,
                    own_capture_device: own_device,
                    min_update_interval: Some(Duration::from_secs_f64(interval)),
                    border_required: Some(false),
                    cursor_captured: Some(show_cursor),
                    keep_composing: engine == Smooth,
                    smooth_encoding: engine == Smooth,
                };
                assert_eq!(
                    CapturePlan::new(engine, target, 60, show_cursor, EVERYTHING),
                    expected,
                    "{engine:?} {target:?}"
                );
                assert_eq!(
                    CapturePlan::new(engine, target, 60, show_cursor, NOTHING),
                    CapturePlan {
                        min_update_interval: None,
                        border_required: None,
                        cursor_captured: None,
                        ..expected
                    },
                    "{engine:?} {target:?} on a Windows without the newer switches"
                );
            }
        }
    }
}
