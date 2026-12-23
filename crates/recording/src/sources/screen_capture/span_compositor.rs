use std::sync::{Arc, Mutex, PoisonError};
use windows::Win32::Graphics::{
    Direct3D11::{
        D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_CPU_ACCESS_READ,
        D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE2D_DESC,
        D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, ID3D11Device, ID3D11DeviceContext,
        ID3D11Texture2D,
    },
    Dxgi::Common::DXGI_SAMPLE_DESC,
};

const KEPT_OUTPUTS: usize = 8;

type TexturePool = Arc<Mutex<Vec<ID3D11Texture2D>>>;

pub struct SpanCompositor {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    canvas: ID3D11Texture2D,
    width: u32,
    height: u32,
    pixel_format: scap_direct3d::PixelFormat,
    outputs: TexturePool,
    staging: Arc<Mutex<Option<ID3D11Texture2D>>>,
}

unsafe impl Send for SpanCompositor {}

fn texture_desc(
    width: u32,
    height: u32,
    pixel_format: scap_direct3d::PixelFormat,
) -> D3D11_TEXTURE2D_DESC {
    D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: pixel_format.as_dxgi(),
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    }
}

fn create_texture(
    device: &ID3D11Device,
    desc: &D3D11_TEXTURE2D_DESC,
    initial: Option<&D3D11_SUBRESOURCE_DATA>,
) -> windows::core::Result<ID3D11Texture2D> {
    let mut texture = None;
    unsafe {
        device.CreateTexture2D(
            desc,
            initial.map(|data| data as *const _),
            Some(&mut texture),
        )
    }?;
    texture.ok_or_else(windows::core::Error::from_thread)
}

impl SpanCompositor {
    pub fn new(
        device: &ID3D11Device,
        width: u32,
        height: u32,
        pixel_format: scap_direct3d::PixelFormat,
    ) -> windows::core::Result<Self> {
        let black: Vec<u8> = [0u8, 0, 0, 255].repeat(width as usize * height as usize);
        let canvas = create_texture(
            device,
            &texture_desc(width, height, pixel_format),
            Some(&D3D11_SUBRESOURCE_DATA {
                pSysMem: black.as_ptr().cast(),
                SysMemPitch: width * 4,
                SysMemSlicePitch: 0,
            }),
        )?;
        Ok(Self {
            device: device.clone(),
            context: unsafe { device.GetImmediateContext() }?,
            canvas,
            width,
            height,
            pixel_format,
            outputs: Arc::default(),
            staging: Arc::default(),
        })
    }

    pub fn place(&self, source: &ID3D11Texture2D, width: u32, height: u32, x: u32, y: u32) {
        let width = width.min(self.width.saturating_sub(x));
        let height = height.min(self.height.saturating_sub(y));
        if width == 0 || height == 0 {
            return;
        }
        let region = D3D11_BOX {
            left: 0,
            top: 0,
            front: 0,
            right: width,
            bottom: height,
            back: 1,
        };
        unsafe {
            self.context
                .CopySubresourceRegion(&self.canvas, 0, x, y, 0, source, 0, Some(&region));
        }
    }

    pub fn compose(&self) -> windows::core::Result<ComposedFrame> {
        let pooled = self
            .outputs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop();
        let texture = match pooled {
            Some(texture) => texture,
            None => create_texture(
                &self.device,
                &texture_desc(self.width, self.height, self.pixel_format),
                None,
            )?,
        };
        unsafe { self.context.CopyResource(&texture, &self.canvas) };
        Ok(ComposedFrame {
            texture: Some(texture),
            width: self.width,
            height: self.height,
            pixel_format: self.pixel_format,
            device: self.device.clone(),
            context: self.context.clone(),
            outputs: self.outputs.clone(),
            staging: self.staging.clone(),
        })
    }
}

