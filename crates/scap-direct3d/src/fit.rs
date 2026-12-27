use std::sync::Arc;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BOX, D3D11_FILTER_MIN_MAG_MIP_LINEAR, ID3D11Device, ID3D11DeviceContext,
    ID3D11ShaderResourceView, ID3D11Texture2D,
};

use crate::cursor::CursorPainter;

type Region = dyn Fn() -> Option<D3D11_BOX> + Send + Sync;

#[derive(Clone)]
pub struct ResizedRegion {
    region: Arc<Region>,
    pub(crate) client_only: bool,
}

impl ResizedRegion {
    pub fn new(region: impl Fn() -> Option<D3D11_BOX> + Send + Sync + 'static) -> Self {
        Self {
            region: Arc::new(region),
            client_only: false,
        }
    }

    pub fn client(region: impl Fn() -> Option<D3D11_BOX> + Send + Sync + 'static) -> Self {
        Self {
            region: Arc::new(region),
            client_only: true,
        }
    }

    pub(crate) fn within(&self, (width, height): (u32, u32)) -> Option<D3D11_BOX> {
        if width == 0 || height == 0 {
            return None;
        }
        let whole = D3D11_BOX {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
            front: 0,
            back: 1,
        };
        let fallback = (!self.client_only).then_some(whole);
        let region = (self.region)().or(fallback)?;
        if self.client_only && (region.right > width || region.bottom > height) {
            return None;
        }
        let region = D3D11_BOX {
            right: region.right.min(width),
            bottom: region.bottom.min(height),
            ..region
        };
        if region.left < region.right && region.top < region.bottom {
            Some(region)
        } else {
            fallback
        }
    }
}

impl std::fmt::Debug for ResizedRegion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ResizedRegion")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

pub fn fitted(source: (u32, u32), frame: (u32, u32)) -> Placement {
    let scale = (f64::from(frame.0) / f64::from(source.0.max(1)))
        .min(f64::from(frame.1) / f64::from(source.1.max(1)));
    let side = |source: u32, frame: u32| {
        ((f64::from(source) * scale).round() as u32).clamp(1, frame.max(1))
    };
    let (width, height) = (side(source.0, frame.0), side(source.1, frame.1));
    Placement {
        x: (frame.0 - width) / 2,
        y: (frame.1 - height) / 2,
        width,
        height,
    }
}

struct Picture {
    texture: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    size: (u32, u32),
}

pub(crate) struct Fitter {
    device: ID3D11Device,
    immediate: ID3D11DeviceContext,
    quad: CursorPainter,
    picture: Option<Picture>,
}

unsafe impl Send for Fitter {}

impl Fitter {
    pub(crate) fn new(device: &ID3D11Device) -> windows::core::Result<Self> {
        let mut deferred = None;
        unsafe { device.CreateDeferredContext(0, Some(&mut deferred)) }?;
        Ok(Self {
            device: device.clone(),
            immediate: unsafe { device.GetImmediateContext() }?,
            quad: CursorPainter::opaque(
                device,
                D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                deferred.ok_or_else(windows::core::Error::from_thread)?,
            )?,
            picture: None,
        })
    }

