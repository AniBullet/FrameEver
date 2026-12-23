use std::{thread, time::Duration};

use ffmpeg::{
    Dictionary,
    codec::{codec::Codec, context, encoder},
    color,
    format::{self},
    frame,
    threading::Config,
};
use frameever_media_info::{Pixel, VideoInfo, ensure_even};
use tracing::{debug, error, info, trace, warn};

use crate::base::{EncoderBase, PacketSink};
#[cfg(windows)]
use crate::video::d3d11_hw::{self, D3D11HwFrames};
use crate::video::force_software_encoder;
use crate::video::h264_packet::H264PacketEncoder;
use crate::video::hardware_crash::{self, HardwareEncoderSession};
use crate::video::isolated_self_test;
#[cfg(windows)]
use crate::video::retired_encoder;
#[cfg(target_os = "macos")]
use crate::video::videotoolbox_hw::VideoToolboxHwFrames;
use std::sync::Arc;

fn is_420(format: ffmpeg::format::Pixel) -> bool {
    format
        .descriptor()
        .map(|desc| desc.log2_chroma_w() == 1 && desc.log2_chroma_h() == 1)
        .unwrap_or(false)
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum BitrateTarget {
    BitsPerPixel(f32),
    BitsPerSecond(u32),
}

impl BitrateTarget {
    pub fn bits_per_second(self, width: u32, height: u32, frame_rate: f32) -> usize {
        match self {
            Self::BitsPerPixel(bpp) => get_bitrate(width, height, frame_rate, bpp),
            Self::BitsPerSecond(bits_per_second) => (bits_per_second as usize).min(MAX_BITRATE),
        }
    }
}

#[derive(Clone)]
pub struct H264EncoderBuilder {
    bitrate_target: BitrateTarget,
    input_config: VideoInfo,
    preset: H264Preset,
    output_size: Option<(u32, u32)>,
    external_conversion: bool,
    encoder_priority_override: Option<&'static [&'static str]>,
    is_export: bool,
    crf: Option<u8>,
    native_nvenc: bool,
    #[cfg(target_os = "macos")]
    video_encoder: VideoEncoderChoice,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum H264Preset {
    Slow,
    Medium,
    Ultrafast,
    HighThroughput,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VideoEncoderChoice {
    #[default]
    Automatic,
    Hardware,
}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VideoToolboxHwInputSession {
    Realtime,
    NonRealtime,
}

#[derive(thiserror::Error, Debug)]
pub enum H264EncoderError {
    #[error("{0:?}")]
    FFmpeg(#[from] ffmpeg::Error),
    #[error("Codec not found")]
    CodecNotFound,
    #[error("Failed to configure RGB conversion for BT.709 limited-range video: {0}")]
    ColorConversion(ffmpeg::Error),
    #[error("Pixel format {0:?} not supported")]
    PixFmtNotSupported(Pixel),
    #[error("Invalid output dimensions {width}x{height}; expected non-zero even width and height")]
    InvalidOutputDimensions { width: u32, height: u32 },
    #[error("Hardware encoder self-test failed: {0}")]
    SelfTest(String),
    #[error("VideoToolbox hardware input unavailable: {0}")]
    VideoToolboxHwInput(String),
    #[error("D3D11 hardware input unavailable: {0}")]
    D3D11HwInput(String),
}

#[cfg(windows)]
fn open_native_nvenc(
    device: &windows::Win32::Graphics::Direct3D11::ID3D11Device,
    encoder: &encoder::Video,
    (width, height): (u32, u32),
    frame_rate: (i32, i32),
) -> Result<super::nvenc::NativeNvenc, super::nvenc::NativeNvencError> {
    let (bitrate, gop) = unsafe {
        let raw = encoder.as_ptr();
        ((*raw).bit_rate, (*raw).gop_size)
    };
    let fps = (frame_rate.0 as f64 / frame_rate.1.max(1) as f64)
        .round()
        .max(1.0) as u32;
    let time_base = encoder.time_base();
    let interval = ((f64::from(time_base.denominator())
        / f64::from(time_base.numerator().max(1))
        / f64::from(fps))
    .round() as i64)
        .max(1);
    super::nvenc::NativeNvenc::new(
        device,
        super::nvenc::NativeSettings {
            width,
            height,
            fps,
            bitrate: bitrate.clamp(1_000_000, u32::MAX as i64) as u32,
            gop: if gop > 0 { gop as u32 } else { fps * 2 },
        },
        interval,
    )
}

#[cfg(windows)]
unsafe fn replace_extradata(parameters: *mut ffmpeg::ffi::AVCodecParameters, header: &[u8]) {
    unsafe {
        if !(*parameters).extradata.is_null() {
            ffmpeg::ffi::av_freep(std::ptr::addr_of_mut!((*parameters).extradata).cast());
        }
        let buffer = ffmpeg::ffi::av_mallocz(
            header.len() + ffmpeg::ffi::AV_INPUT_BUFFER_PADDING_SIZE as usize,
        ) as *mut u8;
        std::ptr::copy_nonoverlapping(header.as_ptr(), buffer, header.len());
        (*parameters).extradata = buffer;
        (*parameters).extradata_size = header.len() as i32;
    }
}

fn is_hardware_h264(codec_name: &str) -> bool {
    matches!(
        codec_name,
        "h264_videotoolbox" | "h264_nvenc" | "h264_qsv" | "h264_amf" | "h264_mf"
    )
}

impl H264EncoderBuilder {
    pub const QUALITY_BPP: f32 = 0.3;
    pub const ULTRA_BPP: f32 = 1.0;
    pub const INSTANT_MODE_BPP: f32 = 0.15;

    pub fn new(input_config: VideoInfo) -> Self {
        Self {
            input_config,
            bitrate_target: BitrateTarget::BitsPerPixel(Self::QUALITY_BPP),
            preset: H264Preset::Ultrafast,
            output_size: None,
            external_conversion: false,
            encoder_priority_override: None,
            is_export: false,
            crf: None,
            native_nvenc: false,
            #[cfg(target_os = "macos")]
            video_encoder: VideoEncoderChoice::Automatic,
        }
    }

    pub fn with_native_nvenc(mut self, native_nvenc: bool) -> Self {
        self.native_nvenc = native_nvenc;
        self
    }

    #[cfg(target_os = "macos")]
    pub fn with_video_encoder(mut self, video_encoder: VideoEncoderChoice) -> Self {
        self.video_encoder = video_encoder;
        self
    }

    #[cfg(not(target_os = "macos"))]
    pub fn with_video_encoder(self, _video_encoder: VideoEncoderChoice) -> Self {
        self
    }

    pub fn with_preset(mut self, preset: H264Preset) -> Self {
        self.preset = preset;
        self
    }

    pub fn with_bpp(mut self, bpp: f32) -> Self {
        self.bitrate_target = BitrateTarget::BitsPerPixel(bpp);
        self
    }

    pub fn with_video_bitrate(mut self, video_bitrate: Option<u32>) -> Self {
        if let Some(bits_per_second) = video_bitrate {
            self.bitrate_target = BitrateTarget::BitsPerSecond(bits_per_second);
        }
        self
    }

    pub fn with_output_size(mut self, width: u32, height: u32) -> Result<Self, H264EncoderError> {
        if width == 0 || height == 0 {
            return Err(H264EncoderError::InvalidOutputDimensions { width, height });
        }

        self.output_size = Some((width, height));
        Ok(self)
    }

    pub fn with_external_conversion(mut self) -> Self {
        self.external_conversion = true;
        self
    }

    pub fn with_export_priority(mut self) -> Self {
        if let Some(priority) = export_encoder_priority_override(&self.input_config, self.preset) {
            self.encoder_priority_override = Some(priority);
        }
        self
    }

    pub fn with_export_settings(mut self) -> Self {
        self.is_export = true;
        self
    }

    pub fn with_crf(mut self, crf: u8) -> Self {
        self.crf = Some(crf);
        self
    }

    pub fn with_encoder_priority_override(mut self, codecs: &'static [&'static str]) -> Self {
        self.encoder_priority_override = Some(codecs);
        self
    }

    pub fn build(
        self,
        output: &mut format::context::Output,
    ) -> Result<H264Encoder, H264EncoderError> {
        let input_config = self.input_config;
        let (raw_width, raw_height) = self
            .output_size
            .unwrap_or((input_config.width, input_config.height));

        let output_width = ensure_even(raw_width);
        let output_height = ensure_even(raw_height);

        if raw_width != output_width || raw_height != output_height {
            warn!(
                raw_width,
                raw_height,
                output_width,
                output_height,
                "Auto-adjusted odd dimensions to even for H264 encoding"
            );
        }

        let candidates = get_codec_and_options(
            &input_config,
            self.preset,
            self.encoder_priority_override,
            self.is_export,
            self.crf,
        );
        if candidates.is_empty() {
            return Err(H264EncoderError::CodecNotFound);
        }

        let mut last_error = None;

        for (codec, encoder_options) in candidates {
            let codec_name = codec.name().to_string();

            if let Some(reason) = unsupported_frame_size(&codec_name, output_width, output_height) {
                info!(
                    encoder = %codec_name,
                    %reason,
                    "Skipping hardware H264 encoder that cannot take this frame size"
                );
                last_error = Some(H264EncoderError::SelfTest(reason));
                continue;
            }

            let hardware_session =
                is_hardware_h264(&codec_name).then(|| HardwareEncoderSession::begin(&codec_name));
            if hardware_session.is_some()
                && let Err(reason) = cached_hardware_self_test(
                    codec,
                    &encoder_options,
                    &input_config,
                    output_width,
                    output_height,
                    self.bitrate_target,
                    self.crf,
                )
            {
                warn!(
                    encoder = %codec_name,
                    %reason,
                    "Hardware H264 encoder failed pre-flight self-test, trying next candidate"
                );
                last_error = Some(H264EncoderError::SelfTest(reason));
                continue;
            }

            match Self::build_with_codec(
                codec,
                encoder_options,
                &input_config,
                output,
                output_width,
                output_height,
                self.bitrate_target,
                self.external_conversion,
                self.crf,
            ) {
                Ok(mut encoder) => {
                    let is_hardware = is_hardware_h264(&codec_name);
                    encoder.software_fallback = Some(Box::new(self.clone()));
                    encoder.hardware_session = hardware_session;
                    let fps =
                        input_config.frame_rate.0 as f32 / input_config.frame_rate.1.max(1) as f32;
                    if is_hardware {
                        info!(
                            encoder = %codec_name,
                            width = input_config.width,
                            height = input_config.height,
                            fps = fps,
                            "Selected hardware H264 encoder"
                        );
                    } else {
                        let is_high_throughput =
                            requires_software_encoder(&input_config, self.preset, self.is_export);
                        if is_high_throughput {
                            warn!(
                                encoder = %codec_name,
                                width = input_config.width,
                                height = input_config.height,
                                fps = fps,
                                preset = ?self.preset,
                                "Using SOFTWARE encoder for high throughput (hardware cannot keep up at this resolution/fps)"
                            );
                        } else {
                            warn!(
                                encoder = %codec_name,
                                width = input_config.width,
                                height = input_config.height,
                                fps = fps,
                                "Using SOFTWARE H264 encoder (high CPU usage expected)"
                            );
                        }
                    }
                    return Ok(encoder);
                }
                Err(err) => {
                    debug!("Encoder {} init failed: {:?}", codec_name, err);
                    last_error = Some(err);
                }
            }
        }

        Err(last_error.unwrap_or(H264EncoderError::CodecNotFound))
    }

    #[allow(clippy::too_many_arguments)]
    fn build_with_codec(
        codec: Codec,
        encoder_options: Dictionary<'static>,
        input_config: &VideoInfo,
        output: &mut format::context::Output,
        output_width: u32,
        output_height: u32,
        bitrate_target: BitrateTarget,
        external_conversion: bool,
        crf: Option<u8>,
    ) -> Result<H264Encoder, H264EncoderError> {
        let OpenedVideoEncoder {
            encoder,
            converter,
            converted_frame_pool,
            output_format,
            output_width,
            output_height,
            input_format,
            input_width,
            input_height,
        } = open_video_encoder(
            codec,
            encoder_options,
            input_config,
            output_width,
            output_height,
            bitrate_target,
            external_conversion,
            crf,
        )?;

        let mut output_stream = output.add_stream(codec)?;
        let stream_index = output_stream.index();
        output_stream.set_time_base((1, H264Encoder::TIME_BASE));
        output_stream.set_rate(input_config.frame_rate);
        output_stream.set_parameters(&encoder);

        Ok(H264Encoder {
            base: EncoderBase::new(stream_index),
            encoder,
            converter,
            output_format,
            output_width,
            output_height,
            input_format,
            input_width,
            input_height,
            converted_frame_pool,
            #[cfg(target_os = "macos")]
            videotoolbox_hw: None,
            #[cfg(windows)]
            d3d11_hw: None,
            software_fallback: None,
            #[cfg(test)]
            injected_failure: None,
            hardware_session: None,
            #[cfg(windows)]
            native_nvenc: None,
        })
    }

    fn open_software(
        &self,
        output_width: u32,
        output_height: u32,
    ) -> Result<OpenedVideoEncoder, H264EncoderError> {
        let (codec, encoder_options) = get_codec_and_options(
            &self.input_config,
            self.preset,
            Some(&["libx264"]),
            self.is_export,
            self.crf,
        )
        .into_iter()
        .next()
        .ok_or(H264EncoderError::CodecNotFound)?;
        open_video_encoder(
            codec,
            encoder_options,
            &self.input_config,
            output_width,
            output_height,
            self.bitrate_target,
            self.external_conversion,
            self.crf,
        )
    }

    /// Builds an `h264_videotoolbox` encoder that consumes IOSurface-backed
    /// NV12 CVPixelBuffers directly (`AV_PIX_FMT_VIDEOTOOLBOX`), skipping the
    /// per-frame CPU plane copy a software-input encoder requires. Frames are
    /// queued through [`H264Encoder::wrap_videotoolbox_pixel_buffer`].
    ///
    /// Fails (so the caller can fall back to the software-input path) when
    /// the input is not NV12, scaling is requested, the target frame rate
    /// exceeds VideoToolbox's estimated capability, or the hardware contexts
    /// cannot be created.
    #[cfg(target_os = "macos")]
    pub fn build_videotoolbox_hw_input(
        self,
        output: &mut format::context::Output,
    ) -> Result<H264Encoder, H264EncoderError> {
        let input_config = self.input_config;
        let software_fallback = Box::new(self.clone());

        if input_config.pixel_format != ffmpeg::format::Pixel::NV12 {
            return Err(H264EncoderError::VideoToolboxHwInput(format!(
                "input pixel format {:?} is not NV12",
                input_config.pixel_format
            )));
        }
        if let Some((width, height)) = self.output_size
            && (width != input_config.width || height != input_config.height)
        {
            return Err(H264EncoderError::VideoToolboxHwInput(format!(
                "scaling {}x{} -> {}x{} requires the software input path",
                input_config.width, input_config.height, width, height
            )));
        }
        let output_width = input_config.width;
        let output_height = input_config.height;
        if !output_width.is_multiple_of(2) || !output_height.is_multiple_of(2) {
            return Err(H264EncoderError::InvalidOutputDimensions {
                width: output_width,
                height: output_height,
            });
        }
        let session = self.videotoolbox_hw_input_session()?;
        let codec =
            encoder::find_by_name("h264_videotoolbox").ok_or(H264EncoderError::CodecNotFound)?;
        let encoder_options = self.videotoolbox_hw_input_options(session)?;

        let hw_frames = VideoToolboxHwFrames::new(output_width, output_height)
            .map_err(|e| H264EncoderError::VideoToolboxHwInput(e.to_string()))?;

        let thread_count = thread::available_parallelism()
            .map(|v| v.get())
            .unwrap_or(1);

        let encoder = {
            let mut encoder_ctx = context::Context::new_with_codec(codec);
            encoder_ctx.set_threading(Config::count(thread_count));
            let mut encoder = encoder_ctx.encoder().video()?;

            encoder.set_width(output_width);
            encoder.set_height(output_height);
            encoder.set_format(ffmpeg::format::Pixel::VIDEOTOOLBOX);
            encoder.set_time_base(input_config.time_base);
            encoder.set_frame_rate(Some(input_config.frame_rate));
            encoder.set_colorspace(color::Space::BT709);
            encoder.set_color_range(color::Range::MPEG);
            unsafe {
                (*encoder.as_mut_ptr()).color_primaries =
                    ffmpeg::ffi::AVColorPrimaries::AVCOL_PRI_BT709;
                (*encoder.as_mut_ptr()).color_trc =
                    ffmpeg::ffi::AVColorTransferCharacteristic::AVCOL_TRC_BT709;
            }

            let bitrate = self.bitrate_target.bits_per_second(
                output_width,
                output_height,
                input_config.frame_rate.0 as f32 / input_config.frame_rate.1 as f32,
            );
            encoder.set_bit_rate(bitrate);
            if session == VideoToolboxHwInputSession::Realtime {
                encoder.set_max_bit_rate(bitrate * 3 / 2);
            }

            unsafe { hw_frames.attach_to_encoder(encoder.as_mut_ptr()) };

            encoder.open_as_with(codec, encoder_options)?
        };

        let mut output_stream = output.add_stream(codec)?;
        let stream_index = output_stream.index();
        output_stream.set_time_base((1, H264Encoder::TIME_BASE));
        output_stream.set_rate(input_config.frame_rate);
        output_stream.set_parameters(&encoder);

        info!(
            width = output_width,
            height = output_height,
            fps = input_config.frame_rate.0 as f32 / input_config.frame_rate.1.max(1) as f32,
            video_encoder = ?self.video_encoder,
            ?session,
            "Selected hardware H264 encoder with zero-copy VideoToolbox input"
        );

        Ok(H264Encoder {
            base: EncoderBase::new(stream_index),
            encoder,
            converter: None,
            output_format: ffmpeg::format::Pixel::VIDEOTOOLBOX,
            output_width,
            output_height,
            input_format: input_config.pixel_format,
            input_width: input_config.width,
            input_height: input_config.height,
            converted_frame_pool: None,
            videotoolbox_hw: Some(Arc::new(hw_frames)),
            software_fallback: Some(software_fallback),
            #[cfg(test)]
            injected_failure: None,
            hardware_session: None,
            #[cfg(windows)]
            native_nvenc: None,
        })
    }

    #[cfg(windows)]
    fn open_d3d11_hw_input(
        &self,
        device: &windows::Win32::Graphics::Direct3D11::ID3D11Device,
    ) -> Result<D3D11HwOpened, H264EncoderError> {
        let unavailable = |reason: String| H264EncoderError::D3D11HwInput(reason);
        let input_config = self.input_config;
        let texture_format = match input_config.pixel_format {
            ffmpeg::format::Pixel::RGBA => {
                windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM
            }
            ffmpeg::format::Pixel::BGRA => {
                windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM
            }
            other => return Err(unavailable(format!("input pixel format {other:?}"))),
        };
        let input_size = (input_config.width, input_config.height);
        let (raw_width, raw_height) = self.output_size.unwrap_or(input_size);
        let (width, height) = (ensure_even(raw_width), ensure_even(raw_height));
        if width == 0 || height == 0 {
            return Err(H264EncoderError::InvalidOutputDimensions { width, height });
        }
        let Some((codec, encoder_options)) = get_codec_and_options(
            &input_config,
            self.preset,
            self.encoder_priority_override,
            self.is_export,
            self.crf,
        )
        .into_iter()
        .next() else {
            return Err(H264EncoderError::CodecNotFound);
        };
        if codec.name() != "h264_nvenc" {
            return Err(unavailable(format!(
                "the chosen encoder is {}",
                codec.name()
            )));
        }
        if let Some(reason) = unsupported_frame_size(codec.name(), width, height) {
            return Err(unavailable(reason));
        }
        let hardware_session = HardwareEncoderSession::begin(codec.name());
        if !self.native_nvenc {
            cached_hardware_self_test(
                codec,
                &encoder_options,
                &input_config,
                width,
                height,
                self.bitrate_target,
                self.crf,
            )
            .map_err(H264EncoderError::SelfTest)?;
        }

        let fps = input_config.frame_rate.0 / input_config.frame_rate.1.max(1);
        let hw_frames = D3D11HwFrames::new(
            device,
            texture_format,
            input_size,
            (width, height),
            fps as u32,
        )
        .map_err(|error| unavailable(error.to_string()))?;

        let encoder = {
            let mut encoder_ctx = context::Context::new_with_codec(codec);
            encoder_ctx.set_threading(Config::count(1));
            let mut encoder = encoder_ctx.encoder().video()?;
            encoder.set_width(width);
            encoder.set_height(height);
            encoder.set_format(ffmpeg::format::Pixel::D3D11);
            encoder.set_time_base(input_config.time_base);
            encoder.set_frame_rate(Some(input_config.frame_rate));
            encoder.set_colorspace(color::Space::BT709);
            encoder.set_color_range(color::Range::MPEG);
            unsafe {
                (*encoder.as_mut_ptr()).color_primaries =
                    ffmpeg::ffi::AVColorPrimaries::AVCOL_PRI_BT709;
                (*encoder.as_mut_ptr()).color_trc =
                    ffmpeg::ffi::AVColorTransferCharacteristic::AVCOL_TRC_BT709;
            }
            let bitrate = self.bitrate_target.bits_per_second(
                width,
                height,
                input_config.frame_rate.0 as f32 / input_config.frame_rate.1.max(1) as f32,
            );
            encoder.set_bit_rate(bitrate);
            encoder.set_max_bit_rate(bitrate * 3 / 2);
            unsafe { hw_frames.attach_to_encoder(encoder.as_mut_ptr()) };
            encoder.open_as_with(codec, encoder_options)?
        };

        Ok(D3D11HwOpened {
            codec,
            encoder,
            hw_frames,
            hardware_session,
            width,
            height,
        })
    }

    #[cfg(windows)]
    pub fn build_d3d11_hw_input(
        self,
        output: &mut format::context::Output,
        device: &windows::Win32::Graphics::Direct3D11::ID3D11Device,
    ) -> Result<H264Encoder, H264EncoderError> {
        let D3D11HwOpened {
            codec,
            encoder,
            hw_frames,
            hardware_session,
            width,
            height,
        } = self.open_d3d11_hw_input(device)?;
        let input_config = self.input_config;
        let input_size = (input_config.width, input_config.height);
        let software_fallback = self.clone();

        let mut output_stream = output.add_stream(codec)?;
        let stream_index = output_stream.index();
        output_stream.set_time_base((1, H264Encoder::TIME_BASE));
        output_stream.set_rate(input_config.frame_rate);
        output_stream.set_parameters(&encoder);
        let native_nvenc = if self.native_nvenc && codec.name() == "h264_nvenc" {
            open_native_nvenc(
                device,
                &encoder,
                (width, height),
                (input_config.frame_rate.0, input_config.frame_rate.1),
            )
            .inspect_err(|error| warn!(%error, "Direct NVENC unavailable, encoding through FFmpeg"))
            .ok()
            .inspect(|native| unsafe {
                replace_extradata(
                    output_stream.parameters().as_mut_ptr(),
                    native.sequence_header(),
                )
            })
            .map(Box::new)
        } else {
            None
        };

        info!(
            width,
            height,
            fps = input_config.frame_rate.0 as f32 / input_config.frame_rate.1.max(1) as f32,
            native_nvenc = native_nvenc.is_some(),
            "Selected hardware H264 encoder with zero-copy D3D11 input"
        );

        Ok(H264Encoder {
            base: EncoderBase::new(stream_index),
            encoder,
            converter: None,
            output_format: ffmpeg::format::Pixel::D3D11,
            output_width: width,
            output_height: height,
            input_format: input_config.pixel_format,
            input_width: input_size.0,
            input_height: input_size.1,
            converted_frame_pool: None,
            d3d11_hw: Some(Arc::new(hw_frames)),
            software_fallback: Some(Box::new(software_fallback)),
            #[cfg(test)]
            injected_failure: None,
            hardware_session: Some(hardware_session),
            native_nvenc,
        })
    }

    #[cfg(target_os = "macos")]
    fn videotoolbox_hw_input_session(
        &self,
    ) -> Result<VideoToolboxHwInputSession, H264EncoderError> {
        let past_ceiling =
            requires_software_encoder(&self.input_config, self.preset, self.is_export);
        let session = if past_ceiling
            && self.video_encoder == VideoEncoderChoice::Hardware
            && self.preset != H264Preset::HighThroughput
        {
            VideoToolboxHwInputSession::NonRealtime
        } else {
            VideoToolboxHwInputSession::Realtime
        };
        if force_software_encoder()
            || (past_ceiling && session == VideoToolboxHwInputSession::Realtime)
        {
            return Err(H264EncoderError::VideoToolboxHwInput(
                "software encoder required for this resolution/frame rate".to_string(),
            ));
        }
        if self.crf.is_some() {
            return Err(H264EncoderError::VideoToolboxHwInput(
                "CRF encoding uses libx264".to_string(),
            ));
        }
        Ok(session)
    }

    #[cfg(target_os = "macos")]
    fn videotoolbox_hw_input_options(
        &self,
        session: VideoToolboxHwInputSession,
    ) -> Result<Dictionary<'static>, H264EncoderError> {
        match session {
            VideoToolboxHwInputSession::Realtime => get_codec_and_options(
                &self.input_config,
                self.preset,
                Some(&["h264_videotoolbox"]),
                self.is_export,
                None,
            )
            .into_iter()
            .next()
            .map(|(_, options)| options)
            .ok_or(H264EncoderError::CodecNotFound),
            VideoToolboxHwInputSession::NonRealtime => {
                if without_crashed_encoders(&["h264_videotoolbox"], |name| {
                    hardware_crash::hardware_encoder_disabled(name)
                })
                .is_empty()
                {
                    return Err(H264EncoderError::CodecNotFound);
                }
                Ok(videotoolbox_recording_options(false))
            }
        }
    }

    #[cfg(windows)]
    pub fn build_standalone_d3d11_hw_input(
        self,
        device: &windows::Win32::Graphics::Direct3D11::ID3D11Device,
    ) -> Result<H264PacketEncoder, H264EncoderError> {
        let D3D11HwOpened {
            codec,
            encoder,
            hw_frames,
            hardware_session,
            width,
            height,
        } = self.open_d3d11_hw_input(device)?;
        let input_config = &self.input_config;
        info!(
            width,
            height, "Selected standalone hardware H264 encoder with zero-copy D3D11 input"
        );
        let mut packet_encoder = H264PacketEncoder::from_opened(
            OpenedVideoEncoder {
                encoder,
                converter: None,
                converted_frame_pool: None,
                output_format: ffmpeg::format::Pixel::D3D11,
                output_width: width,
                output_height: height,
                input_format: input_config.pixel_format,
                input_width: input_config.width,
                input_height: input_config.height,
            },
            codec.name().to_string(),
            input_config.time_base,
            input_config.frame_rate,
        );
        packet_encoder.hardware_session = Some(hardware_session);
        packet_encoder.d3d11_hw = Some(Arc::new(hw_frames));
        Ok(packet_encoder)
    }

    pub fn build_standalone(self) -> Result<H264PacketEncoder, H264EncoderError> {
        let input_config = self.input_config;
        let (raw_width, raw_height) = self
            .output_size
            .unwrap_or((input_config.width, input_config.height));

        let output_width = ensure_even(raw_width);
        let output_height = ensure_even(raw_height);

        if raw_width != output_width || raw_height != output_height {
            warn!(
                raw_width,
                raw_height,
                output_width,
                output_height,
                "Auto-adjusted odd dimensions to even for H264 encoding (standalone)"
            );
        }

        let candidates = get_codec_and_options(
            &input_config,
            self.preset,
            self.encoder_priority_override,
            self.is_export,
            self.crf,
        );
        if candidates.is_empty() {
            return Err(H264EncoderError::CodecNotFound);
        }

        let mut last_error = None;

        for (codec, encoder_options) in candidates {
            let codec_name = codec.name().to_string();

            if let Some(reason) = unsupported_frame_size(&codec_name, output_width, output_height) {
                info!(
                    encoder = %codec_name,
                    %reason,
                    "Skipping hardware H264 encoder that cannot take this frame size"
                );
                last_error = Some(H264EncoderError::SelfTest(reason));
                continue;
            }

            let hardware_session =
                is_hardware_h264(&codec_name).then(|| HardwareEncoderSession::begin(&codec_name));
            if hardware_session.is_some()
                && let Err(reason) = cached_hardware_self_test(
                    codec,
                    &encoder_options,
                    &input_config,
                    output_width,
                    output_height,
                    self.bitrate_target,
                    self.crf,
                )
            {
                warn!(
                    encoder = %codec_name,
                    %reason,
                    "Hardware H264 encoder failed pre-flight self-test, trying next candidate"
                );
                last_error = Some(H264EncoderError::SelfTest(reason));
                continue;
            }

            match Self::build_standalone_with_codec(
                codec,
                encoder_options,
                &input_config,
                output_width,
                output_height,
                self.bitrate_target,
                self.external_conversion,
                self.crf,
            ) {
                Ok(mut encoder) => {
                    encoder.hardware_session = hardware_session;
                    let fps =
                        input_config.frame_rate.0 as f32 / input_config.frame_rate.1.max(1) as f32;
                    debug!(
                        encoder = %codec_name,
                        input_width = input_config.width,
                        input_height = input_config.height,
                        output_width = output_width,
                        output_height = output_height,
                        fps = fps,
                        "Selected standalone H264 encoder"
                    );
                    return Ok(encoder);
                }
                Err(err) => {
                    debug!("Standalone encoder {} init failed: {:?}", codec_name, err);
                    last_error = Some(err);
                }
            }
        }

        Err(last_error.unwrap_or(H264EncoderError::CodecNotFound))
    }

    #[allow(clippy::too_many_arguments)]
    fn build_standalone_with_codec(
        codec: Codec,
        encoder_options: Dictionary<'static>,
        input_config: &VideoInfo,
        output_width: u32,
        output_height: u32,
        bitrate_target: BitrateTarget,
        external_conversion: bool,
        crf: Option<u8>,
    ) -> Result<H264PacketEncoder, H264EncoderError> {
        let opened = open_video_encoder_with_flags(
            codec,
            encoder_options,
            input_config,
            output_width,
            output_height,
            bitrate_target,
            external_conversion,
            crf,
            true,
        )?;
        let codec_name = codec.name().to_string();
        Ok(H264PacketEncoder::from_opened(
            opened,
            codec_name,
            input_config.time_base,
            input_config.frame_rate,
        ))
    }
}

#[cfg(windows)]
struct D3D11HwOpened {
    codec: Codec,
    encoder: encoder::Video,
    hw_frames: D3D11HwFrames,
    hardware_session: HardwareEncoderSession,
    width: u32,
    height: u32,
}

pub(crate) struct OpenedVideoEncoder {
    pub encoder: encoder::Video,
    pub converter: Option<ffmpeg::software::scaling::Context>,
    pub converted_frame_pool: Option<frame::Video>,
    pub output_format: format::Pixel,
    pub output_width: u32,
    pub output_height: u32,
    pub input_format: format::Pixel,
    pub input_width: u32,
    pub input_height: u32,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn open_video_encoder(
    codec: Codec,
    encoder_options: Dictionary<'static>,
    input_config: &VideoInfo,
    output_width: u32,
    output_height: u32,
    bitrate_target: BitrateTarget,
    external_conversion: bool,
    crf: Option<u8>,
) -> Result<OpenedVideoEncoder, H264EncoderError> {
    open_video_encoder_inner(
        codec,
        encoder_options,
        input_config,
        output_width,
        output_height,
        bitrate_target,
        external_conversion,
        crf,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn open_video_encoder_with_flags(
    codec: Codec,
    encoder_options: Dictionary<'static>,
    input_config: &VideoInfo,
    output_width: u32,
    output_height: u32,
    bitrate_target: BitrateTarget,
    external_conversion: bool,
    crf: Option<u8>,
    global_header: bool,
) -> Result<OpenedVideoEncoder, H264EncoderError> {
    open_video_encoder_inner(
        codec,
        encoder_options,
        input_config,
        output_width,
        output_height,
        bitrate_target,
        external_conversion,
        crf,
        global_header,
    )
}

fn configure_rgb_converter(
    converter: &mut ffmpeg::software::scaling::Context,
    input: format::Pixel,
    output: format::Pixel,
) -> Result<(), H264EncoderError> {
    // The encoded YUV contract below is limited range.
    super::colour::use_bt709_for_rgb_input(converter, input, output)
        .map_err(H264EncoderError::ColorConversion)
}

#[allow(clippy::too_many_arguments)]
fn open_video_encoder_inner(
    codec: Codec,
    encoder_options: Dictionary<'static>,
    input_config: &VideoInfo,
    output_width: u32,
    output_height: u32,
    bitrate_target: BitrateTarget,
    external_conversion: bool,
    crf: Option<u8>,
    global_header: bool,
) -> Result<OpenedVideoEncoder, H264EncoderError> {
    let encoder_supports_input_format = codec
        .video()
        .ok()
        .and_then(|codec_video| codec_video.formats())
        .is_some_and(|mut formats| formats.any(|f| f == input_config.pixel_format));

    let mut needs_pixel_conversion = false;

    let output_format = if encoder_supports_input_format {
        input_config.pixel_format
    } else {
        needs_pixel_conversion = true;
        if codec.name() == "libx264" {
            ffmpeg::format::Pixel::YUV420P
        } else {
            ffmpeg::format::Pixel::NV12
        }
    };

    debug!(
        encoder = %codec.name(),
        input_format = ?input_config.pixel_format,
        output_format = ?output_format,
        needs_pixel_conversion = needs_pixel_conversion,
        external_conversion = external_conversion,
        "Encoder pixel format configuration"
    );

    if is_420(output_format)
        && (!output_width.is_multiple_of(2) || !output_height.is_multiple_of(2))
    {
        return Err(H264EncoderError::InvalidOutputDimensions {
            width: output_width,
            height: output_height,
        });
    }

    let needs_scaling = output_width != input_config.width || output_height != input_config.height;

    if needs_scaling && !external_conversion {
        debug!(
            "Scaling video frames for H264 encoding from {}x{} to {}x{}",
            input_config.width, input_config.height, output_width, output_height
        );
    }

    let converter = if external_conversion {
        debug!(
            output_format = ?output_format,
            output_width = output_width,
            output_height = output_height,
            "External conversion enabled, skipping internal converter"
        );
        None
    } else if needs_pixel_conversion || needs_scaling {
        let flags = if needs_scaling {
            ffmpeg::software::scaling::flag::Flags::BICUBIC
        } else {
            ffmpeg::software::scaling::flag::Flags::FAST_BILINEAR
        };

        match ffmpeg::software::scaling::Context::get(
            input_config.pixel_format,
            input_config.width,
            input_config.height,
            output_format,
            output_width,
            output_height,
            flags,
        ) {
            Ok(mut context) => {
                configure_rgb_converter(&mut context, input_config.pixel_format, output_format)?;
                debug!(
                    encoder = %codec.name(),
                    src_format = ?input_config.pixel_format,
                    src_size = %format!("{}x{}", input_config.width, input_config.height),
                    dst_format = ?output_format,
                    dst_size = %format!("{}x{}", output_width, output_height),
                    needs_scaling = needs_scaling,
                    "Created SOFTWARE scaler for pixel format conversion (CPU-intensive)"
                );
                Some(context)
            }
            Err(e) => {
                if needs_pixel_conversion {
                    error!(
                        "Failed to create converter from {:?} to {:?}: {:?}",
                        input_config.pixel_format, output_format, e
                    );
                    return Err(H264EncoderError::PixFmtNotSupported(
                        input_config.pixel_format,
                    ));
                }

                return Err(H264EncoderError::FFmpeg(e));
            }
        }
    } else {
        debug!(
            encoder = %codec.name(),
            "No pixel format conversion needed (zero-copy path)"
        );
        None
    };

    let thread_count = thread::available_parallelism()
        .map(|v| v.get())
        .unwrap_or(1);

    let encoder = {
        let mut encoder_ctx = context::Context::new_with_codec(codec);
        encoder_ctx.set_threading(Config::count(thread_count));
        let mut encoder = encoder_ctx.encoder().video()?;

        encoder.set_width(output_width);
        encoder.set_height(output_height);
        encoder.set_format(output_format);
        encoder.set_time_base(input_config.time_base);
        encoder.set_frame_rate(Some(input_config.frame_rate));
        encoder.set_colorspace(color::Space::BT709);
        encoder.set_color_range(color::Range::MPEG);
        unsafe {
            (*encoder.as_mut_ptr()).color_primaries =
                ffmpeg::ffi::AVColorPrimaries::AVCOL_PRI_BT709;
            (*encoder.as_mut_ptr()).color_trc =
                ffmpeg::ffi::AVColorTransferCharacteristic::AVCOL_TRC_BT709;
            if global_header {
                (*encoder.as_mut_ptr()).flags |= ffmpeg::ffi::AV_CODEC_FLAG_GLOBAL_HEADER as i32;
            }
        }

        if crf.is_some() {
            encoder.set_bit_rate(0);
        } else {
            let bitrate = bitrate_target.bits_per_second(
                output_width,
                output_height,
                input_config.frame_rate.0 as f32 / input_config.frame_rate.1 as f32,
            );
            encoder.set_bit_rate(bitrate);
            encoder.set_max_bit_rate(bitrate * 3 / 2);
        }

        encoder.open_as_with(codec, encoder_options)?
    };

    let converted_frame_pool = if converter.is_some() {
        Some(frame::Video::new(
            output_format,
            output_width,
            output_height,
        ))
    } else {
        None
    };

    Ok(OpenedVideoEncoder {
        encoder,
        converter,
        converted_frame_pool,
        output_format,
        output_width,
        output_height,
        input_format: input_config.pixel_format,
        input_width: input_config.width,
        input_height: input_config.height,
    })
}

pub struct H264Encoder {
    base: EncoderBase,
    encoder: encoder::Video,
    converter: Option<ffmpeg::software::scaling::Context>,
    output_format: format::Pixel,
    output_width: u32,
    output_height: u32,
    input_format: format::Pixel,
    input_width: u32,
    input_height: u32,
    converted_frame_pool: Option<frame::Video>,
    #[cfg(target_os = "macos")]
    videotoolbox_hw: Option<Arc<VideoToolboxHwFrames>>,
    #[cfg(windows)]
    d3d11_hw: Option<Arc<D3D11HwFrames>>,
    software_fallback: Option<Box<H264EncoderBuilder>>,
    #[cfg(test)]
    injected_failure: Option<InjectedCodecFailure>,
    hardware_session: Option<HardwareEncoderSession>,
    #[cfg(windows)]
    native_nvenc: Option<Box<super::nvenc::NativeNvenc>>,
}

#[cfg(test)]
#[derive(Clone, Copy)]
struct InjectedCodecFailure {
    frames_until_failure: usize,
    error: ffmpeg::Error,
    healthy_frames_between_failures: Option<usize>,
    #[cfg(windows)]
    posing_as: Option<&'static str>,
    #[cfg(windows)]
    retire_hold: Option<&'static retired_encoder::DropHold>,
}

pub struct ConversionRequirements {
    pub input_format: format::Pixel,
    pub input_width: u32,
    pub input_height: u32,
    pub output_format: format::Pixel,
    pub output_width: u32,
    pub output_height: u32,
    pub needs_conversion: bool,
}

#[derive(thiserror::Error, Debug)]
pub enum QueueFrameError {
    #[error("Converter: {0}")]
    Converter(ffmpeg::Error),
    #[error("Encode: {0}")]
    Encode(ffmpeg::Error),
}

impl H264Encoder {
    const TIME_BASE: i32 = 90000;

    pub fn builder(input_config: VideoInfo) -> H264EncoderBuilder {
        H264EncoderBuilder::new(input_config)
    }

    /// Whether this encoder was built with
    /// [`H264EncoderBuilder::build_videotoolbox_hw_input`] and expects
    /// wrapped CVPixelBuffer frames instead of software frames.
    #[cfg(target_os = "macos")]
    pub fn is_videotoolbox_hw_input(&self) -> bool {
        self.videotoolbox_hw.is_some()
    }

    /// Wraps an IOSurface-backed NV12 `CVPixelBufferRef` as a frame this
    /// encoder can queue directly. Only available on encoders built with
    /// [`H264EncoderBuilder::build_videotoolbox_hw_input`].
    ///
    /// # Safety
    /// `pixel_buffer` must be a valid `CVPixelBufferRef` matching the
    /// encoder's dimensions with a biplanar 4:2:0 pixel format.
    #[cfg(target_os = "macos")]
    pub unsafe fn wrap_videotoolbox_pixel_buffer(
        &self,
        pixel_buffer: *mut std::ffi::c_void,
    ) -> Result<frame::Video, H264EncoderError> {
        let hw_frames = self.videotoolbox_hw.as_ref().ok_or_else(|| {
            H264EncoderError::VideoToolboxHwInput(
                "encoder was not built for VideoToolbox hardware input".to_string(),
            )
        })?;
        unsafe { hw_frames.wrap_pixel_buffer(pixel_buffer) }
            .map_err(|e| H264EncoderError::VideoToolboxHwInput(e.to_string()))
    }

    #[cfg(windows)]
    pub fn is_d3d11_hw_input(&self) -> bool {
        self.d3d11_hw.is_some()
    }

    #[cfg(windows)]
    pub fn queue_texture_to<S: PacketSink + ?Sized>(
        &mut self,
        picture: &windows::Win32::Graphics::Direct3D11::ID3D11Texture2D,
        timestamp: Duration,
        output: &mut S,
    ) -> Result<super::nvenc::Queued, QueueFrameError> {
        let Some(native) = &mut self.native_nvenc else {
            return Err(QueueFrameError::Encode(ffmpeg::Error::InvalidData));
        };
        let encoded = native.ready();
        self.base
            .write_encoded(encoded, output, &self.encoder)
            .map_err(QueueFrameError::Encode)?;
        if let Some(error) = native.failure() {
            warn!(%error, "Direct NVENC failed");
            return Err(QueueFrameError::Encode(ffmpeg::Error::External));
        }
        let mut stamp = frame::Video::empty();
        self.base
            .update_pts(&mut stamp, timestamp, &mut self.encoder);
        let queued = native
            .queue(picture, stamp.pts().unwrap_or_default())
            .map_err(|error| {
                warn!(%error, "Direct NVENC could not take a frame");
                QueueFrameError::Encode(ffmpeg::Error::External)
            })?;
        Ok(queued)
    }

    #[cfg(windows)]
    pub(crate) fn finish_native_nvenc<S: PacketSink + ?Sized>(
        &mut self,
        output: &mut S,
    ) -> Result<(), ffmpeg::Error> {
        let Some(native) = &mut self.native_nvenc else {
            return Ok(());
        };
        let encoded = native.finish();
        self.base.write_encoded(encoded, output, &self.encoder)
    }

    #[cfg(all(test, windows))]
    pub(crate) fn break_native_nvenc_after(&self, frames: usize) {
        if let Some(native) = &self.native_nvenc {
            native.break_after(frames);
        }
    }

    pub fn is_native_nvenc(&self) -> bool {
        #[cfg(windows)]
        return self.native_nvenc.is_some();
        #[cfg(not(windows))]
        false
    }

    #[cfg(windows)]
    pub fn d3d11_frame(
        &self,
        texture: &windows::Win32::Graphics::Direct3D11::ID3D11Texture2D,
        width: u32,
        height: u32,
    ) -> Result<frame::Video, d3d11_hw::D3D11HwError> {
        self.d3d11_hw
            .as_ref()
            .ok_or(d3d11_hw::D3D11HwError::NotZeroCopy)?
            .frame_from_texture(texture, width, height)
    }

    pub fn is_hardware(&self) -> bool {
        #[cfg(test)]
        if self.injected_failure.is_some() {
            return true;
        }
        self.encoder
            .codec()
            .is_some_and(|codec| is_hardware_h264(codec.name()))
    }

    pub fn codec_name(&self) -> String {
        self.encoder
            .codec()
            .map(|codec| codec.name().to_string())
            .unwrap_or_default()
    }

    pub fn can_replace_with_software(&self) -> bool {
        self.software_fallback.is_some() && self.is_hardware()
    }

    pub fn replace_with_software(&mut self) -> Result<(), H264EncoderError> {
        let builder = self
            .software_fallback
            .take()
            .ok_or(H264EncoderError::CodecNotFound)?;
        let opened = builder.open_software(self.output_width, self.output_height)?;
        #[cfg(windows)]
        let release = self.release_thread_for_failed_encoder();
        let retired = (
            std::mem::replace(&mut self.encoder, opened.encoder),
            self.hardware_session.take(),
        );
        #[cfg(windows)]
        let retired = match release {
            Some(release) => {
                release.free(retired_encoder::RetiredEncoder {
                    encoder: retired.0,
                    hardware_session: retired.1,
                    #[cfg(test)]
                    hold: self
                        .injected_failure
                        .and_then(|failure| failure.retire_hold),
                });
                None
            }
            None => Some(retired),
        };
        drop(retired);
        #[cfg(windows)]
        {
            self.d3d11_hw = None;
            self.native_nvenc = None;
        }
        self.converter = opened.converter;
        self.converted_frame_pool = opened.converted_frame_pool;
        self.output_format = opened.output_format;
        #[cfg(test)]
        {
            self.injected_failure = None;
        }
        Ok(())
    }

    #[cfg(windows)]
    fn release_thread_for_failed_encoder(&self) -> Option<retired_encoder::ReleaseThread> {
        let codec = self.failed_codec_name();
        if !retired_encoder::frees_off_thread(&codec) {
            return None;
        }
        match retired_encoder::ReleaseThread::spawn(&codec) {
            Ok(release) => Some(release),
            Err(error) => {
                warn!(
                    encoder = %codec,
                    %error,
                    "Could not start a thread to free the failed hardware video encoder; freeing it on the encoder thread"
                );
                None
            }
        }
    }

    #[cfg(windows)]
    fn failed_codec_name(&self) -> String {
        #[cfg(test)]
        if let Some(codec) = self.injected_failure.and_then(|failure| failure.posing_as) {
            return codec.to_owned();
        }
        self.codec_name()
    }

    #[cfg(test)]
    pub(crate) fn inject_codec_failure_after(
        &mut self,
        frames: usize,
        error: ffmpeg::Error,
        replacement_preset: Option<H264Preset>,
    ) {
        self.injected_failure = Some(InjectedCodecFailure {
            frames_until_failure: frames,
            error,
            healthy_frames_between_failures: None,
            #[cfg(windows)]
            posing_as: None,
            #[cfg(windows)]
            retire_hold: None,
        });
        let builder = self.software_fallback.take();
        self.software_fallback = replacement_preset
            .zip(builder)
            .map(|(preset, builder)| Box::new((*builder).with_preset(preset)));
    }

    #[cfg(all(test, windows))]
    pub(crate) fn pose_as_failed_hardware(
        &mut self,
        codec: &'static str,
        hold: &'static retired_encoder::DropHold,
    ) {
        self.hardware_session = Some(HardwareEncoderSession::begin(codec));
        if let Some(failure) = &mut self.injected_failure {
            failure.posing_as = Some(codec);
            failure.retire_hold = Some(hold);
        }
    }

    #[cfg(test)]
    pub(crate) fn inject_intermittent_codec_failures(
        &mut self,
        healthy_frames_between_failures: usize,
        error: ffmpeg::Error,
        replacement_preset: Option<H264Preset>,
    ) {
        self.inject_codec_failure_after(healthy_frames_between_failures, error, replacement_preset);
        if let Some(failure) = &mut self.injected_failure {
            failure.healthy_frames_between_failures = Some(healthy_frames_between_failures);
        }
    }

    #[cfg(all(test, target_os = "macos"))]
    pub(crate) fn test_videotoolbox_frame(&self, software: &frame::Video) -> frame::Video {
        self.videotoolbox_hw
            .as_ref()
            .expect("zero-copy VideoToolbox input")
            .upload(software)
    }

    #[cfg(test)]
    fn injected_codec_failure(&mut self) -> Option<ffmpeg::Error> {
        let failure = self.injected_failure.as_mut()?;
        if failure.frames_until_failure == 0 {
            if let Some(healthy) = failure.healthy_frames_between_failures {
                failure.frames_until_failure = healthy;
            }
            return Some(failure.error);
        }
        failure.frames_until_failure -= 1;
        None
    }

    pub fn conversion_requirements(&self) -> ConversionRequirements {
        let needs_conversion = self.input_format != self.output_format
            || self.input_width != self.output_width
            || self.input_height != self.output_height;
        ConversionRequirements {
            input_format: self.input_format,
            input_width: self.input_width,
            input_height: self.input_height,
            output_format: self.output_format,
            output_width: self.output_width,
            output_height: self.output_height,
            needs_conversion,
        }
    }

    pub fn queue_frame(
        &mut self,
        frame: frame::Video,
        timestamp: Duration,
        output: &mut format::context::Output,
    ) -> Result<(), QueueFrameError> {
        self.queue_frame_to(frame, timestamp, output)
    }

    pub fn queue_frame_to<S: PacketSink + ?Sized>(
        &mut self,
        mut frame: frame::Video,
        timestamp: Duration,
        output: &mut S,
    ) -> Result<(), QueueFrameError> {
        #[cfg(test)]
        if let Some(error) = self.injected_codec_failure() {
            return Err(QueueFrameError::Encode(error));
        }

        #[cfg(target_os = "macos")]
        if frame.format() == format::Pixel::VIDEOTOOLBOX
            && self.output_format != format::Pixel::VIDEOTOOLBOX
        {
            frame = download_videotoolbox_frame(&frame).map_err(QueueFrameError::Converter)?;
        }

        #[cfg(windows)]
        if frame.format() == format::Pixel::D3D11 && self.output_format != format::Pixel::D3D11 {
            frame = d3d11_hw::download(
                &frame,
                self.input_format,
                (self.input_width, self.input_height),
            )
            .map_err(QueueFrameError::Converter)?;
        }

        #[cfg(windows)]
        if let Some(hw_frames) = &self.d3d11_hw
            && frame.format() != format::Pixel::D3D11
        {
            frame = hw_frames.frame_from_pixels(&frame).map_err(|error| {
                warn!(%error, "Could not upload a software frame to the D3D11 encoder");
                QueueFrameError::Encode(ffmpeg::Error::External)
            })?;
        }

        self.base
            .update_pts(&mut frame, timestamp, &mut self.encoder);

        #[cfg(windows)]
        if self.native_nvenc.is_some() {
            warn!("Direct NVENC takes rendered textures, not frames");
            return Err(QueueFrameError::Encode(ffmpeg::Error::InvalidData));
        }

        let frame_to_send = if let Some(converter) = &mut self.converter {
            let pts = frame.pts();
            let converted = self.converted_frame_pool.as_mut().unwrap();
            super::convert_or_scale(&frame, converted, converter)
                .map_err(QueueFrameError::Converter)?;
            converted.set_pts(pts);
            converted as &frame::Video
        } else {
            &frame
        };

        self.base
            .send_frame(frame_to_send, output, &mut self.encoder)
            .map_err(QueueFrameError::Encode)?;

        Ok(())
    }

    pub fn queue_frame_reusable(
        &mut self,
        frame: &mut frame::Video,
        converted_frame: &mut Option<frame::Video>,
        timestamp: Duration,
        output: &mut format::context::Output,
    ) -> Result<(), QueueFrameError> {
        self.base.update_pts(frame, timestamp, &mut self.encoder);

        let frame_to_send = if let Some(converter) = &mut self.converter {
            let pts = frame.pts();
            let converted = converted_frame.get_or_insert_with(|| {
                frame::Video::new(self.output_format, self.output_width, self.output_height)
            });
            super::convert_or_scale(frame, converted, converter)
                .map_err(QueueFrameError::Converter)?;
            converted.set_pts(pts);
            converted as &frame::Video
        } else {
            frame as &frame::Video
        };

        self.base
            .send_frame(frame_to_send, output, &mut self.encoder)
            .map_err(QueueFrameError::Encode)?;

        Ok(())
    }

    pub fn queue_preconverted_frame(
        &mut self,
        mut frame: frame::Video,
        timestamp: Duration,
        output: &mut format::context::Output,
    ) -> Result<(), QueueFrameError> {
        trace!(
            "Encoding pre-converted frame: format={:?}, size={}x{}, expected={:?} {}x{}",
            frame.format(),
            frame.width(),
            frame.height(),
            self.output_format,
            self.output_width,
            self.output_height
        );

        self.base
            .update_pts(&mut frame, timestamp, &mut self.encoder);

        self.base
            .send_frame(&frame, output, &mut self.encoder)
            .map_err(QueueFrameError::Encode)?;

        Ok(())
    }

    pub fn flush(&mut self, output: &mut format::context::Output) -> Result<(), ffmpeg::Error> {
        self.flush_to(output)
    }

    pub fn flush_to<S: PacketSink + ?Sized>(
        &mut self,
        output: &mut S,
    ) -> Result<(), ffmpeg::Error> {
        #[cfg(test)]
        if let Some(failure) = &self.injected_failure
            && failure.frames_until_failure == 0
        {
            return Err(failure.error);
        }
        #[cfg(windows)]
        self.finish_native_nvenc(output)?;
        self.base.process_eof(output, &mut self.encoder)?;
        #[cfg(windows)]
        if let Some(error) = self
            .native_nvenc
            .as_ref()
            .and_then(|native| native.failure())
        {
            warn!(%error, "Direct NVENC could not finish");
            return Err(ffmpeg::Error::External);
        }
        Ok(())
    }

    pub fn set_packet_stats(&mut self, stats: Arc<crate::EncodedPacketStats>) {
        self.base.set_packet_stats(stats);
    }
}

#[cfg(target_os = "macos")]
fn download_videotoolbox_frame(frame: &frame::Video) -> Result<frame::Video, ffmpeg::Error> {
    let mut software = frame::Video::empty();
    let result =
        unsafe { ffmpeg::ffi::av_hwframe_transfer_data(software.as_mut_ptr(), frame.as_ptr(), 0) };
    if result < 0 {
        return Err(ffmpeg::Error::from(result));
    }
    Ok(software)
}

const VIDEOTOOLBOX_4K_MAX_FPS: f64 = 55.0;
const VIDEOTOOLBOX_1080P_MAX_FPS: f64 = 190.0;
const NVENC_4K_MAX_FPS: f64 = 120.0;
const NVENC_1080P_MAX_FPS: f64 = 500.0;
const QSV_4K_MAX_FPS: f64 = 90.0;
const QSV_1080P_MAX_FPS: f64 = 300.0;
const AMF_4K_MAX_FPS: f64 = 100.0;
const AMF_1080P_MAX_FPS: f64 = 350.0;

const PIXELS_4K: f64 = 3840.0 * 2160.0;
const PIXELS_1080P: f64 = 1920.0 * 1080.0;

fn estimate_hw_encoder_max_fps(encoder_name: &str, width: u32, height: u32) -> f64 {
    let pixels = (width as f64) * (height as f64);

    let (max_fps_4k, max_fps_1080p) = match encoder_name {
        "h264_videotoolbox" => (VIDEOTOOLBOX_4K_MAX_FPS, VIDEOTOOLBOX_1080P_MAX_FPS),
        "h264_nvenc" => (NVENC_4K_MAX_FPS, NVENC_1080P_MAX_FPS),
        "h264_qsv" => (QSV_4K_MAX_FPS, QSV_1080P_MAX_FPS),
        "h264_amf" | "h264_mf" => (AMF_4K_MAX_FPS, AMF_1080P_MAX_FPS),
        _ => return f64::MAX,
    };

    if pixels >= PIXELS_4K {
        max_fps_4k
    } else if pixels <= PIXELS_1080P {
        max_fps_1080p
    } else {
        let ratio = (pixels - PIXELS_1080P) / (PIXELS_4K - PIXELS_1080P);
        max_fps_1080p + (max_fps_4k - max_fps_1080p) * ratio
    }
}

fn requires_software_encoder(config: &VideoInfo, preset: H264Preset, is_export: bool) -> bool {
    if is_export {
        return false;
    }

    if preset == H264Preset::HighThroughput {
        return true;
    }

    #[cfg(target_os = "macos")]
    {
        let fps =
            config.frame_rate.numerator() as f64 / config.frame_rate.denominator().max(1) as f64;
        let max_hw_fps =
            estimate_hw_encoder_max_fps("h264_videotoolbox", config.width, config.height);
        let headroom_factor = 0.9;
        if fps > max_hw_fps * headroom_factor {
            debug!(
                width = config.width,
                height = config.height,
                target_fps = fps,
                hw_max_fps = max_hw_fps,
                "Target FPS exceeds VideoToolbox capability, using software encoder"
            );
            return true;
        }
    }

    #[cfg(target_os = "windows")]
    {
        use frameever_frame_converter::{GpuVendor, detect_primary_gpu};

        let fps =
            config.frame_rate.numerator() as f64 / config.frame_rate.denominator().max(1) as f64;
        let encoder_name = match detect_primary_gpu().map(|info| info.vendor) {
            Some(GpuVendor::Nvidia) => "h264_nvenc",
            Some(GpuVendor::Amd) => "h264_amf",
            Some(GpuVendor::Intel) => "h264_qsv",
            _ => "h264_nvenc",
        };

        let max_hw_fps = estimate_hw_encoder_max_fps(encoder_name, config.width, config.height);
        let headroom_factor = 0.9;
        if fps > max_hw_fps * headroom_factor {
            debug!(
                width = config.width,
                height = config.height,
                target_fps = fps,
                hw_max_fps = max_hw_fps,
                encoder = encoder_name,
                "Target FPS exceeds hardware encoder capability, using software encoder"
            );
            return true;
        }
    }

    false
}

fn get_default_encoder_priority(_config: &VideoInfo) -> &'static [&'static str] {
    #[cfg(target_os = "macos")]
    {
        &["h264_videotoolbox", "libx264"]
    }

    #[cfg(target_os = "windows")]
    {
        use frameever_frame_converter::{GpuVendor, detect_primary_gpu};

        static ENCODER_PRIORITY_NVIDIA: &[&str] =
            &["h264_nvenc", "h264_mf", "h264_qsv", "h264_amf", "libx264"];
        static ENCODER_PRIORITY_AMD: &[&str] =
            &["h264_amf", "h264_mf", "h264_nvenc", "h264_qsv", "libx264"];
        static ENCODER_PRIORITY_INTEL: &[&str] =
            &["h264_qsv", "h264_mf", "h264_nvenc", "h264_amf", "libx264"];
        static ENCODER_PRIORITY_DEFAULT: &[&str] =
            &["h264_nvenc", "h264_qsv", "h264_amf", "h264_mf", "libx264"];

        match detect_primary_gpu() {
            Some(info) if !info.supports_hardware_encoding() => &["libx264"],
            Some(info) => match info.vendor {
                GpuVendor::Nvidia => ENCODER_PRIORITY_NVIDIA,
                GpuVendor::Amd => ENCODER_PRIORITY_AMD,
                GpuVendor::Intel => ENCODER_PRIORITY_INTEL,
                _ => ENCODER_PRIORITY_DEFAULT,
            },
            None => ENCODER_PRIORITY_DEFAULT,
        }
    }
}

fn get_encoder_priority_with_override(
    config: &VideoInfo,
    preset: H264Preset,
    override_priority: Option<&'static [&'static str]>,
    is_export: bool,
) -> &'static [&'static str] {
    if force_software_encoder() {
        return &["libx264"];
    }

    if requires_software_encoder(config, preset, is_export) {
        return &["libx264"];
    }

    #[cfg(debug_assertions)]
    if let Some(order) = debug_encoder_order() {
        return order;
    }

    override_priority.unwrap_or_else(|| get_default_encoder_priority(config))
}

#[cfg(debug_assertions)]
fn debug_encoder_order() -> Option<&'static [&'static str]> {
    use std::sync::OnceLock;
    static ORDER: OnceLock<Option<Vec<&'static str>>> = OnceLock::new();
    ORDER
        .get_or_init(|| {
            let raw = std::env::var("FRAMEEVER_DEBUG_H264_ENCODER_ORDER").ok()?;
            let order: Vec<&'static str> = raw
                .split(',')
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(|name| &*Box::leak(name.to_owned().into_boxed_str()))
                .collect();
            (!order.is_empty()).then_some(order)
        })
        .as_deref()
}

