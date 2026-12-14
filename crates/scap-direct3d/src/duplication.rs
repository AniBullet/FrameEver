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
            Direct3D11::{D3D11_BOX, ID3D11Device, ID3D11Texture2D},
            Dxgi::{
                Common::DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_ERROR_ACCESS_LOST,
                DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO, IDXGIDevice,
                IDXGIOutput5, IDXGIOutputDuplication,
            },
            Gdi::HMONITOR,
        },
        System::Performance::QueryPerformanceFrequency,
    },
    core::Interface,
};

use crate::{Frame, PixelFormat, StagingTexturePool, bridge::Bridge, cursor::CursorPainter};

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
        let mut duplication = duplicate(&output, &bridge.capture_device)?;
        let mut cursor = if show_cursor {
            CursorPainter::new(&bridge.capture_device)
                .inspect_err(|error| tracing::warn!(%error, "Recording without the cursor"))
                .ok()
        } else {
            None
        };
        let consumer_context = unsafe { consumer.GetImmediateContext() }?;
        let capture_context = unsafe { bridge.capture_device.GetImmediateContext() }?;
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
                    let mut desktop: Option<ID3D11Texture2D> = None;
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
                                match duplicate(&output, &bridge.capture_device) {
                                    Ok(fresh) => duplication = fresh,
                                    Err(error) => {
                                        tracing::warn!(%error, "Desktop duplication lost");
                                        std::thread::sleep(std::time::Duration::from_millis(100));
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
                            if !admit(time) {
                                return Ok(None);
                            }
                            let texture: ID3D11Texture2D = resource
                                .as_ref()
                                .ok_or_else(windows::core::Error::from_thread)?
                                .cast()?;
                            let mut desc = Default::default();
                            unsafe { texture.GetDesc(&mut desc) };
                            let region = crop.unwrap_or(D3D11_BOX {
                                left: 0,
                                top: 0,
                                right: desc.Width,
                                bottom: desc.Height,
                                front: 0,
                                back: 1,
                            });
                            let size = (region.right - region.left, region.bottom - region.top);
                            let copy_start = std::time::Instant::now();
                            if info.LastPresentTime != 0 {
                                let image = match desktop.take() {
                                    Some(image) if image_size(&image) == size => image,
                                    _ => bridge.private_texture(size)?,
                                };
                                unsafe {
                                    capture_context.CopySubresourceRegion(
                                        &image,
                                        0,
                                        0,
                                        0,
                                        0,
                                        &texture,
                                        0,
                                        Some(&region),
                                    );
                                }
                                desktop = Some(image);
                            }
                            let Some(image) = desktop.as_ref().filter(|image| image_size(image) == size)
                            else {
                                return Ok(None);
                            };
                            let whole = D3D11_BOX {
                                left: 0,
                                top: 0,
                                right: size.0,
                                bottom: size.1,
                                front: 0,
                                back: 1,
                            };
                            let slot = bridge.hand_over_painted(image, whole, |target| {
                                match cursor.as_ref() {
                                    Some(cursor) => {
                                        cursor.paint(target, size, (region.left, region.top))
                                    }
                                    None => Ok(()),
                                }
                            })?;
                            slowest_copy = slowest_copy.max(copy_start.elapsed());
                            delivered_frames += 1;
                            let ready = Some((bridge.clone(), slot.ready_at));
                            let bridge = bridge.clone();
                            Ok(Some(Frame {
                                width: region.right - region.left,
                                height: region.bottom - region.top,
                                pixel_format,
                                time,
                                held: None,
                                pending: std::sync::Mutex::new(None),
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

fn image_size(texture: &ID3D11Texture2D) -> (u32, u32) {
    let mut desc = Default::default();
    unsafe { texture.GetDesc(&mut desc) };
    (desc.Width, desc.Height)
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
) -> windows::core::Result<IDXGIOutputDuplication> {
    unsafe { output.DuplicateOutput1(device, 0, &[DXGI_FORMAT_R8G8B8A8_UNORM]) }
}
