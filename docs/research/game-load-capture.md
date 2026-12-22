# Recording a game at 60 fps on Windows: what we measured and how OBS does it

Date: 2026-12-13. Machine: RTX 4060 Ti, hardware-accelerated GPU scheduling on, 3440×1440 at 100 Hz plus a 2560×1440 display. Load: Unreal Engine 5 editor running a game in PIE, GPU at 66–97 %. OBS source read at `master` the same day. Builds on [recording-pipeline.md](recording-pipeline.md), whose capture conclusions did not test a GPU-bound game.

## Where the code is now (2026-12-23)

The rest of this page is the state of 2026-12-13, before the smooth engine. The code decides; read it before using a number below.

- A display and an area are captured with DXGI Desktop Duplication, cropped on the GPU, with WGC as the fallback (`create_d3d_capturers` in `crates/recording/src/sources/screen_capture/windows.rs`). This is OBS's default for a display.
- From 1.3.0 to 1.3.2 an area lying inside one window was recorded from that window alone, described as OBS behaviour. OBS has no such switch: its window capture is a source the user picks. Windows above the chosen one were missing from the recording, for example a separate PIE window over the Unreal editor. It was removed; `area_source_tests` guards it. The 17 updates per second that motivated it were measured before the later pipeline fixes, and duplication alone reached 46 and 58 fps under the same kind of load (below). An area recording under a full GPU has not been measured since the removal.
- The encoder ticks on a fixed clock (`FramePacer::on_fixed_clock`). OBS samples the newest picture in the render tick itself. Our capture runs on its own thread, so two frames can land in one tick and none in the next; the clock holds one spare frame instead of dropping it. The owner's log of 2026-12-23 shows 5 to 31 % of frames lost this way (`lost_in_encoder`) with 50 to 60 frames captured per second.

## What the app did

Logs of the test profile, `apps/desktop-gpui/target/testdata/logs/frameever.log.2026-12-13`, 10:17–10:39 UTC. All runs were Instant, area capture (display item plus crop), H.264 through NVENC with D3D11 input.

- `Screen capture frames captured=` grew about 4 per second for seven minutes. The encoder repeated the last frame for the rest (`duplicated_frames=19523` of 21539).
- One run captured 8 frames, then nothing for 26 s. The mux timeline treated the gap as a clock jump (`Master clock hard reset`) and cut it, so the file kept one second.
- The NVENC self-test before the first recording took 67 s under the load (`Hardware H264 encoder self-test finished ... elapsed_ms=67455`). That was the half-minute wait after pressing start.
- `D3D11 frame conversion exceeded` includes the wait for the next frame, so it is not a conversion cost.

## Isolated measurements under the game

With `crates/recording/examples/gpu-load-capture.rs` against the running UE window:

| What ran | Result |
|---|---|
| WGC window item, capture only (`--raw --target window`) | 60.0 fps, no gap over 50 ms |
| WGC display item, capture only (`--raw --target display`) | 1 frame in 10 s |
| Instant, window only, our full pipeline | 2–3 captured frames per second, longest gap 3.3 s |
| Instant, area, our full pipeline | 3 captured frames in 15 s |
| Instant, window only, copy-and-release capture (`8d6b1ac480`) | about 12 captured frames per second |

A second run the same day, with the owner's `AGLS` project in PIE and the GPU at 91–97 %:

| What ran | Result |
|---|---|
| DXGI Desktop Duplication, capture only (`--dda`) | 46 and 58 fps |
| WGC display item, capture only | 40 and 50 fps |
| Instant, area, our full pipeline | 3 captured frames per second |
| Instant, window only, our full pipeline, with the GPU crop | 3 captured frames per second |

So both capture APIs keep delivering under the game; our pipeline is what drops them to 3 fps. The 1-frame display result above was most likely a moment when the game was not drawing on that display.

Causes:

1. **A maximised UE window is wider than its visible part.** UE draws its own frame. Its window rect and extended frame bounds are both (-8,-8)–(3448,1400), so WGC delivers 3456×1408, while the recording size is the part on screen, 3440×1400. Every frame took the CPU scaler (readback plus swscale). Fixed in `03f54a9ca9`: window-only capture crops the visible part on the GPU, as OBS's `get_client_box` does.
2. **Our pipeline starves capture.** Each WGC frame is held until the encoder has used it, and the encoder converts and encodes on the capture device's immediate context. Releasing frames at once (copy-and-release) lifted the window case from 3 to 12 fps, still far from the 40–58 fps the APIs deliver alone.

The copy-and-release capture alone (`8d6b1ac480`, `0215bafc83`, `b1545e3483`) made real recordings worse and was reverted in `325a164937`. It kept the shared device, the VideoProcessor conversion and the arrival-driven output.

## How OBS keeps 60 fps

File references are into `obsproject/obs-studio`.

- **Display capture** picks DXGI Desktop Duplication unless the monitor is on another adapter or the machine is a multi-GPU laptop (`plugins/win-capture/duplicator-monitor-capture.c`, `choose_method`). It polls `AcquireNextFrame(0)` once per render tick, copies into its own texture and calls `ReleaseFrame` at once (`libobs-d3d11/d3d11-duplicator.cpp`).
- **Window capture** uses WGC with a non-free-threaded pool of 2 buffers. `FrameArrived` runs on the graphics thread between ticks. It copies the client box into one persistent texture and lets the frame go (`libobs-winrt/winrt-capture.cpp`). `MinUpdateInterval` is half the frame interval.
- **Game capture** hooks `Present` and copies the back buffer on the game's own device (`plugins/win-capture/graphics-hook`).
- **One fixed clock.** The graphics thread ticks at the output rate. It renders the latest texture of every source, so a source that delivered nothing is repeated. An overrun becomes a repeat count, never a wait (`libobs/obs-video.c`, `video_sleep`, `queue_frame`). Timestamps come from the tick, not from capture.
- **Own shaders for NV12** (`libobs/data/format_conversion.effect`), into a ring of 10 shared NV12 textures with keyed mutexes. If none is free, the last queued frame's repeat count goes up.
- **NVENC on its own D3D11 device** (`plugins/obs-nvenc/nvenc-d3d11.c`). `AcquireSync`, `CopyResource` into an NVENC-registered texture, `ReleaseSync`. Capture never waits for encode.
- **GPU priority** is the same as ours: REALTIME without HAGS, HIGH with HAGS.

## Plan, in order

Each stage is measured in a real game before the next. The owner records with the app.

1. **Window capture crop on the GPU.** Done (`03f54a9ca9`).
2. **Capture writes a ring of 3 shared textures and never waits.** Copy and release inside the callback; a slot the encoder still holds is skipped.
3. **NVENC and the NV12 conversion on their own D3D11 device**, reading the ring through shared handles, so encode work never queues on the capture context.
4. **Fixed-clock output for screen video.** The encoder thread ticks at the recording rate, takes the latest slot or repeats, and stamps from the tick. Repeats start from the first tick, so a quiet start no longer leaves a hole.
5. **NVENC self-test off the start path.** Run it at app start or after the first recording, and drop the size from its cache key.
6. **Display capture through Desktop Duplication** if WGC display capture still lags it after stages 2–4 (46–58 against 40–50 fps above), with WGC kept where OBS keeps it.