fn export_encoder_priority_override(
    _config: &VideoInfo,
    _preset: H264Preset,
) -> Option<&'static [&'static str]> {
    #[cfg(target_os = "windows")]
    {
        use frameever_frame_converter::{GpuVendor, detect_primary_gpu};

        static ENCODER_PRIORITY_AMD_EXPORT: &[&str] =
            &["h264_amf", "h264_mf", "h264_nvenc", "h264_qsv", "libx264"];

        if let Some(info) = detect_primary_gpu()
            && info.supports_hardware_encoding()
            && info.vendor == GpuVendor::Amd
        {
            return Some(ENCODER_PRIORITY_AMD_EXPORT);
        }
    }

    None
}

pub const DEFAULT_KEYFRAME_INTERVAL_SECS: u32 = 2;

fn get_codec_and_options(
    config: &VideoInfo,
    preset: H264Preset,
    encoder_priority_override: Option<&'static [&'static str]>,
    is_export: bool,
    crf: Option<u8>,
) -> Vec<(Codec, Dictionary<'static>)> {
    let keyframe_interval_secs = DEFAULT_KEYFRAME_INTERVAL_SECS;
    let denominator = config.frame_rate.denominator();
    let frames_per_sec = config.frame_rate.numerator() as f64
        / if denominator == 0 { 1 } else { denominator } as f64;
    let keyframe_interval = (keyframe_interval_secs as f64 * frames_per_sec)
        .round()
        .max(1.0) as i32;
    let keyframe_interval_str = keyframe_interval.to_string();

    let encoder_priority = if crf.is_some() {
        &["libx264"] as &[&str]
    } else {
        get_encoder_priority_with_override(config, preset, encoder_priority_override, is_export)
    };

    let mut encoders = Vec::new();

    let crf_str = crf.map(|v| v.to_string());

    for encoder_name in without_crashed_encoders(encoder_priority, |name| {
        hardware_crash::hardware_encoder_disabled(name)
    }) {
        let Some(codec) = encoder::find_by_name(encoder_name) else {
            continue;
        };

        let mut options = Dictionary::new();

        match encoder_name {
            "h264_videotoolbox" => {
                if is_export {
                    options.set("realtime", "false");
                    options.set("profile", "main");
                    options.set("allow_sw", "0");
                    options.set("g", &keyframe_interval_str);
                } else {
                    options = videotoolbox_recording_options(true);
                }
            }
            "h264_nvenc" => {
                if is_export {
                    options.set("preset", "p4");
                    options.set("tune", "hq");
                    options.set("rc", "vbr");
                    options.set("spatial-aq", "1");
                    options.set("temporal-aq", "1");
                    options.set("b_ref_mode", "middle");
                } else {
                    options.set("preset", "p4");
                    options.set("tune", "ll");
                    options.set("rc", "vbr");
                    options.set("spatial-aq", "1");
                    options.set("temporal-aq", "1");
                    options.set("surfaces", "16");
                }
                options.set("g", &keyframe_interval_str);
            }
            "h264_qsv" => {
                if is_export {
                    options.set("preset", "medium");
                    options.set("look_ahead", "1");
                    options.set("look_ahead_depth", "20");
                } else {
                    options.set("preset", "faster");
                    options.set("look_ahead", "1");
                }
                options.set("g", &keyframe_interval_str);
            }
            "h264_amf" => {
                if is_export {
                    options.set("quality", "quality");
                    options.set("rc", "vbr_peak");
                } else {
                    options.set("quality", "balanced");
                    options.set("rc", "vbr_latency");
                }
                options.set("g", &keyframe_interval_str);
            }
            "h264_mf" => {
                options.set("hw_encoding", "true");
                if is_export {
                    options.set("scenario", "0");
                    options.set("quality", "0");
                } else {
                    options.set("scenario", "4");
                    options.set("quality", "1");
                }
                options.set("g", &keyframe_interval_str);
            }
            "libx264" => {
                if let Some(ref crf_val) = crf_str {
                    options.set("preset", "slow");
                    options.set("crf", crf_val);
                    options.set("pix_fmt", "yuv420p");
                } else if is_export {
                    options.set(
                        "preset",
                        match preset {
                            H264Preset::Slow => "slow",
                            H264Preset::Medium => "medium",
                            _ => "veryfast",
                        },
                    );
                    if !matches!(preset, H264Preset::Slow | H264Preset::Medium) {
                        let thread_count = thread::available_parallelism()
                            .map(|v| v.get())
                            .unwrap_or(4);
                        options.set("threads", &thread_count.to_string());
                        options.set("bf", "0");
                        options.set("rc-lookahead", "10");
                        options.set("b-adapt", "0");
                        options.set("aq-mode", "1");
                        options.set("ref", "2");
                        options.set("subme", "2");
                        options.set("trellis", "0");
                    }
                } else {
                    let realtime_preset = match preset {
                        H264Preset::Slow | H264Preset::Medium => "veryfast",
                        H264Preset::Ultrafast | H264Preset::HighThroughput => "ultrafast",
                    };
                    options.set("preset", realtime_preset);
                    options.set("tune", "zerolatency");
                }
                options.set("g", &keyframe_interval_str);
                options.set("keyint_min", &keyframe_interval_str);
            }
            _ => {}
        }

        encoders.push((codec, options));
    }

    encoders
}

