use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::ptr::null_mut;
use std::sync::Mutex;

use ffmpeg::sys::{
    AVBufferRef, AVCodecContext, AVHWDeviceContext, AVHWDeviceType, AVHWFramesContext,
    AVPixelFormat, av_buffer_ref, av_buffer_unref, av_hwdevice_ctx_alloc, av_hwdevice_ctx_init,
    av_hwframe_ctx_alloc, av_hwframe_ctx_init, av_hwframe_get_buffer,
};
use windows::{
    Win32::Graphics::{
        Direct3D11::{
            D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BOX,
            D3D11_TEX2D_ARRAY_VPOV, D3D11_TEX2D_VPIV, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
            D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE, D3D11_VIDEO_PROCESSOR_CONTENT_DESC,
            D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC, D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0,
            D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC, D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0,
            D3D11_VIDEO_PROCESSOR_STREAM, D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
            D3D11_VPIV_DIMENSION_TEXTURE2D, D3D11_VPOV_DIMENSION_TEXTURE2DARRAY, ID3D11Device,
            ID3D11DeviceContext, ID3D11Multithread, ID3D11Texture2D, ID3D11VideoContext1,
            ID3D11VideoDevice, ID3D11VideoProcessor, ID3D11VideoProcessorEnumerator,
            ID3D11VideoProcessorInputView,
        },
        Dxgi::Common::{
            DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709,
            DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_RATIONAL, DXGI_SAMPLE_DESC,
        },
    },
    core::Interface,
};

pub const POOL_SIZE: i32 = 24;

#[derive(thiserror::Error, Debug)]
pub enum D3D11HwError {
    #[error("Failed to allocate the D3D11 hardware device context")]
    DeviceAllocation,
    #[error("Failed to initialize the D3D11 hardware device context: {0}")]
    DeviceInit(i32),
    #[error("Failed to allocate the D3D11 hardware frames context")]
    FramesAllocation,
    #[error("Failed to initialize the D3D11 hardware frames context: {0}")]
    FramesInit(i32),
    #[error("D3D11 video processor: {0}")]
    VideoProcessor(windows::core::Error),
    #[error("No free D3D11 encoder surface: {0}")]
    NoSurface(i32),
    #[error("The encoder was not built for D3D11 input")]
    NotZeroCopy,
    #[error(
        "The encoder takes {expected:?} pixels, not {0:?}",
        expected = "RGBA or BGRA"
    )]
    PixelFormat(ffmpeg::format::Pixel),
    #[error("The capture texture belongs to another D3D11 device")]
    DeviceMismatch,
    #[error("The capture texture is {actual:?}, the encoder takes {expected:?}")]
    SizeMismatch {
        actual: (u32, u32),
        expected: (u32, u32),
    },
    #[error("The capture texture has DXGI format {0}, not the encoder's")]
    TextureFormat(i32),
}

#[repr(C)]
struct D3D11DeviceContextFields {
    device: *mut c_void,
    device_context: *mut c_void,
    video_device: *mut c_void,
    video_context: *mut c_void,
    lock: Option<unsafe extern "C" fn(*mut c_void)>,
    unlock: Option<unsafe extern "C" fn(*mut c_void)>,
    lock_ctx: *mut c_void,
}

#[repr(C)]
struct D3D11FramesContextFields {
    texture: *mut c_void,
    bind_flags: u32,
    misc_flags: u32,
    texture_infos: *mut c_void,
}

