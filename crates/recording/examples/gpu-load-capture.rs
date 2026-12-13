#[cfg(not(windows))]
fn main() {
    eprintln!("gpu-load-capture runs on Windows only");
}

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    win::run()
}

#[cfg(windows)]
mod win {
    use std::{
        path::{Path, PathBuf},
        process::{Child, Command, Stdio},
        time::Duration,
    };

    use anyhow::{Context, anyhow, bail};
    use clap::Parser;
    use frameever_recording::{
        RecordingDefaults, instant_recording, screen_capture::ScreenCaptureTarget, studio_recording,
    };
    use scap_targets::{
        Display,
        bounds::{LogicalBounds, LogicalPosition, LogicalSize},
    };

    const LOAD_TITLE: &str = "FrameEver GPU Load";

    #[derive(Clone, Copy, clap::ValueEnum, Debug)]
    enum Mode {
        Studio,
        StudioOop,
        Instant,
    }

    #[derive(Clone, Copy, clap::ValueEnum, Debug)]
    enum Target {
        Window,
        Display,
        Area,
    }

    #[derive(Parser)]
    struct Args {
        #[arg(long, value_enum, default_value_t = Mode::Studio)]
        mode: Mode,
        #[arg(long, value_enum, default_value_t = Target::Window)]
        target: Target,
        #[arg(long, default_value_t = 10.0)]
        seconds: f64,
        #[arg(long, default_value_t = 200)]
        iterations: u32,
        #[arg(long)]
        no_load: bool,
        #[arg(long, default_value_t = 60)]
        fps: u32,
        #[arg(long)]
        keep: bool,
        #[arg(long)]
        undecorated: bool,
        #[arg(long)]
        resize_after: Option<f64>,
        #[arg(long)]
        load_vsync: bool,
        #[arg(long)]
        window_title: Option<String>,
        #[arg(long)]
        raw: bool,
        #[arg(long)]
        window_only: bool,
        #[arg(long)]
        dda: bool,
    }

    struct Load(Option<Child>);

    impl Drop for Load {
        fn drop(&mut self) {
            if let Some(child) = self.0.as_mut() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }

    fn release_dir() -> anyhow::Result<PathBuf> {
        let exe = std::env::current_exe()?;
        exe.parent()
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .ok_or_else(|| anyhow!("cannot find the target directory"))
    }

    fn start_load(args: &Args) -> anyhow::Result<Load> {
        if args.no_load {
            return Ok(Load(None));
        }
        let exe = release_dir()?.join("frameever-gpu-load.exe");
        let mut command = Command::new(&exe);
        if args.undecorated {
            command.arg("--undecorated");
        }
        if args.load_vsync {
            command.arg("--vsync");
        }
        if let Some(after) = args.resize_after {
            command.args(["--resize-after", &after.to_string()]);
        }
        let child = command
            .args([
                "--iterations",
                &args.iterations.to_string(),
                "--seconds",
                &(args.seconds + 15.0).to_string(),
            ])
            .stdout(
                std::fs::File::create(std::env::temp_dir().join("frameever-gpu-load.log"))
                    .map(Stdio::from)
                    .unwrap_or_else(|_| Stdio::null()),
            )
            .spawn()
            .with_context(|| format!("start {}", exe.display()))?;
        Ok(Load(Some(child)))
    }

    fn find_load_window() -> Option<scap_targets::Window> {
        find_window(LOAD_TITLE)
    }

    fn find_window(title: &str) -> Option<scap_targets::Window> {
        scap_targets::Window::list()
            .into_iter()
            .find(|w| w.name().is_some_and(|n| n.contains(title)))
    }