/// Some GPU driver stacks open a hardware H264 session successfully but then
/// emit zeroed YUV — rendered as a solid green (or black) recording — with no
/// error surfaced anywhere. Before committing a recording to a hardware
/// encoder, encode a short neutral-gray clip and decode it back with the
/// software decoder; if the gray does not survive the round trip, the
/// candidate is rejected and encoder selection falls through to the next one
/// (terminating at libx264, which never takes this path).
///
/// The Windows multi-vendor encoder/driver matrix (nvenc/amf/qsv/mf) and
/// Linux NVIDIA encoders are preflight-tested. VideoToolbox is a single-vendor
/// OS stack, and measured session creation alone costs ~1.6s — too much to
/// add to recording start for a failure mode never observed there. Results
/// are cached per everything that shapes the encode path (encoder, resolution,
/// input pixel format, frame rate, bitrate inputs, and the full option set)
/// so the cost is one-time per process, and `FRAMEEVER_DISABLE_ENCODER_SELF_TEST=1`
/// bypasses the check as an escape hatch.
fn cached_hardware_self_test(
    codec: Codec,
    encoder_options: &Dictionary<'static>,
    input_config: &VideoInfo,
    output_width: u32,
    output_height: u32,
    bitrate_target: BitrateTarget,
    crf: Option<u8>,
) -> Result<(), String> {
    use std::{
        collections::HashMap,
        fmt::Write,
        sync::{Mutex, OnceLock},
    };

    if !cfg!(target_os = "windows") {
        return Ok(());
    }

    if std::env::var("FRAMEEVER_DISABLE_ENCODER_SELF_TEST")
        .is_ok_and(|v| matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"))
    {
        return Ok(());
    }

    type Cache = Mutex<HashMap<String, Result<(), String>>>;
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));

    // The verdict depends on everything that shapes the encoder session:
    // options (which differ between recording and export), frame rate (the
    // keyframe interval), the input pixel format (it selects the negotiated
    // encode format), and the bitrate inputs — not just name and size.
    let mut key = format!(
        "{}|{}x{}|{:?}|{}/{}|{:?}|{:?}",
        codec.name(),
        output_width,
        output_height,
        input_config.pixel_format,
        input_config.frame_rate.numerator(),
        input_config.frame_rate.denominator(),
        bitrate_target,
        crf,
    );
    for (k, v) in encoder_options.iter() {
        let _ = write!(key, "|{k}={v}");
    }
    if let Some(result) = cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(&key)
    {
        return result.clone();
    }

    let started = std::time::Instant::now();
    let isolated = self_test_runs_isolated(codec.name())
        .then(|| {
            isolated_self_test::run(&isolated_self_test::Request::new(
                codec.name(),
                encoder_options,
                input_config,
                output_width,
                output_height,
                bitrate_target,
                crf,
            ))
        })
        .flatten();
    let is_isolated = isolated.is_some();
    let result = isolated.unwrap_or_else(|| {
        hardware_encoder_self_test(
            codec,
            clone_options(encoder_options),
            input_config,
            output_width,
            output_height,
            bitrate_target,
            crf,
        )
    });
    debug!(
        encoder = %codec.name(),
        width = output_width,
        height = output_height,
        elapsed_ms = started.elapsed().as_millis(),
        ok = result.is_ok(),
        isolated = is_isolated,
        "Hardware H264 encoder self-test finished"
    );
    cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(key, result.clone());
    result
}