enum Source<'a> {
    Texture(&'a ID3D11Texture2D, D3D11_BOX),
    Pixels(&'a [u8], u32),
}

struct Nv12Converter {
    context: ID3D11DeviceContext,
    video_device: ID3D11VideoDevice,
    video_context: ID3D11VideoContext1,
    enumerator: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
    input_texture: ID3D11Texture2D,
    input_view: ID3D11VideoProcessorInputView,
}

impl Nv12Converter {
    fn new(
        device: &ID3D11Device,
        input_format: DXGI_FORMAT,
        (width, height): (u32, u32),
        (output_width, output_height): (u32, u32),
        fps: u32,
    ) -> windows::core::Result<Self> {
        let context = unsafe { device.GetImmediateContext() }?;
        let video_device: ID3D11VideoDevice = device.cast()?;
        let video_context: ID3D11VideoContext1 = context.cast()?;
        let rate = DXGI_RATIONAL {
            Numerator: fps.max(1),
            Denominator: 1,
        };
        let content = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: rate,
            InputWidth: width,
            InputHeight: height,
            OutputFrameRate: rate,
            OutputWidth: output_width,
            OutputHeight: output_height,
            Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
        };
        let enumerator = unsafe { video_device.CreateVideoProcessorEnumerator(&content) }?;
        let processor = unsafe { video_device.CreateVideoProcessor(&enumerator, 0) }?;
        unsafe {
            video_context.VideoProcessorSetStreamColorSpace1(
                &processor,
                0,
                DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
            );
            video_context.VideoProcessorSetOutputColorSpace1(
                &processor,
                DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709,
            );
            video_context.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
        }

        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: input_format,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut input_texture = None;
        unsafe { device.CreateTexture2D(&desc, None, Some(&mut input_texture)) }?;
        let input_texture = input_texture.ok_or_else(windows::core::Error::from_thread)?;
        let input_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
            FourCC: 0,
            ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_VPIV {
                    MipSlice: 0,
                    ArraySlice: 0,
                },
            },
        };
        let mut input_view = None;
        unsafe {
            video_device.CreateVideoProcessorInputView(
                &input_texture,
                &enumerator,
                &input_desc,
                Some(&mut input_view),
            )
        }?;
        let input_view = input_view.ok_or_else(windows::core::Error::from_thread)?;

        Ok(Self {
            context,
            video_device,
            video_context,
            enumerator,
            processor,
            input_texture,
            input_view,
        })
    }

    fn convert(
        &self,
        source: Option<Source<'_>>,
        surface: &ID3D11Texture2D,
        index: u32,
    ) -> windows::core::Result<()> {
        let reads_capture_texture = matches!(source, Some(Source::Texture(..)));
        let desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
            ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2DARRAY,
            Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                Texture2DArray: D3D11_TEX2D_ARRAY_VPOV {
                    MipSlice: 0,
                    FirstArraySlice: index,
                    ArraySize: 1,
                },
            },
        };
        let mut view = None;
        unsafe {
            self.video_device.CreateVideoProcessorOutputView(
                surface,
                &self.enumerator,
                &desc,
                Some(&mut view),
            )
        }?;
        let output = view.ok_or_else(windows::core::Error::from_thread)?;
        let started = std::time::Instant::now();
        let mut copied = started;
        let mut blitted = started;
        let result = unsafe {
            match source {
                Some(Source::Texture(texture, area)) => self.context.CopySubresourceRegion(
                    &self.input_texture,
                    0,
                    0,
                    0,
                    0,
                    texture,
                    0,
                    Some(&area),
                ),
                Some(Source::Pixels(pixels, stride)) => self.context.UpdateSubresource(
                    &self.input_texture,
                    0,
                    None,
                    pixels.as_ptr().cast(),
                    stride,
                    0,
                ),
                None => {}
            }
            copied = std::time::Instant::now();
            let stream = D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: true.into(),
                pInputSurface: ManuallyDrop::new(Some(self.input_view.clone())),
                ..Default::default()
            };
            let streams = [stream];
            let result =
                self.video_context
                    .VideoProcessorBlt(&self.processor, &output, 0, &streams);
            let [mut stream] = streams;
            ManuallyDrop::drop(&mut stream.pInputSurface);
            blitted = std::time::Instant::now();
            if reads_capture_texture {
                self.context.Flush();
            }
            result
        };
        let total = started.elapsed();
        if total.as_millis() > 20 {
            tracing::debug!(
                copy_ms = (copied - started).as_millis() as u64,
                blt_ms = (blitted - copied).as_millis() as u64,
                flush_ms = (started + total - blitted).as_millis() as u64,
                "NV12 conversion steps"
            );
        }
        result
    }
}

pub struct D3D11HwFrames {
    device: ID3D11Device,
    device_ctx: *mut AVBufferRef,
    frames_ctx: *mut AVBufferRef,
    converter: Mutex<Nv12Converter>,
    shader: Option<Mutex<super::nv12_shader::ShaderNv12>>,
    shaded_frames: std::sync::atomic::AtomicU64,
    input_size: (u32, u32),
    input_format: DXGI_FORMAT,
}

unsafe impl Send for D3D11HwFrames {}
unsafe impl Sync for D3D11HwFrames {}