pub struct ComposedFrame {
    texture: Option<ID3D11Texture2D>,
    width: u32,
    height: u32,
    pixel_format: scap_direct3d::PixelFormat,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    outputs: TexturePool,
    staging: Arc<Mutex<Option<ID3D11Texture2D>>>,
}

unsafe impl Send for ComposedFrame {}

impl Drop for ComposedFrame {
    fn drop(&mut self) {
        let Some(texture) = self.texture.take() else {
            return;
        };
        let mut outputs = self.outputs.lock().unwrap_or_else(PoisonError::into_inner);
        if outputs.len() < KEPT_OUTPUTS {
            outputs.push(texture);
        }
    }
}

impl ComposedFrame {
    pub fn texture(&self) -> &ID3D11Texture2D {
        self.texture
            .as_ref()
            .expect("a composed frame keeps its texture until dropped")
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn with_pixels<R>(&self, read: impl FnOnce(&[u8], usize) -> R) -> Option<R> {
        let mut staging = self.staging.lock().unwrap_or_else(PoisonError::into_inner);
        if staging.is_none() {
            let desc = D3D11_TEXTURE2D_DESC {
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                ..texture_desc(self.width, self.height, self.pixel_format)
            };
            *staging = Some(create_texture(&self.device, &desc, None).ok()?);
        }
        let staging = staging.as_ref()?;
        unsafe { self.context.CopyResource(staging, self.texture()) };
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            self.context
                .Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
        }
        .ok()?;
        let stride = mapped.RowPitch as usize;
        let data = unsafe {
            std::slice::from_raw_parts(mapped.pData.cast::<u8>(), stride * self.height as usize)
        };
        let result = read(data, stride);
        unsafe { self.context.Unmap(staging, 0) };
        Some(result)
    }