fn self_test_runs_isolated(codec_name: &str) -> bool {
    cfg!(target_os = "windows") && codec_name == "h264_mf"
}

fn unsupported_frame_size(codec_name: &str, width: u32, height: u32) -> Option<String> {
    if codec_name != "h264_mf" {
        return None;
    }
    #[cfg(target_os = "windows")]
    {
        use std::sync::OnceLock;
        static FIRST_TRANSFORM: OnceLock<Option<String>> = OnceLock::new();
        let name = FIRST_TRANSFORM
            .get_or_init(frameever_enc_mediafoundation::mft::first_hardware_h264_encoder_name)
            .as_deref()?;
        if frameever_media_info::is_intel_h264_mft(name)
            && !frameever_media_info::intel_h264_mft_accepts_frame_size(width, height)
        {
            return Some(format!("{name} does not take {width}x{height} frames"));
        }
    }
    let _ = (width, height);
    None
}

fn clone_options(options: &Dictionary<'static>) -> Dictionary<'static> {
    let mut copy = Dictionary::new();
    for (k, v) in options.iter() {
        copy.set(k, v);
    }
    copy
}

pub(crate) fn hardware_encoder_self_test(
    codec: Codec,
    encoder_options: Dictionary<'static>,
    input_config: &VideoInfo,
    output_width: u32,
    output_height: u32,
    bitrate_target: BitrateTarget,
    crf: Option<u8>,
) -> Result<(), String> {
    #[cfg(debug_assertions)]
    isolated_self_test::inject_fault(codec.name())?;

    // A throwaway encoder with production settings; frames are built directly
    // in the negotiated output format, so no converter is needed.
    let opened = open_video_encoder_inner(
        codec,
        encoder_options,
        input_config,
        output_width,
        output_height,
        bitrate_target,
        true,
        crf,
        false,
    )
    .map_err(|e| format!("test encoder open: {e}"))?;
    let mut encoder = opened.encoder;

    // Mid-gray is neutral in both RGB (128,128,128) and YUV (Y=128, U=V=128)
    // representations, so filling every plane with 128 produces a valid gray
    // frame in any format the encoder negotiated.
    let mut test_frame = frame::Video::new(opened.output_format, output_width, output_height);
    for i in 0..test_frame.planes() {
        test_frame.data_mut(i).fill(128);
    }

    let fps = {
        let num = input_config.frame_rate.numerator().max(1);
        let den = input_config.frame_rate.denominator().max(1);
        (f64::from(num) / f64::from(den)).max(1.0)
    };
    let pts_step = ((f64::from(input_config.time_base.denominator().max(1)) / fps) as i64).max(1);

    fn drain_packets(encoder: &mut encoder::Video, packets: &mut Vec<ffmpeg::Packet>) {
        loop {
            let mut packet = ffmpeg::Packet::empty();
            if encoder.receive_packet(&mut packet).is_err() {
                break;
            }
            packets.push(packet);
        }
    }

    let mut packets = Vec::new();
    const TEST_FRAME_COUNT: i64 = 8;
    for i in 0..TEST_FRAME_COUNT {
        test_frame.set_pts(Some(i * pts_step));
        encoder
            .send_frame(&test_frame)
            .map_err(|e| format!("send_frame: {e}"))?;
        drain_packets(&mut encoder, &mut packets);
    }
    encoder.send_eof().map_err(|e| format!("send_eof: {e}"))?;
    drain_packets(&mut encoder, &mut packets);

    if packets.is_empty() {
        return Err("encoder produced no packets".to_string());
    }

    let decoder_codec = ffmpeg::codec::decoder::find(ffmpeg::codec::Id::H264)
        .ok_or_else(|| "no software H264 decoder available".to_string())?;
    let mut decoder_ctx = context::Context::new_with_codec(decoder_codec);
    // Hand over out-of-band SPS/PPS when the encoder produced extradata;
    // in-band parameter sets (the common case without GLOBAL_HEADER) decode
    // without it.
    unsafe {
        let enc = encoder.as_ptr();
        if !(*enc).extradata.is_null() && (*enc).extradata_size > 0 {
            let size = (*enc).extradata_size as usize;
            let buf =
                ffmpeg::ffi::av_mallocz(size + ffmpeg::ffi::AV_INPUT_BUFFER_PADDING_SIZE as usize)
                    .cast::<u8>();
            if !buf.is_null() {
                std::ptr::copy_nonoverlapping((*enc).extradata, buf, size);
                let dec = decoder_ctx.as_mut_ptr();
                (*dec).extradata = buf;
                (*dec).extradata_size = size as i32;
            }
        }
    }
    let mut decoder = decoder_ctx
        .decoder()
        .video()
        .map_err(|e| format!("test decoder open: {e}"))?;

    let mut decoded = frame::Video::empty();
    let mut decoded_count = 0usize;
    for packet in &packets {
        if decoder.send_packet(packet).is_err() {
            continue;
        }
        while decoder.receive_frame(&mut decoded).is_ok() {
            decoded_count += 1;
            verify_neutral_gray(&decoded)?;
        }
    }
    let _ = decoder.send_eof();
    while decoder.receive_frame(&mut decoded).is_ok() {
        decoded_count += 1;
        verify_neutral_gray(&decoded)?;
    }

    if decoded_count == 0 {
        return Err(format!(
            "none of {} encoded packets decoded to a frame",
            packets.len()
        ));
    }

    Ok(())
}

/// Asserts a decoded self-test frame still carries the neutral-gray content
/// that was encoded. A zeroed-YUV frame (Y=U=V=0, rendered green) or a black
/// frame (Y=16) fails by a wide margin; any functioning encoder reproduces a
/// flat gray I-frame nearly losslessly.
fn verify_neutral_gray(frame: &frame::Video) -> Result<(), String> {
    const TOLERANCE: f64 = 32.0;

    fn plane_mean(frame: &frame::Video, plane: usize, row_bytes: usize, rows: usize) -> f64 {
        let stride = frame.stride(plane);
        let data = frame.data(plane);
        let mut sum = 0u64;
        let mut count = 0u64;
        for row in 0..rows {
            let start = row * stride;
            let Some(slice) = data.get(start..start + row_bytes) else {
                break;
            };
            sum += slice.iter().map(|&b| u64::from(b)).sum::<u64>();
            count += row_bytes as u64;
        }
        if count == 0 {
            return f64::NAN;
        }
        sum as f64 / count as f64
    }

    let width = frame.width() as usize;
    let height = frame.height() as usize;
    let means: Vec<f64> = match frame.format() {
        format::Pixel::YUV420P | format::Pixel::YUVJ420P => vec![
            plane_mean(frame, 0, width, height),
            plane_mean(frame, 1, width.div_ceil(2), height.div_ceil(2)),
            plane_mean(frame, 2, width.div_ceil(2), height.div_ceil(2)),
        ],
        format::Pixel::NV12 => vec![
            plane_mean(frame, 0, width, height),
            plane_mean(frame, 1, width, height.div_ceil(2)),
        ],
        // Our encoders are configured for 8-bit 4:2:0; anything else decoding
        // out of the test stream is itself evidence the session is not doing
        // what was asked. Fail closed — the cost is falling back to the next
        // candidate, never accepting output we could not verify.
        other => {
            return Err(format!(
                "decoded self-test frame has unexpected pixel format {other:?}"
            ));
        }
    };

    for (plane, mean) in means.iter().enumerate() {
        if !mean.is_finite() || (mean - 128.0).abs() > TOLERANCE {
            return Err(format!(
                "decoded plane {plane} mean {mean:.1} deviates from neutral gray 128 \
                 (zeroed or corrupted encoder output)"
            ));
        }
    }

    Ok(())
}

fn get_bitrate(width: u32, height: u32, frame_rate: f32, bpp: f32) -> usize {
    // higher frame rates don't really need double the bitrate lets be real
    let frame_rate_multiplier = ((frame_rate as f64 - 30.0).max(0.0) * 0.6) + 30.0;
    let area = (width as f64) * (height as f64);
    let pixels_per_second = area * frame_rate_multiplier;

    // 1 Gbit/s is far past any real H.264 stream; the cap keeps a hostile
    // bpp from overflowing the max-bitrate math below.
    ((pixels_per_second * bpp as f64) as usize).min(MAX_BITRATE)
}

const MAX_BITRATE: usize = 1_000_000_000;

fn videotoolbox_recording_options(realtime: bool) -> Dictionary<'static> {
    let mut options = Dictionary::new();
    options.set("realtime", if realtime { "true" } else { "false" });
    options.set("prio_speed", "true");
    options.set("profile", "main");
    options
}