    fn target(args: &Args) -> anyhow::Result<ScreenCaptureTarget> {
        let display = Display::primary();
        Ok(match args.target {
            Target::Window => {
                let title = args.window_title.as_deref().unwrap_or(LOAD_TITLE);
                let window =
                    find_window(title).ok_or_else(|| anyhow!("window {title:?} not found"))?;
                ScreenCaptureTarget::Window { id: window.id() }
            }
            Target::Display => ScreenCaptureTarget::Display { id: display.id() },
            Target::Area => {
                let title = args.window_title.as_deref().unwrap_or(LOAD_TITLE);
                let window =
                    find_window(title).ok_or_else(|| anyhow!("window {title:?} not found"))?;
                let bounds = window
                    .raw_handle()
                    .logical_bounds()
                    .ok_or_else(|| anyhow!("no window bounds"))?;
                let size = display
                    .logical_size()
                    .ok_or_else(|| anyhow!("no display size"))?;
                let x = bounds.position().x().max(0.0);
                let y = bounds.position().y().max(0.0);
                ScreenCaptureTarget::Area {
                    screen: display.id(),
                    bounds: LogicalBounds::new(
                        LogicalPosition::new(x, y),
                        LogicalSize::new(
                            bounds.size().width().min(size.width() - x),
                            bounds.size().height().min(size.height() - y),
                        ),
                    ),
                }
            }
        })
    }