    pub fn as_ffmpeg(&self) -> Result<ffmpeg::frame::Video, windows::core::Error> {
        let pixel = match self.pixel_format {
            scap_direct3d::PixelFormat::R8G8B8A8Unorm => ffmpeg::format::Pixel::RGBA,
            scap_direct3d::PixelFormat::B8G8R8A8Unorm => ffmpeg::format::Pixel::BGRA,
        };
        let mut frame = ffmpeg::frame::Video::new(pixel, self.width, self.height);
        let row = self.width as usize * 4;
        let copied = self.with_pixels(|data, stride| {
            let dest_stride = frame.stride(0);
            let dest = frame.data_mut(0);
            for y in 0..self.height as usize {
                dest[y * dest_stride..y * dest_stride + row]
                    .copy_from_slice(&data[y * stride..y * stride + row]);
            }
        });
        copied.ok_or_else(windows::core::Error::from_thread)?;
        Ok(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn device() -> ID3D11Device {
        crate::capture_pipeline::create_d3d_device(crate::capture_engine::CaptureEngine::Smooth)
            .expect("a D3D11 device")
    }

    fn solid(device: &ID3D11Device, width: u32, height: u32, rgba: [u8; 4]) -> ID3D11Texture2D {
        let pixels = rgba.repeat(width as usize * height as usize);
        create_texture(
            device,
            &texture_desc(width, height, scap_direct3d::PixelFormat::R8G8B8A8Unorm),
            Some(&D3D11_SUBRESOURCE_DATA {
                pSysMem: pixels.as_ptr().cast(),
                SysMemPitch: width * 4,
                SysMemSlicePitch: 0,
            }),
        )
        .unwrap()
    }

    fn pixel(frame: &ComposedFrame, x: usize, y: usize) -> [u8; 4] {
        frame
            .with_pixels(|data, stride| {
                let at = y * stride + x * 4;
                [data[at], data[at + 1], data[at + 2], data[at + 3]]
            })
            .unwrap()
    }

    #[test]
    fn one_pixel_piece_does_not_overwrite_its_neighbour() {
        let device = device();
        let compositor =
            SpanCompositor::new(&device, 64, 32, scap_direct3d::PixelFormat::R8G8B8A8Unorm)
                .unwrap();
        compositor.place(&solid(&device, 63, 32, [0, 0, 255, 255]), 63, 32, 1, 0);
        compositor.place(&solid(&device, 1, 32, [255, 0, 0, 255]), 1, 32, 0, 0);
        let frame = compositor.compose().unwrap();
        assert_eq!(pixel(&frame, 0, 31), [255, 0, 0, 255]);
        assert_eq!(pixel(&frame, 1, 31), [0, 0, 255, 255]);
    }

    #[test]
    fn pieces_land_at_their_offsets_and_uncovered_parts_stay_black() {
        let device = device();
        let compositor =
            SpanCompositor::new(&device, 64, 32, scap_direct3d::PixelFormat::R8G8B8A8Unorm)
                .unwrap();
        compositor.place(&solid(&device, 32, 16, [255, 0, 0, 255]), 32, 16, 0, 0);
        compositor.place(&solid(&device, 32, 32, [0, 0, 255, 255]), 32, 32, 32, 0);

        let frame = compositor.compose().unwrap();
        assert_eq!(pixel(&frame, 5, 5), [255, 0, 0, 255]);
        assert_eq!(pixel(&frame, 40, 30), [0, 0, 255, 255]);
        assert_eq!(pixel(&frame, 5, 20), [0, 0, 0, 255]);
        assert_eq!(frame.as_ffmpeg().unwrap().width(), 64);
    }

    #[test]
    fn a_later_piece_updates_only_its_own_region() {
        let device = device();
        let compositor =
            SpanCompositor::new(&device, 64, 32, scap_direct3d::PixelFormat::R8G8B8A8Unorm)
                .unwrap();
        compositor.place(&solid(&device, 32, 32, [255, 0, 0, 255]), 32, 32, 0, 0);
        compositor.place(&solid(&device, 32, 32, [0, 0, 255, 255]), 32, 32, 32, 0);
        let first = compositor.compose().unwrap();
        compositor.place(&solid(&device, 32, 32, [0, 255, 0, 255]), 32, 32, 32, 0);
        let second = compositor.compose().unwrap();

        assert_eq!(pixel(&first, 40, 5), [0, 0, 255, 255]);
        assert_eq!(pixel(&second, 5, 5), [255, 0, 0, 255]);
        assert_eq!(pixel(&second, 40, 5), [0, 255, 0, 255]);
    }

    #[test]
    #[ignore = "measures composition cost on the local GPU"]
    fn two_display_composition_keeps_up_with_high_frame_rates() {
        let device = device();
        let (width, height) = (5120, 1440);
        let compositor = SpanCompositor::new(
            &device,
            width,
            height,
            scap_direct3d::PixelFormat::R8G8B8A8Unorm,
        )
        .unwrap();
        let left = solid(&device, 2560, 1440, [200, 10, 10, 255]);
        let right = solid(&device, 2560, 1440, [10, 10, 200, 255]);
        let context = unsafe { device.GetImmediateContext() }.unwrap();
        let frames = 1200;
        let start = Instant::now();
        let mut held = std::collections::VecDeque::new();
        for i in 0..frames {
            compositor.place(
                if i % 2 == 0 { &left } else { &right },
                2560,
                1440,
                (i % 2) * 2560,
                0,
            );
            held.push_back(compositor.compose().unwrap());
            if held.len() > 3 {
                held.pop_front();
            }
            if i % 60 == 59 {
                unsafe { context.Flush() };
            }
        }
        let last = held.pop_back().unwrap();
        assert_eq!(pixel(&last, 10, 10)[0], 200);
        let elapsed = start.elapsed();
        let fps = frames as f64 / elapsed.as_secs_f64();
        println!(
            "composed {frames} frames of {width}x{height} in {elapsed:?}: {fps:.0} fps, {:.3} ms per frame",
            elapsed.as_secs_f64() * 1000.0 / frames as f64
        );
        assert!(fps > 240.0, "composition ran at {fps:.0} fps");
    }
}
