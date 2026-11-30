#[cfg(not(windows))]
fn main() {
    eprintln!("Windows only");
}

#[cfg(windows)]
mod check {
    use frameever_recording::{
        instant_recording,
        screen_capture::{
            ScreenCaptureTarget,
            span::{PixelRect, span_layout},
        },
    };
    use scap_targets::{
        Display,
        bounds::{LogicalBounds, LogicalPosition, LogicalSize},
    };
    use std::{
        path::{Path, PathBuf},
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        time::{Duration, Instant},
    };
    use windows::{
        Win32::{
            Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM},
            Graphics::Gdi::{CreateSolidBrush, DeleteObject, FillRect, GetDC, ReleaseDC},
            System::LibraryLoader::GetModuleHandleW,
            UI::{
                HiDpi::{
                    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
                },
                WindowsAndMessaging::{
                    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, MSG,
                    PM_REMOVE, PeekMessageW, RegisterClassW, SW_SHOWNOACTIVATE, ShowWindow,
                    TranslateMessage, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
                    WS_POPUP,
                },
            },
        },
        core::w,
    };

    const RECORD_FOR: Duration = Duration::from_secs(6);

    struct Layout {
        anchor: Display,
        area: PixelRect,
    }

    fn physical(display: &Display) -> PixelRect {
        let bounds = display
            .raw_handle()
            .physical_bounds()
            .expect("display bounds");
        PixelRect::new(
            bounds.position().x() as i32,
            bounds.position().y() as i32,
            bounds.size().width() as u32,
            bounds.size().height() as u32,
        )
    }

    fn straddling_area(a: PixelRect, b: PixelRect) -> Option<PixelRect> {
        let (w, h) = (640i32, 480i32);
        let x_overlap = (a.x.max(b.x), (a.right().min(b.right())) as i32);
        let y_overlap = (a.y.max(b.y), (a.bottom().min(b.bottom())) as i32);
        if a.bottom() as i32 == b.y || b.bottom() as i32 == a.y {
            let edge = if a.bottom() as i32 == b.y { b.y } else { a.y };
            let cx = (x_overlap.0 + x_overlap.1) / 2;
            (x_overlap.1 - x_overlap.0 >= w)
                .then(|| PixelRect::new(cx - w / 2, edge - h / 2, w as u32, h as u32))
        } else if a.right() as i32 == b.x || b.right() as i32 == a.x {
            let edge = if a.right() as i32 == b.x { b.x } else { a.x };
            let cy = (y_overlap.0 + y_overlap.1) / 2;
            (y_overlap.1 - y_overlap.0 >= h)
                .then(|| PixelRect::new(edge - w / 2, cy - h / 2, w as u32, h as u32))
        } else {
            None
        }
    }

    fn layout() -> Layout {
        let displays = Display::list();
        for a in &displays {
            for b in &displays {
                if a.id() == b.id() {
                    continue;
                }
                let Some(area) = straddling_area(physical(a), physical(b)) else {
                    continue;
                };
                return Layout {
                    anchor: a.clone(),
                    area,
                };
            }
        }
        panic!("needs two displays that share an edge");
    }

    unsafe extern "system" fn window_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    fn colour(first: bool, tick: u32) -> (u8, u8, u8) {
        let level = 60 + (tick * 7 % 180) as u8;
        if first { (level, 0, 0) } else { (0, 0, level) }
    }

    fn run_stimulus(area: PixelRect, first_display: PixelRect, stop: Arc<AtomicBool>) {
        unsafe {
            let instance = GetModuleHandleW(None).expect("module handle");
            let class = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance.into(),
                lpszClassName: w!("FrameEverSpanStimulus"),
                ..Default::default()
            };
            RegisterClassW(&class);
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("FrameEverSpanStimulus"),
                w!("FrameEver span stimulus"),
                WS_POPUP,
                area.x,
                area.y,
                area.width as i32,
                area.height as i32,
                None,
                None,
                Some(instance.into()),
                None,
            )
            .expect("stimulus window");
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let mut tick = 0u32;
            let mut msg = MSG::default();
            while !stop.load(Ordering::Relaxed) {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                let dc = GetDC(Some(hwnd));
                let parts = [(false, Some(area)), (true, area.intersect(&first_display))];
                for (first, part) in parts {
                    let Some(part) = part else { continue };
                    let (r, g, b) = colour(first, tick);
                    let brush =
                        CreateSolidBrush(COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16));
                    let local = RECT {
                        left: part.x - area.x,
                        top: part.y - area.y,
                        right: part.right() as i32 - area.x,
                        bottom: part.bottom() as i32 - area.y,
                    };
                    FillRect(dc, &local, brush);
                    let _ = DeleteObject(brush.into());
                }
                ReleaseDC(Some(hwnd), dc);
                tick = tick.wrapping_add(1);
                std::thread::sleep(Duration::from_millis(2));
            }
            let _ = DestroyWindow(hwnd);
        }
    }

    fn assemble(project: &Path) -> PathBuf {
        let display = project.join("content/display");
        if let Ok(true) = std::fs::exists(project.join("content/output.mp4")) {
            return project.join("content/output.mp4");
        }
        let mut segments: Vec<PathBuf> = std::fs::read_dir(&display)
            .expect("segments")
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "m4s"))
            .collect();
        segments.sort();
        let assembled = display.join("assembled.mp4");
        frameever_enc_ffmpeg::remux::concatenate_m4s_segments_with_init(
            &display.join("init.mp4"),
            &segments,
            &assembled,
        )
        .expect("assemble segments");
        assembled
    }

    struct Analysis {
        width: u32,
        height: u32,
        frames: usize,
        seconds: f64,
        distinct: usize,
        red_ok: usize,
        blue_ok: usize,
        median_gap_ms: f64,
        worst_gap_ms: f64,
    }

    fn analyse(path: &Path, red_at: (u32, u32), blue_at: (u32, u32)) -> Analysis {
        let mut input = ffmpeg::format::input(path).expect("open recording");
        let stream = input
            .streams()
            .best(ffmpeg::media::Type::Video)
            .expect("video stream");
        let index = stream.index();
        let time_base = f64::from(stream.time_base());
        let context =
            ffmpeg::codec::context::Context::from_parameters(stream.parameters()).unwrap();
        let mut decoder = context.decoder().video().unwrap();
        let (width, height) = (decoder.width(), decoder.height());
        let mut scaler = ffmpeg::software::scaling::Context::get(
            decoder.format(),
            width,
            height,
            ffmpeg::format::Pixel::RGB24,
            width,
            height,
            ffmpeg::software::scaling::Flags::POINT,
        )
        .unwrap();
        let mut pts = Vec::new();
        let mut distinct = 0;
        let mut red_ok = 0;
        let mut blue_ok = 0;
        let mut last: Option<((u8, u8, u8), (u8, u8, u8))> = None;
        let mut take = |decoder: &mut ffmpeg::decoder::Video| {
            let mut frame = ffmpeg::frame::Video::empty();
            while decoder.receive_frame(&mut frame).is_ok() {
                pts.push(frame.pts().unwrap_or(0) as f64 * time_base);
                let mut rgb = ffmpeg::frame::Video::empty();
                scaler.run(&frame, &mut rgb).unwrap();
                let stride = rgb.stride(0);
                let data = rgb.data(0);
                let at = |(x, y): (u32, u32)| {
                    let i = y as usize * stride + x as usize * 3;
                    (data[i], data[i + 1], data[i + 2])
                };
                let (red, blue) = (at(red_at), at(blue_at));
                if red.0 > 40 && red.0 > red.2.saturating_add(30) {
                    red_ok += 1;
                }
                if blue.2 > 40 && blue.2 > blue.0.saturating_add(30) {
                    blue_ok += 1;
                }
                if last != Some((red, blue)) {
                    distinct += 1;
                }
                last = Some((red, blue));
            }
        };
        for (stream, packet) in input.packets() {
            if stream.index() == index {
                decoder.send_packet(&packet).unwrap();
                take(&mut decoder);
            }
        }
        decoder.send_eof().unwrap();
        take(&mut decoder);
        pts.sort_by(f64::total_cmp);
        let mut gaps: Vec<f64> = pts.windows(2).map(|w| (w[1] - w[0]) * 1000.).collect();
        gaps.sort_by(f64::total_cmp);
        Analysis {
            width,
            height,
            frames: pts.len(),
            seconds: pts.last().unwrap_or(&0.) - pts.first().unwrap_or(&0.),
            distinct,
            red_ok,
            blue_ok,
            median_gap_ms: gaps.get(gaps.len() / 2).copied().unwrap_or(0.),
            worst_gap_ms: gaps.last().copied().unwrap_or(0.),
        }
    }

    pub async fn main() {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        ffmpeg::init().expect("ffmpeg init");
        let layout = layout();
        let anchor_bounds = physical(&layout.anchor);
        let logical = layout.anchor.logical_size().unwrap();
        let scale = anchor_bounds.width as f64 / logical.width();
        let spans = span_layout(
            layout.area,
            Display::list().iter().map(|d| (d.id(), physical(d))),
        )
        .expect("the area must cross a display edge");
        println!(
            "area {:?} across {} displays, anchor scale {scale}",
            layout.area,
            spans.pieces.len(),
        );

        let stop = Arc::new(AtomicBool::new(false));
        let stimulus = std::thread::spawn({
            let stop = stop.clone();
            let area = layout.area;
            move || run_stimulus(area, anchor_bounds, stop)
        });
        tokio::time::sleep(Duration::from_millis(500)).await;

        let temp = tempfile::TempDir::new().unwrap();
        let target = ScreenCaptureTarget::Area {
            screen: layout.anchor.id(),
            bounds: LogicalBounds::new(
                LogicalPosition::new(
                    (layout.area.x - anchor_bounds.x) as f64 / scale,
                    (layout.area.y - anchor_bounds.y) as f64 / scale,
                ),
                LogicalSize::new(
                    layout.area.width as f64 / scale,
                    layout.area.height as f64 / scale,
                ),
            ),
        };
        assert!(
            target.span().is_some(),
            "target must be a cross-display area"
        );
        let handle = instant_recording::Actor::builder(temp.path().join("span.ever"), target)
            .with_system_audio(false)
            .with_max_fps(120)
            .build()
            .await
            .expect("start recording");
        let started = Instant::now();
        tokio::time::sleep(RECORD_FOR).await;
        let completed = handle.stop().await.expect("stop recording");
        let wall = started.elapsed();
        stop.store(true, Ordering::Relaxed);
        stimulus.join().unwrap();

        let mp4 = assemble(&completed.project_path);
        let red_piece = spans
            .pieces
            .iter()
            .find(|piece| piece.display == layout.anchor.id())
            .unwrap();
        let blue_piece = spans
            .pieces
            .iter()
            .find(|piece| piece.display != layout.anchor.id())
            .unwrap();
        let centre = |piece: &frameever_recording::screen_capture::span::SpanPiece<_>| {
            (
                piece.dest_x + piece.source.width / 2,
                piece.dest_y + piece.source.height / 2,
            )
        };
        let analysis = analyse(&mp4, centre(red_piece), centre(blue_piece));
        let refresh: Vec<u32> = spans
            .pieces
            .iter()
            .filter_map(|piece| Display::from_id(&piece.display))
            .map(|display| display.refresh_rate().round() as u32)
            .collect();
        println!(
            "recorded {:?} wall; video {}x{}, {} frames over {:.2}s = {:.1} fps; {} distinct; median gap {:.2} ms, worst {:.2} ms; anchor piece correct in {} frames, neighbour piece in {}; display refresh {:?}",
            wall,
            analysis.width,
            analysis.height,
            analysis.frames,
            analysis.seconds,
            analysis.frames as f64 / analysis.seconds.max(0.001),
            analysis.distinct,
            analysis.median_gap_ms,
            analysis.worst_gap_ms,
            analysis.red_ok,
            analysis.blue_ok,
            refresh,
        );
        assert_eq!(
            (analysis.width, analysis.height),
            (spans.width, spans.height)
        );
        assert!(analysis.red_ok * 10 >= analysis.frames * 9);
        assert!(analysis.blue_ok * 10 >= analysis.frames * 9);
    }
}

#[cfg(windows)]
#[tokio::main]
async fn main() {
    check::main().await;
}