fn without_crashed_encoders<'a>(
    priority: &[&'a str],
    disabled: impl Fn(&str) -> bool,
) -> Vec<&'a str> {
    priority
        .iter()
        .copied()
        .filter(|name| {
            let skip = is_hardware_h264(name) && disabled(name);
            if skip {
                info!(encoder = %name, "Skipping hardware H264 encoder disabled after it crashed FrameEver");
            }
            !skip
        })
        .collect()
}

#[cfg(all(test, target_os = "macos"))]
mod video_encoder_choice_tests {
    use super::*;

    const SIZES: &[(u32, u32)] = &[
        (1280, 720),
        (1920, 1080),
        (2560, 1440),
        (2880, 1864),
        (3024, 1964),
        (3456, 2234),
        (3840, 2160),
        (5120, 2880),
    ];
    const RATES: &[u32] = &[24, 30, 60, 90, 120, 144, 165, 180, 240];
    const PRESETS: &[H264Preset] = &[
        H264Preset::Ultrafast,
        H264Preset::Medium,
        H264Preset::HighThroughput,
    ];

    type Entries = Vec<(String, String)>;

    fn entries(options: &Dictionary<'static>) -> Entries {
        options
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    }

    fn literal(pairs: &[(&str, &str)]) -> Entries {
        pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    }

