use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};
use windows::{
    Foundation::TimeSpan,
    Win32::{
        Graphics::{
            Direct3D11::{D3D11_BOX, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D},
            Dxgi::{
                Common::{
                    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM,
                    DXGI_MODE_ROTATION, DXGI_MODE_ROTATION_IDENTITY, DXGI_MODE_ROTATION_ROTATE90,
                    DXGI_MODE_ROTATION_ROTATE180, DXGI_MODE_ROTATION_ROTATE270,
                },
                DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_UNSUPPORTED, DXGI_ERROR_WAIT_TIMEOUT,
                DXGI_OUTDUPL_FRAME_INFO, DXGI_OUTPUT_DESC, IDXGIDevice, IDXGIOutput5,
                IDXGIOutputDuplication,
            },
            Gdi::HMONITOR,
        },
        System::Performance::QueryPerformanceFrequency,
    },
    core::Interface,
};

use crate::{
    Frame, PixelFormat, StagingTexturePool,
    bridge::Bridge,
    cursor::{CursorPainter, DesktopRotation},
};

pub struct DuplicationCapturer {
    stop: Arc<AtomicBool>,
    run: Option<Box<dyn FnOnce() -> JoinHandle<()> + Send>>,
    thread: Option<JoinHandle<()>>,
}