impl D3D11HwFrames {
    pub fn new(
        device: &ID3D11Device,
        input_format: DXGI_FORMAT,
        input_size: (u32, u32),
        output_size: (u32, u32),
        fps: u32,
    ) -> Result<Self, D3D11HwError> {
        if let Ok(multithread) = device.cast::<ID3D11Multithread>() {
            unsafe {
                let _ = multithread.SetMultithreadProtected(true);
            }
        }
        let converter = Nv12Converter::new(device, input_format, input_size, output_size, fps)
            .map_err(D3D11HwError::VideoProcessor)?;
        let shader = super::nv12_shader::ShaderNv12::new(device, output_size)
            .inspect_err(|error| {
                tracing::warn!(%error, "NV12 shader unavailable, converting with the video processor")
            })
            .ok()
            .map(Mutex::new);
        let frames = unsafe {
            let mut device_ctx = av_hwdevice_ctx_alloc(AVHWDeviceType::AV_HWDEVICE_TYPE_D3D11VA);
            if device_ctx.is_null() {
                return Err(D3D11HwError::DeviceAllocation);
            }
            let hw_device = (*device_ctx).data as *mut AVHWDeviceContext;
            let fields = (*hw_device).hwctx as *mut D3D11DeviceContextFields;
            (*fields).device = device.clone().into_raw();
            let init = av_hwdevice_ctx_init(device_ctx);
            if init < 0 {
                av_buffer_unref(&mut device_ctx);
                return Err(D3D11HwError::DeviceInit(init));
            }

            let mut frames_ctx = av_hwframe_ctx_alloc(device_ctx);
            if frames_ctx.is_null() {
                av_buffer_unref(&mut device_ctx);
                return Err(D3D11HwError::FramesAllocation);
            }
            let frames = (*frames_ctx).data as *mut AVHWFramesContext;
            (*frames).format = AVPixelFormat::AV_PIX_FMT_D3D11;
            (*frames).sw_format = AVPixelFormat::AV_PIX_FMT_NV12;
            (*frames).width = output_size.0 as i32;
            (*frames).height = output_size.1 as i32;
            (*frames).initial_pool_size = POOL_SIZE;
            let frame_fields = (*frames).hwctx as *mut D3D11FramesContextFields;
            (*frame_fields).bind_flags = D3D11_BIND_RENDER_TARGET.0 as u32;
            let init = av_hwframe_ctx_init(frames_ctx);
            if init < 0 {
                av_buffer_unref(&mut frames_ctx);
                av_buffer_unref(&mut device_ctx);
                return Err(D3D11HwError::FramesInit(init));
            }

            Self {
                device: device.clone(),
                device_ctx,
                frames_ctx,
                converter: Mutex::new(converter),
                shader,
                shaded_frames: Default::default(),
                input_size,
                input_format,
            }
        };
        frames.encode_source(None)?;
        Ok(frames)
    }

    fn converter_context(&self) -> ID3D11DeviceContext {
        self.converter
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .context
            .clone()
    }

    pub(crate) unsafe fn attach_to_encoder(&self, encoder_ctx: *mut AVCodecContext) {
        unsafe {
            (*encoder_ctx).hw_frames_ctx = av_buffer_ref(self.frames_ctx);
        }
    }

    pub fn frame_from_texture(
        &self,
        texture: &ID3D11Texture2D,
        width: u32,
        height: u32,
    ) -> Result<ffmpeg::frame::Video, D3D11HwError> {
        if (width, height) != self.input_size {
            return Err(D3D11HwError::SizeMismatch {
                actual: (width, height),
                expected: self.input_size,
            });
        }
        let same_device = unsafe { texture.GetDevice() }
            .is_ok_and(|device| device.as_raw() == self.device.as_raw());
        if !same_device {
            return Err(D3D11HwError::DeviceMismatch);
        }
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { texture.GetDesc(&mut desc) };
        if desc.Width < width || desc.Height < height {
            return Err(D3D11HwError::SizeMismatch {
                actual: (desc.Width, desc.Height),
                expected: self.input_size,
            });
        }
        if desc.Format != self.input_format {
            return Err(D3D11HwError::TextureFormat(desc.Format.0));
        }
        let area = D3D11_BOX {
            left: 0,
            top: 0,
            front: 0,
            right: width,
            bottom: height,
            back: 1,
        };
        self.encode_source(Some(Source::Texture(texture, area)))
    }

    pub fn frame_from_pixels(
        &self,
        frame: &ffmpeg::frame::Video,
    ) -> Result<ffmpeg::frame::Video, D3D11HwError> {
        let size = (frame.width(), frame.height());
        if size != self.input_size {
            return Err(D3D11HwError::SizeMismatch {
                actual: size,
                expected: self.input_size,
            });
        }
        let input_pixel = if self.input_format == DXGI_FORMAT_B8G8R8A8_UNORM {
            ffmpeg::format::Pixel::BGRA
        } else {
            ffmpeg::format::Pixel::RGBA
        };
        if frame.format() != input_pixel {
            return Err(D3D11HwError::PixelFormat(frame.format()));
        }
        let mut hw_frame =
            self.encode_source(Some(Source::Pixels(frame.data(0), frame.stride(0) as u32)))?;
        hw_frame.set_pts(frame.pts());
        Ok(hw_frame)
    }