    fn builder(
        width: u32,
        height: u32,
        fps: u32,
        preset: H264Preset,
        is_export: bool,
        choice: VideoEncoderChoice,
    ) -> H264EncoderBuilder {
        let builder = H264EncoderBuilder::new(VideoInfo::from_raw(
            frameever_media_info::RawVideoFormat::Nv12,
            width,
            height,
            fps,
        ))
        .with_preset(preset)
        .with_video_encoder(choice);
        if is_export {
            builder.with_export_settings()
        } else {
            builder
        }
    }

    fn plan(builder: &H264EncoderBuilder) -> Option<(VideoToolboxHwInputSession, Entries)> {
        let session = builder.videotoolbox_hw_input_session().ok()?;
        let options = builder.videotoolbox_hw_input_options(session).ok()?;
        Some((session, entries(&options)))
    }

    fn plan_before_the_choice(builder: &H264EncoderBuilder) -> Option<Entries> {
        if force_software_encoder()
            || requires_software_encoder(&builder.input_config, builder.preset, builder.is_export)
            || builder.crf.is_some()
        {
            return None;
        }
        get_codec_and_options(
            &builder.input_config,
            builder.preset,
            Some(&["h264_videotoolbox"]),
            builder.is_export,
            None,
        )
        .into_iter()
        .next()
        .map(|(_, options)| entries(&options))
    }

    fn every_case(mut check: impl FnMut(u32, u32, u32, H264Preset, bool, String)) {
        for &(width, height) in SIZES {
            for &fps in RATES {
                for &preset in PRESETS {
                    for is_export in [false, true] {
                        let case = format!("{width}x{height}@{fps} {preset:?} export={is_export}");
                        check(width, height, fps, preset, is_export, case);
                    }
                }
            }
        }
    }

    #[test]
    fn automatic_keeps_the_zero_copy_choice_and_options() {
        if force_software_encoder() || encoder::find_by_name("h264_videotoolbox").is_none() {
            return;
        }
        ffmpeg::init().unwrap();
        every_case(|width, height, fps, preset, is_export, case| {
            let automatic = builder(
                width,
                height,
                fps,
                preset,
                is_export,
                VideoEncoderChoice::Automatic,
            );
            assert_eq!(
                plan(&automatic),
                plan_before_the_choice(&automatic)
                    .map(|options| (VideoToolboxHwInputSession::Realtime, options)),
                "{case}"
            );
            assert_eq!(plan(&automatic.with_crf(18)), None, "{case} crf");
        });
    }

    #[test]
    fn hardware_changes_only_recordings_past_the_estimated_ceiling() {
        if force_software_encoder() || encoder::find_by_name("h264_videotoolbox").is_none() {
            return;
        }
        ffmpeg::init().unwrap();
        let non_realtime = literal(&[
            ("realtime", "false"),
            ("prio_speed", "true"),
            ("profile", "main"),
        ]);
        let mut past_ceiling = 0;
        every_case(|width, height, fps, preset, is_export, case| {
            let automatic = builder(
                width,
                height,
                fps,
                preset,
                is_export,
                VideoEncoderChoice::Automatic,
            );
            let hardware = builder(
                width,
                height,
                fps,
                preset,
                is_export,
                VideoEncoderChoice::Hardware,
            );
            let expected = match plan(&automatic) {
                Some(today) => Some(today),
                None if preset == H264Preset::HighThroughput => None,
                None => {
                    past_ceiling += 1;
                    Some((
                        VideoToolboxHwInputSession::NonRealtime,
                        non_realtime.clone(),
                    ))
                }
            };
            assert_eq!(plan(&hardware), expected, "{case}");
            assert_eq!(plan(&hardware.with_crf(18)), None, "{case} crf");
        });
        assert!(past_ceiling > 0);
    }
}