impl DuplicationCapturer {
    pub fn new(
        monitor: HMONITOR,
        crop: Option<D3D11_BOX>,
        consumer: ID3D11Device,
        show_cursor: bool,
        mut admit: impl FnMut(TimeSpan) -> bool + Send + 'static,
        mut callback: impl FnMut(Frame) -> windows::core::Result<()> + Send + 'static,
        mut closed_callback: impl FnMut() -> windows::core::Result<()> + Send + 'static,
    ) -> windows::core::Result<Self> {
        let pixel_format = PixelFormat::R8G8B8A8Unorm;
        let bridge = Bridge::new(&consumer, pixel_format)?;
        let output = output_for(&bridge.capture_device, monitor)?;
        let (mut duplication, layout) = duplicate(&output, &bridge.capture_device, crop)?;
        let size = layout.size();
        let mut desktop = DesktopImage::new(&bridge, layout)?;
        let mut cursor = if show_cursor {
            CursorPainter::new(&bridge.capture_device)
                .inspect_err(|error| tracing::warn!(%error, "Recording without the cursor"))
                .ok()
        } else {
            None
        };
        let consumer_context = unsafe { consumer.GetImmediateContext() }?;
        let staging_pool = Arc::new(StagingTexturePool::new(consumer.clone(), pixel_format));
        let mut frequency = 0i64;
        unsafe { QueryPerformanceFrequency(&mut frequency) }?;
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = stop.clone();
        let run = move || {
            std::thread::Builder::new()
                .name("dxgi-duplication".into())
                .spawn(move || {
                    let mut presents = 0u64;
                    let mut accumulated = 0u64;
                    let mut longest_wait = std::time::Duration::ZERO;
                    let mut delivered_frames = 0u64;
                    let mut slowest_copy = std::time::Duration::ZERO;
                    let mut window = std::time::Instant::now();
                    while !thread_stop.load(Ordering::Relaxed) {
                        if window.elapsed() >= std::time::Duration::from_secs(5) {
                            tracing::debug!(
                                presents,
                                accumulated,
                                longest_wait_ms = longest_wait.as_millis() as u64,
                                delivered_frames,
                                slowest_copy_ms = slowest_copy.as_millis() as u64,
                                "Desktop duplication in the last 5 s"
                            );
                            presents = 0;
                            accumulated = 0;
                            longest_wait = std::time::Duration::ZERO;
                            delivered_frames = 0;
                            slowest_copy = std::time::Duration::ZERO;
                            window = std::time::Instant::now();
                        }
                        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
                        let mut resource = None;
                        let waiting = std::time::Instant::now();
                        let acquired =
                            unsafe { duplication.AcquireNextFrame(100, &mut info, &mut resource) };
                        longest_wait = longest_wait.max(waiting.elapsed());
                        match acquired {
                            Ok(()) => {
                                accumulated += u64::from(info.AccumulatedFrames);
                            }
                            Err(error) if error.code() == DXGI_ERROR_WAIT_TIMEOUT => continue,
                            Err(error) if error.code() == DXGI_ERROR_ACCESS_LOST => {
                                match reopen_duplication(duplication, &desktop.layout, || {
                                    duplicate(&output, &bridge.capture_device, crop)
                                }) {
                                    Ok(fresh) => {
                                        desktop.pixels = None;
                                        duplication = fresh;
                                    }
                                    Err(error) => {
                                        tracing::error!(%error, "Could not reopen desktop duplication");
                                        let _ = closed_callback();
                                        return;
                                    }
                                }
                                continue;
                            }
                            Err(error) => {
                                tracing::error!(%error, "Desktop duplication stopped");
                                let _ = closed_callback();
                                return;
                            }
                        }
                        if let Some(cursor) = cursor.as_mut()
                            && let Err(error) = cursor.update(&duplication, &info)
                        {
                            tracing::debug!(%error, "Cursor shape unavailable");
                        }
                        let delivered = (|| -> windows::core::Result<Option<Frame>> {
                            if info.LastPresentTime == 0 && info.LastMouseUpdateTime == 0 {
                                return Ok(None);
                            }
                            presents += 1;
                            let stamp = info.LastPresentTime.max(info.LastMouseUpdateTime);
                            let time = TimeSpan {
                                Duration: (stamp as i128 * 10_000_000
                                    / frequency as i128)
                                    as i64,
                            };
                            let admitted = admit(time);
                            let copy_start = std::time::Instant::now();
                            let texture = if info.LastPresentTime != 0 {
                                Some(resource.as_ref()
                                    .ok_or_else(windows::core::Error::from_thread)?
                                    .cast()?)
                            } else {
                                None
                            };
                            if !desktop.update(texture.as_ref(), admitted)? {
                                return Ok(None);
                            }
                            let slot = desktop.deliver(cursor.as_ref())?;
                            slowest_copy = slowest_copy.max(copy_start.elapsed());
                            delivered_frames += 1;
                            let ready = Some((bridge.clone(), slot.ready_at));
                            let bridge = bridge.clone();
                            Ok(Some(Frame {
                                width: size.0,
                                height: size.1,
                                pixel_format,
                                time,
                                held: None,
                                ready,
                                waited: AtomicBool::new(false),
                                texture: slot.consumer.clone(),
                                d3d_device: consumer.clone(),
                                d3d_context: consumer_context.clone(),
                                staging_pool: staging_pool.clone(),
                                recycle: Some(Box::new(move || bridge.give_back(slot))),
                            }))
                        })();
                        drop(resource);
                        let _ = unsafe { duplication.ReleaseFrame() };
                        match delivered {
                            Ok(Some(frame)) => {
                                let _ = callback(frame);
                            }
                            Ok(None) => {}
                            Err(error) if error.code() == DXGI_ERROR_UNSUPPORTED => {
                                tracing::error!(%error, "Desktop duplication surface changed");
                                let _ = closed_callback();
                                return;
                            }
                            Err(error) => tracing::warn!(%error, "Desktop duplication frame failed"),
                        }
                    }
                })
                .expect("spawn the desktop duplication thread")
        };
        Ok(Self {
            stop,
            run: Some(Box::new(run)),
            thread: None,
        })
    }

    pub fn start(&mut self) -> windows::core::Result<()> {
        if let Some(run) = self.run.take() {
            self.thread = Some(run());
        }
        Ok(())
    }

    pub fn stop(&mut self) -> windows::core::Result<()> {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        Ok(())
    }
}