    pub(crate) fn draw(
        &mut self,
        source: &ID3D11Texture2D,
        region: D3D11_BOX,
        target: &ID3D11Texture2D,
        frame: (u32, u32),
        create: impl FnOnce(D3D11_BOX) -> windows::core::Result<ID3D11Texture2D>,
    ) -> windows::core::Result<()> {
        let size = (region.right - region.left, region.bottom - region.top);
        if self
            .picture
            .as_ref()
            .is_none_or(|picture| picture.size != size)
        {
            let texture = create(region)?;
            let mut view = None;
            unsafe {
                self.device
                    .CreateShaderResourceView(&texture, None, Some(&mut view))
            }?;
            self.picture = Some(Picture {
                texture,
                view: view.ok_or_else(windows::core::Error::from_thread)?,
                size,
            });
        }
        let Some(picture) = &self.picture else {
            return Ok(());
        };
        let place = fitted(size, frame);
        let context = self.quad.context();
        unsafe {
            context.CopySubresourceRegion(&picture.texture, 0, 0, 0, 0, source, 0, Some(&region));
            let mut view = None;
            self.device
                .CreateRenderTargetView(target, None, Some(&mut view))?;
            if let Some(view) = &view {
                context.ClearRenderTargetView(view, &[0.0, 0.0, 0.0, 1.0]);
            }
            self.quad.draw(
                target,
                frame,
                (place.x as i32, place.y as i32),
                (place.width, place.height),
                &picture.view,
            )?;
            let mut commands = None;
            context.FinishCommandList(false, Some(&mut commands))?;
            if let Some(commands) = &commands {
                self.immediate.ExecuteCommandList(commands, true);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resized_window_keeps_its_shape_and_sits_in_the_middle_of_the_frame() {
        let place = |source, frame| {
            let p = fitted(source, frame);
            (p.x, p.y, p.width, p.height)
        };
        assert_eq!(place((1920, 1080), (1920, 1080)), (0, 0, 1920, 1080));
        assert_eq!(place((1000, 1000), (1920, 1080)), (420, 0, 1080, 1080));
        assert_eq!(place((3840, 1080), (1920, 1080)), (0, 270, 1920, 540));
        assert_eq!(place((960, 540), (1920, 1080)), (0, 0, 1920, 1080));
        assert_eq!(place((4000, 1), (100, 100)), (0, 49, 100, 1));
    }

    #[test]
    fn window_client_area_never_falls_back_to_the_whole_frame() {
        let client = ResizedRegion::client(|| {
            Some(D3D11_BOX {
                left: 4,
                top: 32,
                right: 404,
                bottom: 332,
                front: 0,
                back: 1,
            })
        });
        assert!(client.within((400, 300)).is_none());
        assert_eq!(client.within((408, 336)).unwrap().top, 32);
        assert!(ResizedRegion::client(|| None).within((408, 336)).is_none());
    }

    #[test]
    fn the_region_after_a_resize_stays_inside_the_picture() {
        let part = ResizedRegion::new(|| {
            Some(D3D11_BOX {
                left: 8,
                top: 8,
                right: 500,
                bottom: 500,
                front: 0,
                back: 1,
            })
        });
        assert!(part.within((0, 300)).is_none());
        assert!(part.within((400, 0)).is_none());
        let region = part.within((400, 300)).unwrap();
        assert_eq!(
            (region.left, region.top, region.right, region.bottom),
            (8, 8, 400, 300)
        );
        assert_eq!(
            (
                part.within((8, 300)).unwrap().left,
                part.within((8, 300)).unwrap().right
            ),
            (0, 8)
        );
        let whole = ResizedRegion::new(|| None).within((400, 300)).unwrap();
        assert_eq!((whole.right, whole.bottom), (400, 300));
    }

    #[test]
    #[ignore = "shows two small windows for a few seconds"]
    fn a_covered_window_is_recorded_alone_through_a_resize() {
        use std::{
            sync::{
                Mutex,
                atomic::{AtomicBool, Ordering},
            },
            time::Duration,
        };
        use windows::{
            Win32::{
                Foundation::{COLORREF, HWND, RECT},
                Graphics::Gdi::{CreateSolidBrush, DeleteObject, FillRect, GetDC, ReleaseDC},
                UI::WindowsAndMessaging::{
                    CreateWindowExW, DestroyWindow, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW,
                    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SetWindowPos, WS_EX_NOACTIVATE,
                    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
                },
            },
            core::w,
        };

        fn window(topmost: bool) -> HWND {
            let extra = if topmost {
                WS_EX_TOPMOST
            } else {
                Default::default()
            };
            unsafe {
                CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | extra,
                    w!("STATIC"),
                    w!("FrameEver resize check"),
                    WS_POPUP | WS_VISIBLE,
                    60,
                    60,
                    400,
                    200,
                    None,
                    None,
                    None,
                    None,
                )
            }
            .unwrap()
        }
        fn fill(window: HWND, colour: u32) {
            unsafe {
                let dc = GetDC(Some(window));
                let brush = CreateSolidBrush(COLORREF(colour));
                let all = RECT {
                    left: 0,
                    top: 0,
                    right: 4000,
                    bottom: 4000,
                };
                FillRect(dc, &all, brush);
                let _ = DeleteObject(brush.into());
                ReleaseDC(Some(window), dc);
            }
        }

        let resize = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let (shown_tx, shown_rx) = std::sync::mpsc::channel();
        let windows_thread = std::thread::spawn({
            let (resize, stop) = (resize.clone(), stop.clone());
            move || {
                let target = window(false);
                let cover = window(true);
                shown_tx.send(target.0 as isize).unwrap();
                let mut tick = 0;
                while !stop.load(Ordering::SeqCst) {
                    if resize.swap(false, Ordering::SeqCst) {
                        unsafe {
                            SetWindowPos(
                                target,
                                None,
                                0,
                                0,
                                300,
                                300,
                                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                            )
                        }
                        .unwrap();
                    }
                    let mut msg = MSG::default();
                    while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
                        unsafe { DispatchMessageW(&msg) };
                    }
                    tick += 1;
                    fill(target, 200 + tick % 50);
                    fill(cover, 0x0000_FF00);
                    std::thread::sleep(Duration::from_millis(15));
                }
                unsafe {
                    let _ = DestroyWindow(cover);
                    let _ = DestroyWindow(target);
                }
            }
        });
        let target = shown_rx.recv().unwrap();
        std::thread::sleep(Duration::from_millis(300));

        let id: scap_targets::WindowId = (target as u64).to_string().parse().unwrap();
        let item = scap_targets::Window::from_id_direct(&id)
            .unwrap()
            .raw_handle()
            .try_as_capture_item()
            .unwrap();
        type Sample = (u32, u32, [[u8; 3]; 3]);
        let seen = Arc::new(Mutex::new(Vec::<Sample>::new()));
        let (device, _) = crate::create_d3d_device_with_warp_fallback().unwrap();
        let mut capturer = crate::Capturer::new(
            item,
            crate::Settings {
                resized: Some(ResizedRegion::new(|| None)),
                fps: Some(60),
                ..Default::default()
            },
            {
                let seen = seen.clone();
                move |frame| {
                    let buffer = frame.as_buffer()?;
                    let (width, height) = (buffer.width(), buffer.height());
                    let stride = buffer.stride() as usize;
                    let at = |x: u32| {
                        let start = height as usize / 2 * stride + x as usize * 4;
                        let pixel = &buffer.data()[start..start + 3];
                        [pixel[0], pixel[1], pixel[2]]
                    };
                    seen.lock().unwrap().push((
                        width,
                        height,
                        [at(20), at(width / 2), at(width - 20)],
                    ));
                    Ok(())
                }
            },
            || Ok(()),
            Some(device),
        )
        .unwrap();
        capturer.start().unwrap();
        std::thread::sleep(Duration::from_millis(700));
        let before = seen.lock().unwrap().len();
        resize.store(true, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(1000));
        capturer.stop().unwrap();
        stop.store(true, Ordering::SeqCst);
        windows_thread.join().unwrap();

        let seen = seen.lock().unwrap();
        eprintln!(
            "{before} frames before, {} after: {:?}",
            seen.len() - before,
            seen.last()
        );
        let red = |[r, g, b]: [u8; 3]| r > 150 && g < 30 && b < 30;
        assert!(before > 5 && seen.len() > before + 5);
        assert!(seen.iter().all(|(w, h, _)| (*w, *h) == (400, 200)));
        assert!(
            seen[..before]
                .iter()
                .all(|(_, _, p)| p.iter().all(|p| red(*p)))
        );
        let (_, _, [left, middle, right]) = *seen.last().unwrap();
        assert!(red(middle));
        assert_eq!((left, right), ([0, 0, 0], [0, 0, 0]));
    }
}