#[cfg(test)]
mod crashed_encoder_tests {
    use super::without_crashed_encoders;

    #[test]
    fn a_crashed_hardware_encoder_falls_through_to_the_next_candidate() {
        let nvidia = ["h264_nvenc", "h264_mf", "h264_qsv", "h264_amf", "libx264"];
        let crashed = |names: &'static [&'static str]| move |name: &str| names.contains(&name);

        assert_eq!(without_crashed_encoders(&nvidia, crashed(&[])), nvidia);
        assert_eq!(
            without_crashed_encoders(&nvidia, crashed(&["h264_mf"])),
            ["h264_nvenc", "h264_qsv", "h264_amf", "libx264"]
        );
        assert_eq!(
            without_crashed_encoders(
                &nvidia,
                crashed(&["h264_nvenc", "h264_mf", "h264_qsv", "h264_amf"])
            ),
            ["libx264"]
        );
        assert_eq!(
            without_crashed_encoders(&["h264_mf", "libx264"], crashed(&["libx264", "h264_mf"])),
            ["libx264"]
        );
    }
}

#[cfg(all(test, windows))]
mod d3d11_upload_tests {
    use super::*;

    #[test]
    fn a_software_frame_the_zero_copy_encoder_cannot_upload_counts_as_an_encoder_failure() {
        ffmpeg::init().unwrap();
        let device = frameever_enc_mediafoundation::d3d::create_d3d_device().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let mut output = format::output(&directory.path().join("upload.mp4")).unwrap();
        let config = VideoInfo::from_raw_ffmpeg(format::Pixel::RGBA, 320, 240, 30);
        let Ok(mut encoder) = H264EncoderBuilder::new(config)
            .with_preset(H264Preset::Ultrafast)
            .build_d3d11_hw_input(&mut output, &device)
        else {
            eprintln!("skipped: no NVENC zero-copy input on this machine");
            return;
        };
        encoder.d3d11_hw = Some(Arc::new(
            D3D11HwFrames::new(
                &device,
                windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM,
                (640, 240),
                (320, 240),
                30,
            )
            .unwrap(),
        ));
        output.write_header().unwrap();

        let result = encoder.queue_frame(
            frame::Video::new(format::Pixel::RGBA, 320, 240),
            Duration::ZERO,
            &mut output,
        );

        assert!(
            matches!(result, Err(QueueFrameError::Encode(_))),
            "{result:?}"
        );
    }
}

#[cfg(test)]
mod self_test_tests {

    use super::*;

    fn yuv420p_frame(y: u8, u: u8, v: u8) -> frame::Video {
        let mut frame = frame::Video::new(format::Pixel::YUV420P, 64, 48);
        frame.data_mut(0).fill(y);
        frame.data_mut(1).fill(u);
        frame.data_mut(2).fill(v);
        frame
    }

    #[test]
    fn verifier_accepts_gray_and_rejects_zeroed_or_black() {
        assert!(verify_neutral_gray(&yuv420p_frame(128, 128, 128)).is_ok());
        assert!(verify_neutral_gray(&yuv420p_frame(120, 132, 125)).is_ok());
        // Zeroed YUV is what renders as the solid-green display.
        assert!(verify_neutral_gray(&yuv420p_frame(0, 0, 0)).is_err());
        // A black frame means the encoder dropped the content entirely.
        assert!(verify_neutral_gray(&yuv420p_frame(16, 128, 128)).is_err());
    }