    fn encode_source(
        &self,
        source: Option<Source<'_>>,
    ) -> Result<ffmpeg::frame::Video, D3D11HwError> {
        let started = std::time::Instant::now();
        let mut frame = ffmpeg::frame::Video::empty();
        let result = unsafe { av_hwframe_get_buffer(self.frames_ctx, frame.as_mut_ptr(), 0) };
        let surface_ms = started.elapsed().as_millis();
        if result < 0 {
            return Err(D3D11HwError::NoSurface(result));
        }
        let (surface, index) = unsafe {
            let raw = frame.as_mut_ptr();
            (
                (*raw).data[0] as *mut c_void,
                (*raw).data[1] as usize as u32,
            )
        };
        let Some(surface) = (unsafe { ID3D11Texture2D::from_raw_borrowed(&surface) }) else {
            return Err(D3D11HwError::NoSurface(-1));
        };
        let shaded = match (&source, &self.shader) {
            (Some(Source::Texture(texture, area)), Some(shader)) => shader
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .convert(texture, *area, surface, index)
                .inspect_err(|error| tracing::warn!(%error, "NV12 shader conversion failed"))
                .is_ok(),
            _ => false,
        };
        if shaded {
            self.shaded_frames
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            unsafe { self.converter_context().Flush() };
        } else {
            self.converter
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .convert(source, surface, index)
                .map_err(D3D11HwError::VideoProcessor)?;
        }
        let total_ms = started.elapsed().as_millis();
        if total_ms > 20 {
            tracing::debug!(
                surface_ms,
                convert_ms = total_ms - surface_ms,
                "NV12 conversion of one frame was slow"
            );
        }
        Ok(frame)
    }
}

impl Drop for D3D11HwFrames {
    fn drop(&mut self) {
        unsafe {
            av_buffer_unref(&mut self.frames_ctx);
            av_buffer_unref(&mut self.device_ctx);
        }
        self.frames_ctx = null_mut();
        self.device_ctx = null_mut();
    }
}

pub(crate) fn hw_surface(frame: &ffmpeg::frame::Video) -> Option<(ID3D11Texture2D, u32)> {
    if frame.format() != ffmpeg::format::Pixel::D3D11 {
        return None;
    }
    unsafe {
        let raw = frame.as_ptr();
        let surface = (*raw).data[0] as *mut c_void;
        let index = (*raw).data[1] as usize as u32;
        ID3D11Texture2D::from_raw_borrowed(&surface).map(|surface| (surface.clone(), index))
    }
}

pub fn download(
    frame: &ffmpeg::frame::Video,
    format: ffmpeg::format::Pixel,
    (width, height): (u32, u32),
) -> Result<ffmpeg::frame::Video, ffmpeg::Error> {
    let mut nv12 = ffmpeg::frame::Video::empty();
    let result =
        unsafe { ffmpeg::ffi::av_hwframe_transfer_data(nv12.as_mut_ptr(), frame.as_ptr(), 0) };
    if result < 0 {
        return Err(ffmpeg::Error::from(result));
    }
    let mut converted =
        if nv12.format() == format && (nv12.width(), nv12.height()) == (width, height) {
            nv12
        } else {
            let mut converter = ffmpeg::software::scaling::Context::get(
                nv12.format(),
                nv12.width(),
                nv12.height(),
                format,
                width,
                height,
                ffmpeg::software::scaling::Flags::BILINEAR,
            )?;
            unsafe {
                let bt709 = ffmpeg::ffi::sws_getCoefficients(ffmpeg::ffi::SWS_CS_ITU709);
                ffmpeg::ffi::sws_setColorspaceDetails(
                    converter.as_mut_ptr(),
                    bt709,
                    0,
                    bt709,
                    1,
                    0,
                    1 << 16,
                    1 << 16,
                );
            }
            let mut converted = ffmpeg::frame::Video::empty();
            converter.run(&nv12, &mut converted)?;
            converted
        };
    converted.set_pts(frame.pts());
    Ok(converted)
}