    fn files(dir: &Path, out: &mut Vec<PathBuf>) {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    files(&path, out);
                } else {
                    out.push(path);
                }
            }
        }
    }

    fn video_input(project: &Path) -> anyhow::Result<String> {
        let mut all = Vec::new();
        files(project, &mut all);
        for name in ["output.mp4", "display.mp4"] {
            if let Some(found) = all
                .iter()
                .find(|p| p.file_name().is_some_and(|n| n == name))
            {
                return Ok(found.display().to_string());
            }
        }
        let fragments = all
            .iter()
            .find(|p| {
                p.file_name().is_some_and(|n| n == "init.mp4")
                    && p.parent()
                        .and_then(Path::file_name)
                        .is_some_and(|n| n == "display")
            })
            .and_then(|p| p.parent())
            .map(Path::to_path_buf)
            .ok_or_else(|| {
                anyhow!(
                    "no display video in {}: {:?}",
                    project.display(),
                    all.iter()
                        .map(|p| p.strip_prefix(project).unwrap_or(p).display().to_string())
                        .collect::<Vec<_>>()
                )
            })?;
        let mut parts: Vec<PathBuf> = std::fs::read_dir(&fragments)
            .with_context(|| format!("read {}", fragments.display()))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|e| e == "m4s"))
            .collect();
        parts.sort();
        let mut list = vec![fragments.join("init.mp4").display().to_string()];
        list.extend(parts.iter().map(|p| p.display().to_string()));
        Ok(format!("concat:{}", list.join("|")))
    }

    struct Stats {
        frames: usize,
        span: f64,
        width: u32,
        height: u32,
        codec: String,
        gaps_over_50ms: usize,
        max_gap_ms: f64,
        p99_gap_ms: f64,
        tiny: usize,
    }

    fn measure(input: &str) -> anyhow::Result<Stats> {
        let mut ctx = ffmpeg::format::input(&input).with_context(|| format!("open {input}"))?;
        let stream = ctx
            .streams()
            .best(ffmpeg::media::Type::Video)
            .ok_or_else(|| anyhow!("no video stream"))?;
        let index = stream.index();
        let time_base = f64::from(stream.time_base());
        let params = stream.parameters();
        let decoder = ffmpeg::codec::context::Context::from_parameters(params)?;
        let video = decoder.decoder().video()?;
        let (width, height) = (video.width(), video.height());
        let codec = video
            .codec()
            .map(|c| c.name().to_string())
            .unwrap_or_default();
        let mut tiny = 0;
        let mut times: Vec<f64> = Vec::new();
        for (s, p) in ctx.packets() {
            if s.index() != index {
                continue;
            }
            if p.size() < 2048 {
                tiny += 1;
            }
            if let Some(t) = p.pts() {
                times.push(t as f64 * time_base);
            }
        }
        times.sort_by(f64::total_cmp);
        if times.len() < 2 {
            bail!("only {} video frames", times.len());
        }
        let mut gaps: Vec<f64> = times.windows(2).map(|w| (w[1] - w[0]) * 1000.0).collect();
        let gaps_over_50ms = gaps.iter().filter(|g| **g > 50.0).count();
        gaps.sort_by(f64::total_cmp);
        let p99 = gaps[((gaps.len() as f64) * 0.99) as usize].min(gaps[gaps.len() - 1]);
        Ok(Stats {
            frames: times.len(),
            span: times[times.len() - 1] - times[0],
            width,
            height,
            codec,
            gaps_over_50ms,
            max_gap_ms: gaps[gaps.len() - 1],
            p99_gap_ms: p99,
            tiny,
        })
    }

    async fn record(args: &Args, project: PathBuf) -> anyhow::Result<()> {
        let target = target(args)?;
        let defaults = RecordingDefaults::default();
        match args.mode {
            Mode::Studio | Mode::StudioOop => {
                let handle = defaults
                    .apply_to_studio_builder(
                        studio_recording::Actor::builder(project, target),
                        Some(args.fps),
                    )
                    .with_keyboard_capture(false)
                    .with_window_only(args.window_only)
                    .with_fragmented(true)
                    .with_out_of_process_muxer(matches!(args.mode, Mode::StudioOop))
                    .build()
                    .await?;
                tokio::time::sleep(Duration::from_secs_f64(args.seconds)).await;
                handle.stop().await?;
            }
            Mode::Instant => {
                let handle = defaults
                    .apply_to_instant_builder(instant_recording::Actor::builder(project, target))
                    .with_max_fps(args.fps)
                    .with_window_only(args.window_only)
                    .build()
                    .await?;
                tokio::time::sleep(Duration::from_secs_f64(args.seconds)).await;
                handle.stop().await?;
            }
        }
        Ok(())
    }

    fn raw_capture(args: &Args) -> anyhow::Result<()> {
        use std::sync::{
            Arc, Mutex,
            atomic::{AtomicU32, Ordering},
        };
        let title = args.window_title.as_deref().unwrap_or(LOAD_TITLE);
        let item = match args.target {
            Target::Window => find_window(title)
                .ok_or_else(|| anyhow!("window {title:?} not found"))?
                .raw_handle()
                .try_as_capture_item()?,
            _ => Display::primary().raw_handle().try_as_capture_item()?,
        };
        let count = Arc::new(AtomicU32::new(0));
        let times = Arc::new(Mutex::new(Vec::<i64>::new()));
        let mut capturer = scap_direct3d::Capturer::new(
            item,
            scap_direct3d::Settings {
                is_border_required: Some(false),
                is_cursor_capture_enabled: Some(false),
                min_update_interval: Some(Duration::from_millis(1)),
                fps: Some(args.fps),
                ..Default::default()
            },
            {
                let count = count.clone();
                let times = times.clone();
                move |frame| {
                    count.fetch_add(1, Ordering::Relaxed);
                    times
                        .lock()
                        .unwrap()
                        .push(frame.system_relative_time().Duration);
                    Ok(())
                }
            },
            || Ok(()),
            None,
        )?;
        capturer.start()?;
        std::thread::sleep(Duration::from_secs_f64(args.seconds));
        capturer.stop()?;
        let times = times.lock().unwrap().clone();
        let gaps = times
            .windows(2)
            .filter(|w| (w[1] - w[0]) as f64 / 10_000.0 > 50.0)
            .count();
        println!(
            "raw target={:?} frames={} fps={:.1} gaps>50ms={}",
            args.target,
            count.load(Ordering::Relaxed),
            f64::from(count.load(Ordering::Relaxed)) / args.seconds,
            gaps
        );
        Ok(())
    }

    fn dda_capture(args: &Args) -> anyhow::Result<()> {
        use windows::Win32::Graphics::{
            Direct3D::D3D_DRIVER_TYPE_UNKNOWN,
            Direct3D11::{D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice},
            Dxgi::{
                CreateDXGIFactory1, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
                IDXGIFactory1, IDXGIOutput1,
            },
        };
        use windows::core::Interface;
        let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }?;
        let adapter = unsafe { factory.EnumAdapters1(0) }?;
        let output: IDXGIOutput1 = unsafe { adapter.EnumOutputs(0) }?.cast()?;
        let mut device = None;
        unsafe {
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                Default::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )
        }?;
        let device = device.ok_or_else(|| anyhow!("no device"))?;
        let output5: windows::Win32::Graphics::Dxgi::IDXGIOutput5 = output.cast()?;
        let duplication = unsafe {
            output5.DuplicateOutput1(
                &device,
                0,
                &[windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM],
            )
        };
        let duplication = duplication?;
        let start = std::time::Instant::now();
        let mut presents = Vec::new();
        while start.elapsed().as_secs_f64() < args.seconds {
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut resource = None;
            match unsafe { duplication.AcquireNextFrame(100, &mut info, &mut resource) } {
                Ok(()) => {
                    if info.LastPresentTime != 0 {
                        presents.push(start.elapsed().as_secs_f64());
                    }
                    drop(resource);
                    unsafe { duplication.ReleaseFrame() }?;
                }
                Err(error) if error.code() == DXGI_ERROR_WAIT_TIMEOUT => {}
                Err(error) => return Err(error.into()),
            }
        }
        let gaps = presents.windows(2).filter(|w| w[1] - w[0] > 0.05).count();
        println!(
            "dda frames={} fps={:.1} gaps>50ms={}",
            presents.len(),
            presents.len() as f64 / args.seconds,
            gaps
        );
        Ok(())
    }

    pub fn run() -> anyhow::Result<()> {
        use windows::Win32::UI::HiDpi::{PROCESS_PER_MONITOR_DPI_AWARE, SetProcessDpiAwareness};
        unsafe {
            let _ = SetProcessDpiAwareness(PROCESS_PER_MONITOR_DPI_AWARE);
        }
        let args = Args::parse();
        let _ = tracing_subscriber::fmt()
            .with_env_filter(
                tracing_subscriber::EnvFilter::try_from_default_env()
                    .unwrap_or_else(|_| "warn".into()),
            )
            .with_writer(std::io::stderr)
            .try_init();
        ffmpeg::init()?;
        if std::env::var_os(frameever_recording::oop_muxer::ENV_BIN_PATH).is_none() {
            let muxer = release_dir()?.join("frameever-muxer.exe");
            if muxer.exists() {
                unsafe { std::env::set_var(frameever_recording::oop_muxer::ENV_BIN_PATH, muxer) };
            }
        }

        let load = start_load(&args)?;
        if !args.no_load {
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            while find_load_window().is_none() {
                if std::time::Instant::now() > deadline {
                    bail!("load window did not appear");
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            std::thread::sleep(Duration::from_secs(2));
        }

        if args.dda {
            return dda_capture(&args);
        }
        if args.raw {
            return raw_capture(&args);
        }

        let scratch = tempfile::tempdir()?;
        let project = scratch.path().join("bench.ever");
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?;
        runtime.block_on(record(&args, project.clone()))?;
        drop(load);

        let stats = measure(&video_input(&project)?)?;
        let fps = (stats.frames - 1) as f64 / stats.span;
        println!(
            "mode={:?} target={:?} load={} size={}x{} codec={} frames={} span={:.2}s fps={:.1} unique_fps={:.1} gaps>50ms={} p99_gap={:.1}ms max_gap={:.1}ms",
            args.mode,
            args.target,
            !args.no_load,
            stats.width,
            stats.height,
            stats.codec,
            stats.frames,
            stats.span,
            fps,
            (stats.frames - stats.tiny) as f64 / stats.span,
            stats.gaps_over_50ms,
            stats.p99_gap_ms,
            stats.max_gap_ms
        );
        if args.keep {
            let kept = scratch.keep();
            println!("kept {}", kept.display());
        }
        Ok(())
    }
}