    #[test]
    fn self_test_round_trip_passes_on_software_encoder() {
        ffmpeg::init().ok();
        let codec = encoder::find_by_name("libx264").expect("libx264 available");
        let mut options = Dictionary::new();
        options.set("preset", "ultrafast");

        let config = VideoInfo::from_raw(frameever_media_info::RawVideoFormat::Bgra, 160, 120, 30);
        hardware_encoder_self_test(
            codec,
            options,
            &config,
            160,
            120,
            BitrateTarget::BitsPerPixel(0.3),
            None,
        )
        .expect("healthy encoder passes the round trip");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn videotoolbox_export_uses_the_default_keyframe_interval() {
        if force_software_encoder() {
            return;
        }
        ffmpeg::init().ok();
        let config =
            VideoInfo::from_raw(frameever_media_info::RawVideoFormat::Nv12, 1920, 1080, 60);
        let videotoolbox_options = |is_export| {
            get_codec_and_options(
                &config,
                H264Preset::Medium,
                Some(&["h264_videotoolbox"]),
                is_export,
                None,
            )
            .into_iter()
            .find(|(codec, _)| codec.name() == "h264_videotoolbox")
            .expect("VideoToolbox encoder is available on macOS")
            .1
        };

        let export = videotoolbox_options(true);
        let expected = (DEFAULT_KEYFRAME_INTERVAL_SECS * 60).to_string();
        assert_eq!(export.get("g"), Some(expected.as_str()));

        let realtime = videotoolbox_options(false);
        assert_eq!(realtime.get("g"), None);
    }

    #[test]
    fn nvenc_export_and_realtime_both_use_preset_p4() {
        ffmpeg::init().ok();
        let config =
            VideoInfo::from_raw(frameever_media_info::RawVideoFormat::Nv12, 1920, 1080, 60);
        for is_export in [true, false] {
            let Some((_, options)) = get_codec_and_options(
                &config,
                H264Preset::Medium,
                Some(&["h264_nvenc"]),
                is_export,
                None,
            )
            .into_iter()
            .find(|(codec, _)| codec.name() == "h264_nvenc") else {
                return;
            };
            assert_eq!(options.get("preset"), Some("p4"), "export {is_export}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_recording_lets_nvenc_queue_sixteen_frames_so_a_busy_gpu_does_not_block_each_frame() {
        let config =
            VideoInfo::from_raw(frameever_media_info::RawVideoFormat::Nv12, 1920, 1080, 60);
        let Some((_, options)) = get_codec_and_options(
            &config,
            H264Preset::Medium,
            Some(&["h264_nvenc"]),
            false,
            None,
        )
        .into_iter()
        .find(|(codec, _)| codec.name() == "h264_nvenc") else {
            return;
        };
        assert_eq!(options.get("surfaces"), Some("16"));
        assert!(super::super::d3d11_hw::POOL_SIZE >= 16 + 4);
    }

    #[test]
    fn only_media_foundation_self_tests_in_a_child_process() {
        assert_eq!(
            self_test_runs_isolated("h264_mf"),
            cfg!(target_os = "windows")
        );
        for name in [
            "h264_nvenc",
            "h264_amf",
            "h264_qsv",
            "h264_videotoolbox",
            "libx264",
        ] {
            assert!(!self_test_runs_isolated(name), "{name}");
        }
    }

    #[test]
    fn only_media_foundation_is_skipped_for_its_frame_size() {
        for name in ["h264_nvenc", "h264_amf", "h264_qsv", "libx264"] {
            assert_eq!(unsupported_frame_size(name, 1438, 812), None, "{name}");
        }
        if !cfg!(target_os = "windows") {
            assert_eq!(unsupported_frame_size("h264_mf", 1438, 812), None);
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn odd_sizes_encode_and_a_faulting_media_foundation_self_test_falls_back_to_libx264() {
        crate::video::isolated_self_test::tests::register_test_host();
        for (width, height) in [(1438, 812), (1366, 768), (1448, 814)] {
            let config = VideoInfo {
                pixel_format: format::Pixel::NV12,
                width,
                height,
                time_base: ffmpeg::Rational(1, 1_000_000),
                frame_rate: ffmpeg::Rational(30, 1),
            };
            let mut encoder = H264EncoderBuilder::new(config)
                .with_encoder_priority_override(&["h264_mf", "libx264"])
                .build_standalone()
                .unwrap_or_else(|e| panic!("{width}x{height}: {e}"));
            let faulted = std::env::var_os("FRAMEEVER_H264_SELF_TEST_FAULT").is_some();
            assert!(
                encoder.codec_name() == "libx264" || !faulted,
                "{width}x{height}: {}",
                encoder.codec_name()
            );
            assert_eq!(
                (encoder.output_width(), encoder.output_height()),
                (width, height)
            );

            let mut packets = 0usize;
            for index in 0..10u64 {
                let mut frame = frame::Video::new(format::Pixel::NV12, width, height);
                for plane in 0..frame.planes() {
                    frame.data_mut(plane).fill(128);
                }
                encoder
                    .encode_frame(frame, Duration::from_millis(index * 33), |_| {
                        packets += 1;
                        Ok(())
                    })
                    .unwrap();
            }
            encoder
                .flush(|_| {
                    packets += 1;
                    Ok(())
                })
                .unwrap();
            assert!(packets >= 10, "{width}x{height}: {packets} packets");

            if std::env::var_os("FRAMEEVER_H264_SELF_TEST_FAULT").is_some() {
                let (codec, options) = get_codec_and_options(
                    &config,
                    H264Preset::Ultrafast,
                    Some(&["h264_mf"]),
                    false,
                    None,
                )
                .into_iter()
                .next()
                .expect("FFmpeg build has h264_mf");
                let reason = cached_hardware_self_test(
                    codec,
                    &options,
                    &config,
                    width,
                    height,
                    BitrateTarget::BitsPerPixel(0.3),
                    None,
                )
                .unwrap_err();
                assert!(
                    reason.starts_with("encoder crashed its isolated self-test process"),
                    "{width}x{height}: {reason}"
                );
            }
        }
    }
}

#[cfg(test)]
mod rgb_color_tests {
    use super::super::colour::is_rgb;
    use super::*;

    const COLORS: [[u8; 3]; 6] = [
        [255, 0, 0],
        [0, 255, 0],
        [0, 0, 255],
        [0, 0, 0],
        [255, 255, 255],
        [128, 128, 128],
    ];

    fn open(input: format::Pixel, scale: u32, external: bool) -> OpenedVideoEncoder {
        ffmpeg::init().unwrap();
        let config = VideoInfo::from_raw_ffmpeg(input, 192, 64, 30);
        let mut options = Dictionary::new();
        options.set("preset", "ultrafast");
        options.set("tune", "zerolatency");
        options.set("crf", "18");
        open_video_encoder(
            encoder::find_by_name("libx264").expect("libx264 available"),
            options,
            &config,
            192 / scale,
            64 / scale,
            BitrateTarget::BitsPerPixel(0.3),
            external,
            Some(18),
        )
        .unwrap()
    }

    fn rgb_bars(format: format::Pixel) -> frame::Video {
        let mut frame = frame::Video::new(format, 192, 64);
        let stride = frame.stride(0);
        let channels = if format == format::Pixel::RGB24 { 3 } else { 4 };
        for y in 0..64 {
            for x in 0..192 {
                let [red, green, blue] = COLORS[x / 32];
                let offset = y * stride + x * channels;
                let bytes = frame.data_mut(0);
                match format {
                    format::Pixel::RGB24 => {
                        bytes[offset..offset + 3].copy_from_slice(&[red, green, blue]);
                    }
                    format::Pixel::RGBA => {
                        bytes[offset..offset + 4].copy_from_slice(&[red, green, blue, 255]);
                    }
                    format::Pixel::BGRA | format::Pixel::BGRZ => {
                        bytes[offset..offset + 4].copy_from_slice(&[blue, green, red, 255]);
                    }
                    _ => panic!("unexpected test RGB format"),
                }
            }
        }
        frame
    }

    fn receive_packets(encoder: &mut encoder::Video, packets: &mut Vec<ffmpeg::Packet>) {
        loop {
            let mut packet = ffmpeg::Packet::empty();
            match encoder.receive_packet(&mut packet) {
                Ok(()) => packets.push(packet),
                Err(ffmpeg::Error::Eof) => break,
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::ffi::EAGAIN => break,
                Err(error) => panic!("receive encoded packet: {error}"),
            }
        }
    }

    fn receive_frames(decoder: &mut ffmpeg::decoder::Video, frames: &mut Vec<frame::Video>) {
        loop {
            let mut frame = frame::Video::empty();
            match decoder.receive_frame(&mut frame) {
                Ok(()) => frames.push(frame),
                Err(ffmpeg::Error::Eof) => break,
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::ffi::EAGAIN => break,
                Err(error) => panic!("receive decoded frame: {error}"),
            }
        }
    }

    fn decoded_rgb(opened: &mut OpenedVideoEncoder, input: &frame::Video) -> frame::Video {
        let mut yuv = frame::Video::empty();
        opened
            .converter
            .as_mut()
            .unwrap()
            .run(input, &mut yuv)
            .unwrap();
        assert_eq!(yuv.format(), format::Pixel::YUV420P);
        let expected_luma = [63u8, 173, 32, 16, 235, 126];
        for (index, expected) in expected_luma.into_iter().enumerate() {
            let x = (index * 2 + 1) * yuv.width() as usize / 12;
            let y = yuv.height() as usize / 2;
            let actual = yuv.data(0)[y * yuv.stride(0) + x];
            assert!(
                actual.abs_diff(expected) <= 2,
                "limited BT709 luma patch {index}: {actual} vs {expected}"
            );
        }
        yuv.set_pts(Some(0));
        opened.encoder.send_frame(&yuv).unwrap();
        let mut packets = Vec::new();
        receive_packets(&mut opened.encoder, &mut packets);
        opened.encoder.send_eof().unwrap();
        receive_packets(&mut opened.encoder, &mut packets);
        assert!(!packets.is_empty());

        let codec = ffmpeg::decoder::find(ffmpeg::codec::Id::H264).unwrap();
        let mut decoder = context::Context::new_with_codec(codec)
            .decoder()
            .video()
            .unwrap();
        let mut frames = Vec::new();
        for packet in packets {
            decoder.send_packet(&packet).unwrap();
            receive_frames(&mut decoder, &mut frames);
        }
        decoder.send_eof().unwrap();
        receive_frames(&mut decoder, &mut frames);
        assert_eq!(frames.len(), 1);
        let decoded = frames.pop().unwrap();
        assert_eq!(decoded.color_space(), color::Space::BT709);
        assert_eq!(decoded.color_range(), color::Range::MPEG);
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

    #[test]
    fn rgb_software_conversion_matches_declared_bt709_through_encode_decode() {
        for format in [
            format::Pixel::RGB24,
            format::Pixel::RGBA,
            format::Pixel::BGRA,
            format::Pixel::BGRZ,
        ] {
            for scale in [1, 2] {
                let mut opened = open(format, scale, false);
                let decoded = decoded_rgb(&mut opened, &rgb_bars(format));
                for (index, expected) in COLORS.iter().enumerate() {
                    let x = (index * 2 + 1) * decoded.width() as usize / 12;
                    let y = decoded.height() as usize / 2;
                    let offset = y * decoded.stride(0) + x * 3;
                    for (actual, expected) in
                        decoded.data(0)[offset..offset + 3].iter().zip(expected)
                    {
                        assert!(
                            actual.abs_diff(*expected) <= 4,
                            "RGB round trip {format:?} scale {scale} patch {index}: {actual} vs {expected}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn external_rgb_conversion_still_skips_internal_scaler() {
        let opened = open(format::Pixel::BGRA, 1, true);
        assert_eq!(opened.output_format, format::Pixel::YUV420P);
        assert!(opened.converter.is_none());
        assert!(opened.converted_frame_pool.is_none());
    }

    #[test]
    fn rgb_software_nv12_conversion_uses_bt709_limited_luma() {
        ffmpeg::init().unwrap();
        let mut converter = ffmpeg::software::scaling::Context::get(
            format::Pixel::BGRA,
            192,
            64,
            format::Pixel::NV12,
            192,
            64,
            ffmpeg::software::scaling::Flags::FAST_BILINEAR,
        )
        .unwrap();
        configure_rgb_converter(&mut converter, format::Pixel::BGRA, format::Pixel::NV12).unwrap();
        let mut output = frame::Video::empty();
        converter
            .run(&rgb_bars(format::Pixel::BGRA), &mut output)
            .unwrap();
        for (index, expected) in [63u8, 173, 32, 16, 235, 126].into_iter().enumerate() {
            let actual = output.data(0)[32 * output.stride(0) + index * 32 + 16];
            assert!(actual.abs_diff(expected) <= 2);
        }
    }

    #[test]
    fn rgb_to_rgb_conversion_preserves_channel_values() {
        ffmpeg::init().unwrap();
        let mut converter = ffmpeg::software::scaling::Context::get(
            format::Pixel::BGRA,
            192,
            64,
            format::Pixel::RGB24,
            192,
            64,
            ffmpeg::software::scaling::Flags::FAST_BILINEAR,
        )
        .unwrap();
        configure_rgb_converter(&mut converter, format::Pixel::BGRA, format::Pixel::RGB24).unwrap();
        let mut output = frame::Video::empty();
        converter
            .run(&rgb_bars(format::Pixel::BGRA), &mut output)
            .unwrap();
        for (index, expected) in COLORS.iter().enumerate() {
            let offset = 32 * output.stride(0) + (index * 32 + 16) * 3;
            assert_eq!(&output.data(0)[offset..offset + 3], expected);
        }
    }

    #[test]
    fn existing_yuv_input_selection_and_scaling_are_unchanged() {
        let opened = open(format::Pixel::YUV420P, 1, false);
        assert_eq!(opened.output_format, format::Pixel::YUV420P);
        assert!(opened.converter.is_none());
        let mut scaled = open(format::Pixel::YUV420P, 2, false);
        assert_eq!(scaled.output_format, format::Pixel::YUV420P);
        let mut original = ffmpeg::software::scaling::Context::get(
            format::Pixel::YUV420P,
            192,
            64,
            format::Pixel::YUV420P,
            96,
            32,
            ffmpeg::software::scaling::Flags::BICUBIC,
        )
        .unwrap();
        let mut input = frame::Video::new(format::Pixel::YUV420P, 192, 64);
        for plane in 0..input.planes() {
            for (index, byte) in input.data_mut(plane).iter_mut().enumerate() {
                *byte = ((index + plane * 37) % 256) as u8;
            }
        }
        let mut expected = frame::Video::empty();
        let mut actual = frame::Video::empty();
        original.run(&input, &mut expected).unwrap();
        scaled
            .converter
            .as_mut()
            .unwrap()
            .run(&input, &mut actual)
            .unwrap();
        for plane in 0..actual.planes() {
            let width = actual.plane_width(plane) as usize;
            for row in 0..actual.plane_height(plane) as usize {
                let actual_offset = row * actual.stride(plane);
                let expected_offset = row * expected.stride(plane);
                assert_eq!(
                    &actual.data(plane)[actual_offset..actual_offset + width],
                    &expected.data(plane)[expected_offset..expected_offset + width],
                );
            }
        }
    }

    #[test]
    fn rgb_classification_does_not_treat_yuv_or_hardware_as_rgb() {
        for format in [
            format::Pixel::RGB24,
            format::Pixel::BGRA,
            format::Pixel::BGRZ,
        ] {
            assert!(is_rgb(format));
        }
        for format in [
            format::Pixel::YUV420P,
            format::Pixel::NV12,
            format::Pixel::GRAY8,
            format::Pixel::CUDA,
            format::Pixel::None,
        ] {
            assert!(!is_rgb(format));
        }
    }
}

#[cfg(test)]
mod video_bitrate_tests {
    use super::*;

    static ENCODERS: [&str; 5] = ["h264_nvenc", "h264_amf", "h264_qsv", "h264_mf", "libx264"];

    fn moving_noise(width: u32, height: u32, index: u32) -> frame::Video {
        let mut frame = frame::Video::new(format::Pixel::NV12, width, height);
        let mut state = 0x9E37_79B9u32 ^ index.wrapping_mul(0x85EB_CA6B);
        for plane in 0..2 {
            let stride = frame.stride(plane);
            let rows = if plane == 0 { height } else { height / 2 } as usize;
            let data = frame.data_mut(plane);
            for row in 0..rows {
                for byte in &mut data[row * stride..row * stride + width as usize] {
                    state ^= state << 13;
                    state ^= state >> 17;
                    state ^= state << 5;
                    *byte = 112 + (state >> 27) as u8;
                }
            }
        }
        frame
    }

    fn encoded_bitrate(builder: H264EncoderBuilder, seconds: u32) -> Option<(String, f64)> {
        let config = builder.input_config;
        let fps = config.frame_rate.0 as u32 / config.frame_rate.1.max(1) as u32;
        let mut encoder = builder.build_standalone().ok()?;
        let mut bytes = 0usize;
        let mut count = |packet: crate::video::h264_packet::EncodedPacket| {
            bytes += packet.data.len();
            Ok(())
        };
        for index in 0..fps * seconds {
            encoder
                .encode_frame(
                    moving_noise(config.width, config.height, index),
                    Duration::from_secs_f64(f64::from(index) / f64::from(fps)),
                    &mut count,
                )
                .expect("frame encodes");
        }
        encoder.flush(&mut count).expect("encoder flushes");
        Some((
            encoder.codec_name().to_string(),
            bytes as f64 * 8.0 / f64::from(seconds),
        ))
    }

    fn nv12(width: u32, height: u32, fps: i32) -> VideoInfo {
        VideoInfo {
            pixel_format: format::Pixel::NV12,
            width,
            height,
            time_base: ffmpeg::Rational(1, 1_000_000),
            frame_rate: ffmpeg::Rational(fps, 1),
        }
    }

    #[test]
    fn libx264_encodes_at_the_video_bitrate_instead_of_the_quality_target() {
        ffmpeg::init().ok();
        let config = nv12(640, 360, 60);
        let quality_target = get_bitrate(640, 360, 60.0, H264EncoderBuilder::QUALITY_BPP) as f64;
        let builder = || {
            H264EncoderBuilder::new(config)
                .with_bpp(H264EncoderBuilder::QUALITY_BPP)
                .with_encoder_priority_override(&["libx264"])
        };
        let (_, quality) = encoded_bitrate(builder().with_video_bitrate(None), 3).unwrap();
        assert!(
            (quality / quality_target - 1.0).abs() < 0.15,
            "{quality} for {quality_target}"
        );
        for target in [2_000_000u32, 6_000_000] {
            let (codec, actual) =
                encoded_bitrate(builder().with_video_bitrate(Some(target)), 3).unwrap();
            assert_eq!(codec, "libx264");
            assert!(
                (actual / f64::from(target) - 1.0).abs() < 0.15,
                "{actual} for {target}"
            );
        }
    }

    #[test]
    fn a_later_bits_per_pixel_does_not_undo_the_video_bitrate_unless_asked() {
        let config = nv12(1920, 1080, 60);
        let target =
            |builder: H264EncoderBuilder| builder.bitrate_target.bits_per_second(1920, 1080, 60.0);
        let quality = get_bitrate(1920, 1080, 60.0, H264EncoderBuilder::QUALITY_BPP);
        assert_eq!(target(H264EncoderBuilder::new(config)), quality);
        assert_eq!(
            target(H264EncoderBuilder::new(config).with_video_bitrate(Some(12_000_000))),
            12_000_000
        );
        assert_eq!(
            target(
                H264EncoderBuilder::new(config)
                    .with_video_bitrate(Some(12_000_000))
                    .with_video_bitrate(None)
            ),
            12_000_000
        );
        assert_eq!(
            target(
                H264EncoderBuilder::new(config)
                    .with_video_bitrate(Some(12_000_000))
                    .with_bpp(H264EncoderBuilder::QUALITY_BPP)
            ),
            quality
        );
        assert_eq!(
            target(H264EncoderBuilder::new(config).with_video_bitrate(Some(u32::MAX))),
            MAX_BITRATE
        );
    }

    #[test]
    #[ignore = "measures every H.264 encoder this machine has; slow and hardware dependent"]
    fn every_available_encoder_takes_the_highest_studio_bitrate() {
        ffmpeg::init().ok();
        #[cfg(target_os = "windows")]
        crate::video::isolated_self_test::tests::register_test_host();
        let target = 400_000_000u32;
        let mut failures = Vec::new();
        for (width, height, fps) in [(1920u32, 1080u32, 60u32), (2560, 1440, 60)] {
            for name in ENCODERS.iter() {
                let builder = |bitrate| {
                    H264EncoderBuilder::new(nv12(width, height, fps as i32))
                        .with_encoder_priority_override(std::slice::from_ref(name))
                        .with_video_bitrate(Some(bitrate))
                };
                if builder(30_000_000).build_standalone().is_err() {
                    println!("{name}: unavailable on this machine");
                    continue;
                }
                let mut encoder = match builder(target).build_standalone() {
                    Ok(encoder) => encoder,
                    Err(error) => {
                        println!("{name} {width}x{height}@{fps}: rejected: {error}");
                        failures.push(format!("{name} {width}x{height}: {error}"));
                        continue;
                    }
                };
                let seconds = 2;
                let mut bytes = 0usize;
                let mut count = |packet: crate::video::h264_packet::EncodedPacket| {
                    bytes += packet.data.len();
                    Ok(())
                };
                let encoded = (0..fps * seconds).try_for_each(|index| {
                    encoder.encode_frame(
                        moving_noise(width, height, index),
                        Duration::from_secs_f64(f64::from(index) / f64::from(fps)),
                        &mut count,
                    )
                });
                let flushed = encoded.and_then(|()| encoder.flush(&mut count));
                match flushed {
                    Ok(()) => println!(
                        "{} {width}x{height}@{fps} target 400 Mbps: {:.1} Mbps",
                        encoder.codec_name(),
                        bytes as f64 * 8.0 / f64::from(seconds) / 1e6
                    ),
                    Err(error) => {
                        println!("{name} {width}x{height}@{fps}: encode failed: {error:?}");
                        failures.push(format!("{name} {width}x{height}: {error:?}"));
                    }
                }
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
    }

    #[test]
    #[ignore = "measures every H.264 encoder this machine has; slow and hardware dependent"]
    fn every_available_encoder_encodes_at_the_video_bitrate() {
        ffmpeg::init().ok();
        #[cfg(target_os = "windows")]
        crate::video::isolated_self_test::tests::register_test_host();
        let mut measured = 0;
        for (width, height, fps) in [(1920, 1080, 60), (1920, 1080, 120), (2560, 1440, 100)] {
            for bits_per_pixel in [0.05, 0.25] {
                let pixel_rate = f64::from(width * height * fps as u32);
                let target = (pixel_rate * bits_per_pixel / 1e6).round() as u32 * 1_000_000;
                for name in ENCODERS.iter() {
                    let builder = H264EncoderBuilder::new(nv12(width, height, fps))
                        .with_encoder_priority_override(std::slice::from_ref(name))
                        .with_video_bitrate(Some(target));
                    let Some((codec, actual)) = encoded_bitrate(builder, 4) else {
                        println!("{name}: unavailable");
                        continue;
                    };
                    let ratio = actual / f64::from(target);
                    println!(
                        "{codec} {width}x{height}@{fps} target {:.1} Mbps: {:.2} Mbps ({:+.1}%)",
                        f64::from(target) / 1e6,
                        actual / 1e6,
                        (ratio - 1.0) * 100.0
                    );
                    assert!((ratio - 1.0).abs() < 0.2, "{codec}: {actual} for {target}");
                    measured += 1;
                }
            }
        }
        assert!(measured > 0);
    }
}