#[cfg(test)]
mod tests {
    use crate::h264::{H264EncoderBuilder, H264Preset};
    use ffmpeg::{format, frame};
    use frameever_media_info::VideoInfo;
    use std::time::Duration;
    use windows::Win32::Graphics::{
        Direct3D11::{
            D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_TEXTURE2D_DESC,
            D3D11_USAGE_DEFAULT, ID3D11Texture2D,
        },
        Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC},
    };

    const WIDTH: u32 = 384;
    const HEIGHT: u32 = 128;
    const COLORS: [[u8; 3]; 6] = [
        [255, 0, 0],
        [0, 255, 0],
        [0, 0, 255],
        [0, 0, 0],
        [255, 255, 255],
        [128, 128, 128],
    ];

    fn bars_texture(
        device: &windows::Win32::Graphics::Direct3D11::ID3D11Device,
    ) -> ID3D11Texture2D {
        let bar = (WIDTH / COLORS.len() as u32) as usize;
        let pixels: Vec<u8> = (0..HEIGHT as usize)
            .flat_map(|_| {
                (0..WIDTH as usize).flat_map(move |x| {
                    let [red, green, blue] = COLORS[x / bar];
                    [red, green, blue, 255]
                })
            })
            .collect();
        let desc = D3D11_TEXTURE2D_DESC {
            Width: WIDTH,
            Height: HEIGHT,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let initial = windows::Win32::Graphics::Direct3D11::D3D11_SUBRESOURCE_DATA {
            pSysMem: pixels.as_ptr().cast(),
            SysMemPitch: WIDTH * 4,
            SysMemSlicePitch: 0,
        };
        let mut texture = None;
        unsafe {
            device
                .CreateTexture2D(&desc, Some(&initial), Some(&mut texture))
                .unwrap()
        };
        texture.unwrap()
    }

    fn last_frame_as_rgb(path: &std::path::Path) -> frame::Video {
        let mut input = format::input(path).unwrap();
        let stream = input.streams().best(ffmpeg::media::Type::Video).unwrap();
        let index = stream.index();
        let mut decoder = ffmpeg::codec::context::Context::from_parameters(stream.parameters())
            .unwrap()
            .decoder()
            .video()
            .unwrap();
        let mut last = None;
        let mut drain = |decoder: &mut ffmpeg::decoder::Video| {
            let mut decoded = frame::Video::empty();
            while decoder.receive_frame(&mut decoded).is_ok() {
                last = Some(decoded.clone());
            }
        };
        for (stream, packet) in input.packets() {
            if stream.index() == index {
                decoder.send_packet(&packet).unwrap();
                drain(&mut decoder);
            }
        }
        decoder.send_eof().unwrap();
        drain(&mut decoder);
        as_rgb(last.expect("a decoded frame"))
    }

    fn as_rgb(decoded: frame::Video) -> frame::Video {
        assert_eq!(decoded.color_space(), ffmpeg::color::Space::BT709);
        assert_eq!(decoded.color_range(), ffmpeg::color::Range::MPEG);
        let mut converter = ffmpeg::software::scaling::Context::get(
            decoded.format(),
            decoded.width(),
            decoded.height(),
            format::Pixel::RGB24,
            decoded.width(),
            decoded.height(),
            ffmpeg::software::scaling::Flags::BILINEAR,
        )
        .unwrap();
        unsafe {
            let coefficients = ffmpeg::ffi::sws_getCoefficients(ffmpeg::ffi::SWS_CS_ITU709);
            assert!(
                ffmpeg::ffi::sws_setColorspaceDetails(
                    converter.as_mut_ptr(),
                    coefficients,
                    0,
                    coefficients,
                    1,
                    0,
                    1 << 16,
                    1 << 16,
                ) >= 0
            );
        }
        let mut rgb = frame::Video::empty();
        converter.run(&decoded, &mut rgb).unwrap();
        rgb
    }

    fn bars_frame() -> frame::Video {
        let bar = (WIDTH / COLORS.len() as u32) as usize;
        let mut frame = frame::Video::new(format::Pixel::RGBA, WIDTH, HEIGHT);
        let stride = frame.stride(0);
        let pixels = frame.data_mut(0);
        for y in 0..HEIGHT as usize {
            for x in 0..WIDTH as usize {
                let [red, green, blue] = COLORS[x / bar];
                let offset = y * stride + x * 4;
                pixels[offset..offset + 4].copy_from_slice(&[red, green, blue, 255]);
            }
        }
        frame
    }

    fn encode_bars(output_size: Option<(u32, u32)>) -> Option<frame::Video> {
        encode_bars_from(output_size, false)
    }

    fn encode_bars_from(output_size: Option<(u32, u32)>, pixels: bool) -> Option<frame::Video> {
        encode_bars_with(output_size, pixels, false)
    }

    fn encode_bars_with(
        output_size: Option<(u32, u32)>,
        pixels: bool,
        native: bool,
    ) -> Option<frame::Video> {
        ffmpeg::init().unwrap();
        let device = frameever_enc_mediafoundation::d3d::create_d3d_device().unwrap();
        let texture = bars_texture(&device);
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("zero-copy.mp4");
        let mut output = format::output(&path).unwrap();
        let config = VideoInfo::from_raw_ffmpeg(format::Pixel::RGBA, WIDTH, HEIGHT, 30);
        let mut builder = H264EncoderBuilder::new(config)
            .with_preset(H264Preset::Ultrafast)
            .with_bpp(2.0)
            .with_native_nvenc(native);
        if let Some((width, height)) = output_size {
            builder = builder.with_output_size(width, height).unwrap();
        }
        let mut encoder = match builder.build_d3d11_hw_input(&mut output, &device) {
            Ok(encoder) => encoder,
            Err(error) => {
                eprintln!("skipped: no NVENC zero-copy input on this machine ({error})");
                return None;
            }
        };
        assert!(encoder.is_d3d11_hw_input());
        if native && !encoder.is_native_nvenc() {
            eprintln!("skipped: no direct NVENC on this machine");
            return None;
        }
        output.write_header().unwrap();
        for index in 0..30u64 {
            let frame = if pixels {
                bars_frame()
            } else {
                encoder.d3d11_frame(&texture, WIDTH, HEIGHT).unwrap()
            };
            encoder
                .queue_frame(frame, Duration::from_millis(index * 33), &mut output)
                .unwrap();
        }
        encoder.flush(&mut output).unwrap();
        output.write_trailer().unwrap();
        drop(output);
        Some(last_frame_as_rgb(&path))
    }

    fn assert_bars(decoded: &frame::Video) {
        let bar = decoded.width() as usize / COLORS.len();
        for (index, expected) in COLORS.iter().enumerate() {
            let x = index * bar + bar / 2;
            let y = decoded.height() as usize / 2;
            let offset = y * decoded.stride(0) + x * 3;
            for (actual, expected) in decoded.data(0)[offset..offset + 3].iter().zip(expected) {
                assert!(
                    actual.abs_diff(*expected) <= 6,
                    "colour bar {index}: {actual} vs {expected}"
                );
            }
        }
    }

    #[test]
    fn nvenc_on_its_own_device_encodes_frames_handed_over_through_the_shared_ring_like_obs() {
        use crate::video::nvenc::{NativeNvenc, NativeSettings, SLOTS};
        ffmpeg::init().unwrap();
        let device = frameever_enc_mediafoundation::d3d::create_d3d_device().unwrap();
        let texture = bars_texture(&device);
        let frames = super::D3D11HwFrames::new(
            &device,
            DXGI_FORMAT_R8G8B8A8_UNORM,
            (WIDTH, HEIGHT),
            (WIDTH, HEIGHT),
            30,
        )
        .unwrap();
        let mut native = match NativeNvenc::new(
            &device,
            NativeSettings {
                width: WIDTH,
                height: HEIGHT,
                fps: 30,
                bitrate: 4_000_000,
                gop: 30,
            },
        ) {
            Ok(native) => native,
            Err(error) => {
                eprintln!("skipped: no native NVENC on this machine ({error})");
                return;
            }
        };
        let mut encoded = Vec::new();
        let count = SLOTS as i64 * 3;
        for pts in 0..count {
            let hw_frame = frames.frame_from_texture(&texture, WIDTH, HEIGHT).unwrap();
            let (surface, index) = super::hw_surface(&hw_frame).unwrap();
            native.submit(&surface, index, pts).unwrap();
            encoded.extend(native.ready().unwrap());
        }
        encoded.extend(native.finish().unwrap());
        assert_eq!(encoded.len() as i64, count);
        assert!(
            encoded
                .windows(2)
                .all(|pair| pair[0].pts + 1 == pair[1].pts)
        );
        assert!(encoded[0].keyframe);

        let mut context = ffmpeg::codec::context::Context::new_with_codec(
            ffmpeg::decoder::find(ffmpeg::codec::Id::H264).unwrap(),
        );
        let header = native.sequence_header().to_vec();
        assert!(!header.is_empty());
        unsafe {
            let raw = context.as_mut_ptr();
            let buffer = ffmpeg::ffi::av_mallocz(
                header.len() + ffmpeg::ffi::AV_INPUT_BUFFER_PADDING_SIZE as usize,
            ) as *mut u8;
            std::ptr::copy_nonoverlapping(header.as_ptr(), buffer, header.len());
            (*raw).extradata = buffer;
            (*raw).extradata_size = header.len() as i32;
        }
        let mut decoder = context.decoder().video().unwrap();
        let mut last = None;
        let mut decoded_count = 0;
        for frame in &encoded {
            decoder
                .send_packet(&ffmpeg::Packet::copy(&frame.data))
                .unwrap();
            let mut decoded = frame::Video::empty();
            while decoder.receive_frame(&mut decoded).is_ok() {
                decoded_count += 1;
                last = Some(decoded.clone());
            }
        }
        decoder.send_eof().unwrap();
        let mut decoded = frame::Video::empty();
        while decoder.receive_frame(&mut decoded).is_ok() {
            decoded_count += 1;
            last = Some(decoded.clone());
        }
        assert_eq!(decoded_count, count);
        let decoded = as_rgb(last.unwrap());
        assert_eq!((decoded.width(), decoded.height()), (WIDTH, HEIGHT));
        assert_bars(&decoded);
    }

    #[test]
    fn a_capture_texture_is_converted_to_nv12_by_our_own_shader_like_obs_and_keeps_its_colours() {
        ffmpeg::init().unwrap();
        let device = frameever_enc_mediafoundation::d3d::create_d3d_device().unwrap();
        let texture = bars_texture(&device);
        let frames = super::D3D11HwFrames::new(
            &device,
            DXGI_FORMAT_R8G8B8A8_UNORM,
            (WIDTH, HEIGHT),
            (WIDTH, HEIGHT),
            30,
        )
        .unwrap();
        let hw_frame = frames.frame_from_texture(&texture, WIDTH, HEIGHT).unwrap();
        assert_eq!(
            frames
                .shaded_frames
                .load(std::sync::atomic::Ordering::Relaxed),
            1
        );
        let rgb = super::download(&hw_frame, format::Pixel::RGB24, (WIDTH, HEIGHT)).unwrap();
        assert_bars(&rgb);
    }

    #[test]
    fn a_recording_encoded_by_direct_nvenc_plays_back_with_its_colours() {
        let Some(decoded) = encode_bars_with(Some((WIDTH / 2, HEIGHT / 2)), false, true) else {
            return;
        };
        assert_eq!((decoded.width(), decoded.height()), (WIDTH / 2, HEIGHT / 2));
        assert_bars(&decoded);
    }

    #[test]
    fn a_capture_texture_encodes_without_a_cpu_copy_and_keeps_its_colours() {
        let Some(decoded) = encode_bars(None) else {
            return;
        };
        assert_eq!((decoded.width(), decoded.height()), (WIDTH, HEIGHT));
        assert_bars(&decoded);
    }

    #[test]
    fn the_standalone_encoder_for_the_muxer_process_takes_a_capture_texture_without_a_cpu_copy() {
        ffmpeg::init().unwrap();
        let device = frameever_enc_mediafoundation::d3d::create_d3d_device().unwrap();
        let texture = bars_texture(&device);
        let config = VideoInfo::from_raw_ffmpeg(format::Pixel::RGBA, WIDTH, HEIGHT, 30);
        let mut encoder = match H264EncoderBuilder::new(config)
            .with_preset(H264Preset::Ultrafast)
            .with_bpp(2.0)
            .build_standalone_d3d11_hw_input(&device)
        {
            Ok(encoder) => encoder,
            Err(error) => {
                eprintln!("skipped: no NVENC zero-copy input on this machine ({error})");
                return;
            }
        };
        assert!(encoder.is_d3d11_hw_input());
        let mut packets = Vec::new();
        for index in 0..30u64 {
            let frame = encoder.d3d11_frame(&texture, WIDTH, HEIGHT).unwrap();
            encoder
                .encode_frame(frame, Duration::from_millis(index * 33), |packet| {
                    packets.push(packet);
                    Ok(())
                })
                .unwrap();
        }
        encoder
            .flush(|packet| {
                packets.push(packet);
                Ok(())
            })
            .unwrap();
        assert!(!packets.is_empty());

        let extradata = encoder.extradata();
        let mut context = ffmpeg::codec::context::Context::new_with_codec(
            ffmpeg::decoder::find(ffmpeg::codec::Id::H264).unwrap(),
        );
        unsafe {
            let raw = context.as_mut_ptr();
            let buffer = ffmpeg::ffi::av_mallocz(
                extradata.len() + ffmpeg::ffi::AV_INPUT_BUFFER_PADDING_SIZE as usize,
            ) as *mut u8;
            std::ptr::copy_nonoverlapping(extradata.as_ptr(), buffer, extradata.len());
            (*raw).extradata = buffer;
            (*raw).extradata_size = extradata.len() as i32;
        }
        let mut decoder = context.decoder().video().unwrap();
        let mut last = None;
        let mut drain = |decoder: &mut ffmpeg::decoder::Video| {
            let mut decoded = frame::Video::empty();
            while decoder.receive_frame(&mut decoded).is_ok() {
                last = Some(decoded.clone());
            }
        };
        for packet in &packets {
            decoder
                .send_packet(&ffmpeg::Packet::copy(&packet.data))
                .unwrap();
            drain(&mut decoder);
        }
        decoder.send_eof().unwrap();
        drain(&mut decoder);
        let decoded = as_rgb(last.expect("a decoded frame"));
        assert_eq!((decoded.width(), decoded.height()), (WIDTH, HEIGHT));
        assert_bars(&decoded);
    }

    #[test]
    fn a_capture_texture_is_scaled_on_the_gpu_to_the_recording_size() {
        let Some(decoded) = encode_bars(Some((WIDTH / 2, HEIGHT / 2))) else {
            return;
        };
        assert_eq!((decoded.width(), decoded.height()), (WIDTH / 2, HEIGHT / 2));
        assert_bars(&decoded);
    }

    #[test]
    fn a_baked_software_frame_is_uploaded_and_scaled_on_the_gpu() {
        let Some(decoded) = encode_bars_from(Some((WIDTH / 2, HEIGHT / 2)), true) else {
            return;
        };
        assert_eq!((decoded.width(), decoded.height()), (WIDTH / 2, HEIGHT / 2));
        assert_bars(&decoded);
    }

    #[test]
    fn a_texture_of_another_size_is_refused() {
        ffmpeg::init().unwrap();
        let device = frameever_enc_mediafoundation::d3d::create_d3d_device().unwrap();
        let texture = bars_texture(&device);
        let Ok(frames) = super::D3D11HwFrames::new(
            &device,
            DXGI_FORMAT_R8G8B8A8_UNORM,
            (WIDTH * 2, HEIGHT),
            (WIDTH * 2, HEIGHT),
            30,
        ) else {
            eprintln!("skipped: no D3D11 video processor on this machine");
            return;
        };
        assert!(matches!(
            frames.frame_from_texture(&texture, WIDTH, HEIGHT),
            Err(super::D3D11HwError::SizeMismatch { .. })
        ));
    }

    #[test]
    fn a_texture_smaller_than_the_frame_or_of_another_format_is_refused() {
        ffmpeg::init().unwrap();
        let device = frameever_enc_mediafoundation::d3d::create_d3d_device().unwrap();
        let texture = bars_texture(&device);
        let Ok(larger) = super::D3D11HwFrames::new(
            &device,
            DXGI_FORMAT_R8G8B8A8_UNORM,
            (WIDTH * 2, HEIGHT),
            (WIDTH * 2, HEIGHT),
            30,
        ) else {
            eprintln!("skipped: no D3D11 video processor on this machine");
            return;
        };
        assert!(matches!(
            larger.frame_from_texture(&texture, WIDTH * 2, HEIGHT),
            Err(super::D3D11HwError::SizeMismatch { .. })
        ));
        let bgra = super::D3D11HwFrames::new(
            &device,
            DXGI_FORMAT_B8G8R8A8_UNORM,
            (WIDTH, HEIGHT),
            (WIDTH, HEIGHT),
            30,
        )
        .unwrap();
        assert!(matches!(
            bgra.frame_from_texture(&texture, WIDTH, HEIGHT),
            Err(super::D3D11HwError::TextureFormat(_))
        ));
    }

    #[test]
    fn a_zero_copy_frame_downloaded_for_a_software_encoder_keeps_its_colours() {
        ffmpeg::init().unwrap();
        let device = frameever_enc_mediafoundation::d3d::create_d3d_device().unwrap();
        let texture = bars_texture(&device);
        let Ok(frames) = super::D3D11HwFrames::new(
            &device,
            DXGI_FORMAT_R8G8B8A8_UNORM,
            (WIDTH, HEIGHT),
            (WIDTH, HEIGHT),
            30,
        ) else {
            eprintln!("skipped: no D3D11 video processor on this machine");
            return;
        };
        let hw_frame = frames.frame_from_texture(&texture, WIDTH, HEIGHT).unwrap();
        let rgba = super::download(&hw_frame, format::Pixel::RGBA, (WIDTH, HEIGHT)).unwrap();
        let mut rgb = frame::Video::empty();
        ffmpeg::software::scaling::Context::get(
            format::Pixel::RGBA,
            WIDTH,
            HEIGHT,
            format::Pixel::RGB24,
            WIDTH,
            HEIGHT,
            ffmpeg::software::scaling::Flags::POINT,
        )
        .unwrap()
        .run(&rgba, &mut rgb)
        .unwrap();
        assert_bars(&rgb);
    }

    #[test]
    fn the_encoder_device_is_made_safe_for_the_capture_and_encoder_threads() {
        use windows::Win32::Graphics::Direct3D11::ID3D11Multithread;
        use windows::core::Interface;
        ffmpeg::init().unwrap();
        let device = frameever_enc_mediafoundation::d3d::create_d3d_device().unwrap();
        if super::D3D11HwFrames::new(
            &device,
            DXGI_FORMAT_R8G8B8A8_UNORM,
            (WIDTH, HEIGHT),
            (WIDTH, HEIGHT),
            30,
        )
        .is_err()
        {
            eprintln!("skipped: no D3D11 video processor on this machine");
            return;
        }
        let multithread: ID3D11Multithread = device.cast().unwrap();
        assert!(unsafe { multithread.GetMultithreadProtected() }.as_bool());
    }
}