impl Drop for DuplicationCapturer {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

fn image_layout(texture: &ID3D11Texture2D) -> ((u32, u32), DXGI_FORMAT) {
    let mut desc = Default::default();
    unsafe { texture.GetDesc(&mut desc) };
    ((desc.Width, desc.Height), desc.Format)
}

fn output_for(device: &ID3D11Device, monitor: HMONITOR) -> windows::core::Result<IDXGIOutput5> {
    let adapter = unsafe { device.cast::<IDXGIDevice>()?.GetAdapter() }?;
    let mut index = 0;
    while let Ok(output) = unsafe { adapter.EnumOutputs(index) } {
        if unsafe { output.GetDesc() }?.Monitor == monitor {
            return output.cast();
        }
        index += 1;
    }
    Err(windows::core::Error::new(
        windows::Win32::Foundation::E_INVALIDARG,
        "The display is not on the capture adapter",
    ))
}

fn duplicate(
    output: &IDXGIOutput5,
    device: &ID3D11Device,
    crop: Option<D3D11_BOX>,
) -> windows::core::Result<(IDXGIOutputDuplication, DesktopLayout)> {
    let duplication =
        match unsafe { output.DuplicateOutput1(device, 0, &[DXGI_FORMAT_R8G8B8A8_UNORM]) } {
            Err(error) if error.code() == DXGI_ERROR_UNSUPPORTED => {
                tracing::info!(%error, "DuplicateOutput1 unsupported, using DXGI DuplicateOutput");
                unsafe { output.DuplicateOutput(device) }?
            }
            result => result?,
        };
    let desc = unsafe { output.GetDesc() }?;
    let native = unsafe { duplication.GetDesc() };
    if native.Rotation != desc.Rotation {
        return Err(windows::core::Error::new(
            DXGI_ERROR_UNSUPPORTED,
            "Display rotation changed during duplication setup",
        ));
    }
    Ok((duplication, DesktopLayout::new(desc, crop)?))
}

fn reopen_duplication<T>(
    previous: T,
    layout: &DesktopLayout,
    open: impl FnOnce() -> windows::core::Result<(T, DesktopLayout)>,
) -> windows::core::Result<T> {
    drop(previous);
    let (fresh, next) = open()?;
    if next != *layout {
        return Err(windows::core::Error::new(
            DXGI_ERROR_UNSUPPORTED,
            "Desktop duplication layout changed",
        ));
    }
    Ok(fresh)
}

#[derive(PartialEq)]
struct DesktopLayout {
    rotation: DXGI_MODE_ROTATION,
    surface: (u32, u32),
    visible: D3D11_BOX,
    raw: D3D11_BOX,
}

impl DesktopLayout {
    fn size(&self) -> (u32, u32) {
        (
            self.visible.right - self.visible.left,
            self.visible.bottom - self.visible.top,
        )
    }

