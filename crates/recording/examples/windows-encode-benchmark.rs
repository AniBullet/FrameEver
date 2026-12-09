#[cfg(windows)]
mod bench {
    use clap::Parser;
    use frameever_enc_ffmpeg::{
        h264::H264Preset,
        segmented_stream::{SegmentedVideoEncoder, SegmentedVideoEncoderConfig},
    };
    use frameever_media_info::VideoInfo;
    use scap_direct3d::{PixelFormat, StagingTexturePool};
    use std::time::{Duration, Instant};
    use windows::Win32::{
        Foundation::HMODULE,
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::{
                D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BOX,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11CreateDevice,
                ID3D11Device, ID3D11DeviceContext, ID3D11RenderTargetView, ID3D11Texture2D,
            },
            Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC},
        },
    };

    #[derive(Parser)]
    struct Args {
        #[arg(long, default_value_t = 2560)]
        width: u32,
        #[arg(long, default_value_t = 1440)]
        height: u32,
        #[arg(long, default_value_t = 60)]
        fps: u32,
        #[arg(long, default_value_t = 600)]
        frames: u32,
        #[arg(long, default_value = "studio")]
        mode: String,
        #[arg(long, default_value = "readback")]
        path: String,
        #[arg(long, default_value_t = 1920)]
        output_width: u32,
        #[arg(long, default_value_t = 1080)]
        output_height: u32,
        #[arg(long)]
        output_dir: Option<std::path::PathBuf>,
    }

    struct Source {
        device: ID3D11Device,
        context: ID3D11DeviceContext,
        texture: ID3D11Texture2D,
        target: ID3D11RenderTargetView,
        band: Vec<u8>,
        width: u32,
        height: u32,
    }

    const BAND_ROWS: u32 = 240;

    impl Source {
        fn new(width: u32, height: u32) -> windows::core::Result<Self> {
            let mut device = None;
            let mut context = None;
            unsafe {
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_HARDWARE,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut context),
                )?;
            }
            let device = device.expect("device");
            let context = context.expect("context");
            let desc = D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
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
            let mut texture = None;
            unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture))? };
            let texture = texture.expect("texture");
            let mut target = None;
            unsafe { device.CreateRenderTargetView(&texture, None, Some(&mut target))? };
            let mut seed = 0x2545_f491_u32;
            let band = (0..(width * BAND_ROWS * 4))
                .map(|_| {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    seed as u8
                })
                .collect();
            Ok(Self {
                device,
                context,
                texture,
                target: target.expect("render target"),
                band,
                width,
                height,
            })
        }

        fn paint(&self, index: u32) {
            let shade = (index % 240) as f32 / 240.0;
            let top = (index * 8) % (self.height - BAND_ROWS);
            let area = D3D11_BOX {
                left: 0,
                top,
                front: 0,
                right: self.width,
                bottom: top + BAND_ROWS,
                back: 1,
            };
            unsafe {
                self.context
                    .ClearRenderTargetView(&self.target, &[shade, 0.3, 1.0 - shade, 1.0]);
                self.context.UpdateSubresource(
                    &self.texture,
                    0,
                    Some(&area),
                    self.band.as_ptr().cast(),
                    self.width * 4,
                    0,
                );
            }
        }
    }

    #[derive(Default)]
    struct Stage(Vec<f64>);

    impl Stage {
        fn add(&mut self, elapsed: Duration) {
            self.0.push(elapsed.as_secs_f64() * 1000.0);
        }

        fn line(&mut self, name: &str) -> String {
            self.0.sort_by(f64::total_cmp);
            let at = |q: f64| self.0[((self.0.len() - 1) as f64 * q).round() as usize];
            let mean = self.0.iter().sum::<f64>() / self.0.len() as f64;
            format!(
                "{name:>9}: mean {mean:6.2} ms  p50 {:6.2}  p95 {:6.2}  max {:6.2}",
                at(0.5),
                at(0.95),
                at(1.0)
            )
        }
    }

    pub fn run() -> anyhow::Result<()> {
        let args = Args::parse();
        ffmpeg::init()?;
        let source = Source::new(args.width, args.height)?;
        let staging = StagingTexturePool::new(source.device.clone(), PixelFormat::R8G8B8A8Unorm);
        let (preset, bpp, output_size) = match args.mode.as_str() {
            "studio" => (
                H264Preset::Ultrafast,
                frameever_enc_ffmpeg::h264::H264EncoderBuilder::QUALITY_BPP,
                None,
            ),
            "ultra" => (
                H264Preset::Medium,
                frameever_enc_ffmpeg::h264::H264EncoderBuilder::ULTRA_BPP,
                None,
            ),
            "instant" => (
                H264Preset::Ultrafast,
                frameever_enc_ffmpeg::h264::H264EncoderBuilder::INSTANT_MODE_BPP,
                Some((args.output_width, args.output_height)),
            ),
            other => anyhow::bail!("unknown mode {other}"),
        };
        let dir = match &args.output_dir {
            Some(dir) => dir.clone(),
            None => std::env::temp_dir().join("frameever-encode-benchmark"),
        };
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        let video_info = VideoInfo::from_raw_ffmpeg(
            ffmpeg::format::Pixel::RGBA,
            args.width,
            args.height,
            args.fps,
        );
        let mut encoder = SegmentedVideoEncoder::init_with_timed_fragments(
            dir.clone(),
            video_info,
            SegmentedVideoEncoderConfig {
                segment_duration: Duration::from_secs(2),
                preset,
                bpp,
                output_size,
                d3d11_hw_input: (args.path != "readback").then(|| source.device.clone()),
                ..Default::default()
            },
            args.mode != "instant",
        )?;
        let zero_copy = args.path == "d3d11";
        if args.path != "readback" && !encoder.is_d3d11_hw_input() {
            anyhow::bail!("the encoder did not take D3D11 input");
        }

        let mut readback = Stage::default();
        let mut copy = Stage::default();
        let mut encode = Stage::default();
        let mut total = Stage::default();
        let frame_interval = Duration::from_secs_f64(1.0 / f64::from(args.fps));
        let started = Instant::now();
        for index in 0..args.frames {
            source.paint(index);
            let frame_start = Instant::now();
            let (frame, mapped) = if zero_copy {
                let frame = encoder.d3d11_frame(&source.texture, args.width, args.height)?;
                (frame, frame_start)
            } else {
                let buffer = scap_direct3d::read_texture(
                    &source.context,
                    &source.texture,
                    &staging,
                    args.width,
                    args.height,
                    PixelFormat::R8G8B8A8Unorm,
                )?;
                let mapped = Instant::now();
                (scap_ffmpeg::buffer_as_ffmpeg(&buffer), mapped)
            };
            readback.add(mapped - frame_start);
            let copied = Instant::now();
            copy.add(copied - mapped);
            encoder.queue_frame(frame, frame_interval * index)?;
            let encoded = Instant::now();
            encode.add(encoded - copied);
            total.add(encoded - frame_start);
        }
        let elapsed = started.elapsed();
        let finish_start = Instant::now();
        encoder.finish()?;
        let finish = finish_start.elapsed();

        println!(
            "{}x{} @ {} fps, mode {}, path {}, {} frames, encoder input RGBA from a D3D11 texture",
            args.width, args.height, args.fps, args.mode, args.path, args.frames
        );
        println!("{}", readback.line("readback"));
        println!("{}", copy.line("copy"));
        println!("{}", encode.line("encode"));
        println!("{}", total.line("per frame"));
        println!(
            "throughput: {:.1} fps unpaced ({} frames in {:.2} s), finish {:.0} ms",
            f64::from(args.frames) / elapsed.as_secs_f64(),
            args.frames,
            elapsed.as_secs_f64(),
            finish.as_secs_f64() * 1000.0
        );
        println!("output: {}", dir.display());
        Ok(())
    }
}

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    bench::run()
}

#[cfg(not(windows))]
fn main() {}