    fn new(desc: DXGI_OUTPUT_DESC, crop: Option<D3D11_BOX>) -> windows::core::Result<Self> {
        let bounds = desc.DesktopCoordinates;
        let width = bounds.right.abs_diff(bounds.left);
        let height = bounds.bottom.abs_diff(bounds.top);
        let visible = crop.unwrap_or(D3D11_BOX {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
            front: 0,
            back: 1,
        });
        let D3D11_BOX {
            left,
            top,
            right,
            bottom,
            ..
        } = visible;
        if left >= right
            || top >= bottom
            || right > width
            || bottom > height
            || visible.front != 0
            || visible.back != 1
        {
            return Err(windows::core::Error::new(
                DXGI_ERROR_UNSUPPORTED,
                "Crop outside desktop duplication surface",
            ));
        }
        let (surface, raw) = match desc.Rotation {
            DXGI_MODE_ROTATION_IDENTITY => ((width, height), visible),
            DXGI_MODE_ROTATION_ROTATE90 => (
                (height, width),
                D3D11_BOX {
                    left: top,
                    top: width - right,
                    right: bottom,
                    bottom: width - left,
                    ..visible
                },
            ),
            DXGI_MODE_ROTATION_ROTATE180 => (
                (width, height),
                D3D11_BOX {
                    left: width - right,
                    top: height - bottom,
                    right: width - left,
                    bottom: height - top,
                    ..visible
                },
            ),
            DXGI_MODE_ROTATION_ROTATE270 => (
                (height, width),
                D3D11_BOX {
                    left: height - bottom,
                    top: left,
                    right: height - top,
                    bottom: right,
                    ..visible
                },
            ),
            _ => {
                return Err(windows::core::Error::new(
                    DXGI_ERROR_UNSUPPORTED,
                    "Unknown desktop rotation",
                ));
            }
        };
        Ok(Self {
            rotation: desc.Rotation,
            surface,
            visible,
            raw,
        })
    }
}

struct DesktopPixels {
    format: DXGI_FORMAT,
    image: ID3D11Texture2D,
    rotation: Option<DesktopRotation>,
}

struct DesktopImage {
    layout: DesktopLayout,
    bridge: Arc<Bridge>,
    context: ID3D11DeviceContext,
    pixels: Option<DesktopPixels>,
}

impl DesktopImage {
    fn new(bridge: &Arc<Bridge>, layout: DesktopLayout) -> windows::core::Result<Self> {
        let context = unsafe { bridge.capture_device.GetImmediateContext() }?;
        Ok(Self {
            layout,
            bridge: bridge.clone(),
            context,
            pixels: None,
        })
    }

    fn update(
        &mut self,
        texture: Option<&ID3D11Texture2D>,
        admitted: bool,
    ) -> windows::core::Result<bool> {
        if let Some(texture) = texture {
            self.copy(texture)?;
        }
        Ok(admitted && self.pixels.is_some())
    }

    fn copy(&mut self, texture: &ID3D11Texture2D) -> windows::core::Result<()> {
        let (size, format) = image_layout(texture);
        if size != self.layout.surface
            || !matches!(
                format,
                DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM
            )
        {
            return Err(windows::core::Error::new(
                DXGI_ERROR_UNSUPPORTED,
                format!(
                    "Unexpected desktop texture {size:?} {format:?}, expected {:?}",
                    self.layout.surface
                ),
            ));
        }
        let raw = self.layout.raw;
        let pixels = match &self.pixels {
            Some(pixels) if pixels.format == format => pixels,
            _ => {
                let image = self
                    .bridge
                    .private_texture((raw.right - raw.left, raw.bottom - raw.top), format)?;
                let rotation = if self.layout.rotation == DXGI_MODE_ROTATION_IDENTITY
                    && format == DXGI_FORMAT_R8G8B8A8_UNORM
                {
                    None
                } else {
                    Some(DesktopRotation::new(
                        &self.bridge.capture_device,
                        &image,
                        self.layout.rotation,
                    )?)
                };
                tracing::debug!(?format, ?size, rotation = ?self.layout.rotation, "Desktop texture ready");
                self.pixels.insert(DesktopPixels {
                    format,
                    image,
                    rotation,
                })
            }
        };
        unsafe {
            self.context
                .CopySubresourceRegion(&pixels.image, 0, 0, 0, 0, texture, 0, Some(&raw))
        };
        Ok(())
    }

    fn deliver(
        &self,
        cursor: Option<&CursorPainter>,
    ) -> windows::core::Result<crate::bridge::Slot> {
        let pixels = self.pixels.as_ref().ok_or_else(|| {
            windows::core::Error::new(
                windows::Win32::Foundation::E_UNEXPECTED,
                "Desktop image unavailable",
            )
        })?;
        let region = self.layout.visible;
        let size = self.layout.size();
        self.bridge.render(size, |target| {
            if let Some(rotation) = &pixels.rotation {
                rotation.draw(target, size)?;
            } else {
                unsafe { self.context.CopyResource(target, &pixels.image) };
            }
            if let Some(cursor) = cursor
                && let Err(error) = cursor.paint(target, size, (region.left, region.top))
            {
                tracing::warn!(%error, "Could not draw the cursor");
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Dxgi::Common::*;

    #[test]
    fn desktop_rotation_reopens_exclusive_output_only_for_the_same_layout() {
        let output = std::sync::Mutex::new(());
        let mut desc = DXGI_OUTPUT_DESC::default();
        desc.DesktopCoordinates.right = 1920;
        desc.DesktopCoordinates.bottom = 1080;
        desc.Rotation = DXGI_MODE_ROTATION_IDENTITY;
        let layout = DesktopLayout::new(desc, None).unwrap();
        let open = |desc| {
            let guard = output
                .try_lock()
                .map_err(|_| windows::Win32::Foundation::E_INVALIDARG)?;
            Ok((guard, DesktopLayout::new(desc, None)?))
        };
        let current = output.try_lock().unwrap();
        let fresh = reopen_duplication(current, &layout, || open(desc)).unwrap();
        desc.Rotation = DXGI_MODE_ROTATION_ROTATE180;
        let error = reopen_duplication(fresh, &layout, || open(desc)).unwrap_err();
        assert_eq!(error.code(), DXGI_ERROR_UNSUPPORTED);
        assert!(output.try_lock().is_ok());
    }

    #[test]
    fn desktop_rotation_maps_visible_crop_into_native_texture() {
        let mut desc = DXGI_OUTPUT_DESC::default();
        desc.DesktopCoordinates.right = 1920;
        desc.DesktopCoordinates.bottom = 1080;
        let area = D3D11_BOX {
            left: 110,
            top: 80,
            right: 512,
            bottom: 382,
            front: 0,
            back: 1,
        };
        desc.Rotation = DXGI_MODE_ROTATION_IDENTITY;
        assert_eq!(DesktopLayout::new(desc, Some(area)).unwrap().raw, area);
        let whole = DesktopLayout::new(desc, None).unwrap().raw;
        assert_eq!((whole.right, whole.bottom), (1920, 1080));
        for rotation in [
            DXGI_MODE_ROTATION_ROTATE90,
            DXGI_MODE_ROTATION_ROTATE180,
            DXGI_MODE_ROTATION_ROTATE270,
        ] {
            desc.Rotation = rotation;
            let raw = DesktopLayout::new(desc, Some(area)).unwrap().raw;
            let expected = match rotation {
                DXGI_MODE_ROTATION_ROTATE90 => (80, 1408, 382, 1810),
                DXGI_MODE_ROTATION_ROTATE180 => (1408, 698, 1810, 1000),
                _ => (698, 110, 1000, 512),
            };
            assert_eq!((raw.left, raw.top, raw.right, raw.bottom), expected);
            let full = DesktopLayout::new(desc, None).unwrap().raw;
            assert_eq!(
                (full.right, full.bottom),
                if rotation == DXGI_MODE_ROTATION_ROTATE180 {
                    (1920, 1080)
                } else {
                    (1080, 1920)
                }
            );
        }
        desc.Rotation = DXGI_MODE_ROTATION_UNSPECIFIED;
        assert!(DesktopLayout::new(desc, None).is_err());
    }
    #[test]
    fn desktop_rotation_rejects_a_crop_outside_a_smaller_surface() {
        let mut desc = DXGI_OUTPUT_DESC::default();
        desc.Rotation = DXGI_MODE_ROTATION_IDENTITY;
        desc.DesktopCoordinates.right = 3840;
        desc.DesktopCoordinates.bottom = 2160;
        let area = D3D11_BOX {
            left: 1600,
            top: 900,
            right: 2200,
            bottom: 1300,
            front: 0,
            back: 1,
        };
        assert_eq!(DesktopLayout::new(desc, Some(area)).unwrap().raw, area);
        desc.DesktopCoordinates.right = 1920;
        desc.DesktopCoordinates.bottom = 1080;
        assert!(DesktopLayout::new(desc, Some(area)).is_err());
    }

    #[test]
    fn desktop_rotation_crops_off_center_pixels_at_desktop_resolutions() {
        let consumer = crate::bridge::tests::device();
        let bridge = Bridge::new(&consumer, PixelFormat::R8G8B8A8Unorm).unwrap();
        let device = &bridge.capture_device;
        let context = unsafe { device.GetImmediateContext() }.unwrap();
        let area = D3D11_BOX {
            left: 111,
            top: 79,
            right: 415,
            bottom: 275,
            front: 0,
            back: 1,
        };
        for (w, h) in [
            (1366, 768),
            (1920, 1080),
            (2560, 1440),
            (3440, 1440),
            (3840, 2160),
        ] {
            let pixels: Vec<u32> = (0..w * h).collect();
            let texture = bridge
                .private_texture((w, h), DXGI_FORMAT_R8G8B8A8_UNORM)
                .unwrap();
            unsafe {
                context.UpdateSubresource(&texture, 0, None, pixels.as_ptr().cast(), w * 4, 0);
            }
            for (rotation, width, height) in [
                (DXGI_MODE_ROTATION_IDENTITY, w, h),
                (DXGI_MODE_ROTATION_ROTATE90, h, w),
                (DXGI_MODE_ROTATION_ROTATE180, w, h),
                (DXGI_MODE_ROTATION_ROTATE270, h, w),
            ] {
                let mut desc = DXGI_OUTPUT_DESC::default();
                desc.DesktopCoordinates.right = width as i32;
                desc.DesktopCoordinates.bottom = height as i32;
                desc.Rotation = rotation;
                let layout = DesktopLayout::new(desc, Some(area)).unwrap();
                let mut desktop = DesktopImage::new(&bridge, layout).unwrap();
                desktop.copy(&texture).unwrap();
                let slot = desktop.deliver(None).unwrap();
                bridge.wait_ready(slot.ready_at).unwrap();
                let actual = crate::cursor::tests::read_rect(&consumer, &slot.consumer, 304, 196);
                for (i, pixel) in actual.chunks_exact(4).enumerate() {
                    let x = area.left + i as u32 % 304;
                    let y = area.top + i as u32 / 304;
                    let expected = match rotation {
                        DXGI_MODE_ROTATION_IDENTITY => y * w + x,
                        DXGI_MODE_ROTATION_ROTATE90 => (h - 1 - x) * w + y,
                        DXGI_MODE_ROTATION_ROTATE180 => w * h - 1 - (y * w + x),
                        _ => (x + 1) * w - 1 - y,
                    };
                    assert_eq!(
                        pixel,
                        expected.to_le_bytes(),
                        "{w}x{h} {rotation:?} {x},{y}"
                    );
                }
                bridge.give_back(slot);
            }
        }
    }

    #[test]
    fn pointer_only_frame_shows_the_last_desktop_update_skipped_by_cadence() {
        let consumer = crate::bridge::tests::device();
        let bridge = Bridge::new(&consumer, PixelFormat::R8G8B8A8Unorm).unwrap();
        let mut desc = DXGI_OUTPUT_DESC::default();
        desc.DesktopCoordinates.right = 8;
        desc.DesktopCoordinates.bottom = 6;
        desc.Rotation = DXGI_MODE_ROTATION_ROTATE180;
        let mut desktop =
            DesktopImage::new(&bridge, DesktopLayout::new(desc, None).unwrap()).unwrap();
        assert!(!desktop.update(None, true).unwrap());
        for (value, admitted, format) in [
            (1u32, true, DXGI_FORMAT_B8G8R8A8_UNORM),
            (2, false, DXGI_FORMAT_R8G8B8A8_UNORM),
        ] {
            let texture = bridge.private_texture((8, 6), format).unwrap();
            let pixels = [value; 48];
            unsafe {
                desktop
                    .context
                    .UpdateSubresource(&texture, 0, None, pixels.as_ptr().cast(), 32, 0)
            };
            assert_eq!(desktop.update(Some(&texture), admitted).unwrap(), admitted);
        }
        assert!(desktop.update(None, true).unwrap());
        let slot = desktop.deliver(None).unwrap();
        bridge.wait_ready(slot.ready_at).unwrap();
        let pixels = crate::cursor::tests::read_rect(&consumer, &slot.consumer, 8, 6);
        assert_eq!(pixels[0], 2);
        bridge.give_back(slot);
    }

    #[test]
    fn desktop_rotation_preserves_every_pixel_and_the_pointer_on_the_gpu() {
        use crate::cursor::tests::{read_rect, red_cursor};

        let consumer = crate::bridge::tests::device();
        let bridge = Bridge::new(&consumer, PixelFormat::R8G8B8A8Unorm).unwrap();
        let device = &bridge.capture_device;
        let context = unsafe { device.GetImmediateContext() }.unwrap();
        let cursor = red_cursor(device, (3, 2));
        let mut desc = DXGI_OUTPUT_DESC::default();
        desc.DesktopCoordinates.left = -8;
        desc.DesktopCoordinates.bottom = 6;
        let area = D3D11_BOX {
            left: 1,
            top: 1,
            right: 7,
            bottom: 5,
            front: 0,
            back: 1,
        };
        for format in [DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_B8G8R8A8_UNORM] {
            let mut pixels: Vec<u32> = (0..48)
                .map(|value| {
                    if format == DXGI_FORMAT_B8G8R8A8_UNORM {
                        value << 16
                    } else {
                        value
                    }
                })
                .collect();
            let (mut w, mut h) = (8, 6);
            for rotation in [
                DXGI_MODE_ROTATION_IDENTITY,
                DXGI_MODE_ROTATION_ROTATE90,
                DXGI_MODE_ROTATION_ROTATE180,
                DXGI_MODE_ROTATION_ROTATE270,
            ] {
                desc.Rotation = rotation;
                let texture = bridge.private_texture((w, h), format).unwrap();
                unsafe {
                    context.UpdateSubresource(&texture, 0, None, pixels.as_ptr().cast(), w * 4, 0)
                };
                for crop in [
                    None,
                    Some(area),
                    Some(D3D11_BOX {
                        left: 4,
                        top: 4,
                        right: 8,
                        bottom: 6,
                        ..area
                    }),
                ] {
                    let layout = DesktopLayout::new(desc, crop).unwrap();
                    let r = layout.visible;
                    let mut desktop = DesktopImage::new(&bridge, layout).unwrap();
                    if crop.is_none() {
                        let wrong = bridge.private_texture((h, w), format).unwrap();
                        assert_eq!(
                            desktop.copy(&wrong).unwrap_err().code(),
                            DXGI_ERROR_UNSUPPORTED
                        );
                    }
                    desktop.copy(&texture).unwrap();
                    for pointer in [None, Some(&cursor), None] {
                        let slot = desktop.deliver(pointer).unwrap();
                        bridge.wait_ready(slot.ready_at).unwrap();
                        let actual = read_rect(
                            &consumer,
                            &slot.consumer,
                            r.right - r.left,
                            r.bottom - r.top,
                        );
                        let mut expected = Vec::new();
                        for y in r.top..r.bottom {
                            for x in r.left..r.right {
                                if pointer.is_some() && (3..5).contains(&x) && (2..4).contains(&y) {
                                    expected.extend([255, 0, 0, 255]);
                                } else {
                                    expected.extend((y * 8 + x).to_le_bytes());
                                }
                            }
                        }
                        assert_eq!(actual, expected, "{rotation:?} {format:?} {r:?}");
                        bridge.give_back(slot);
                    }
                }
                pixels = (0..w * h)
                    .map(|i| pixels[((i % h) * w + w - 1 - i / h) as usize])
                    .collect();
                (w, h) = (h, w);
            }
        }
    }
}
