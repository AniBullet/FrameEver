# Recording pipeline research: capture → convert → encode (Windows)

Date: 2026-12-10. Read-only research. Sources were read at obs-studio `dff9b15e63`, FFmpeg `a08586ab61` and ShareX `9a806cad31` (default branches). Every "ours" claim comes from `crates/scap-direct3d`, `crates/enc-ffmpeg/src/video/{d3d11_hw,h264,hevc}.rs` and `crates/recording/src/sources/screen_capture/cadence.rs`.

## 1. OBS Studio (Windows)

- **Capture methods.** Display capture `METHOD_AUTO` uses DXGI duplication unless the monitor is not on OBS's adapter, or the machine is a laptop on battery with two or more adapters. In both of those cases it uses WGC (`choose_method`, [duplicator-monitor-capture.c](https://github.com/obsproject/obs-studio/blob/master/plugins/win-capture/duplicator-monitor-capture.c); DDA wrapper [d3d11-duplicator.cpp](https://github.com/obsproject/obs-studio/blob/master/libobs-d3d11/d3d11-duplicator.cpp)).
  - WGC ([winrt-capture.cpp](https://github.com/obsproject/obs-studio/blob/master/libobs-winrt/winrt-capture.cpp)): frame pool of 2 buffers. Pixel format is `B8G8R8A8`, or `R16G16B16A16_FLOAT` on HDR monitors. `MinUpdateInterval` is set to half the output frame interval, `IsBorderRequired(false)` and `IsCursorCaptureEnabled` follow the user setting. Each frame is `CopyResource`'d into an OBS texture.
  - Game capture ([game-capture.c](https://github.com/obsproject/obs-studio/blob/master/plugins/win-capture/game-capture.c)) injects `graphics-hook` into the game. It shares the backbuffer as a shared texture (`shtex`) and falls back to shared memory (`shmem`, a CPU copy) when shared textures are unavailable or the user turns on compatibility mode.
- **Composition and cursor on the GPU.** Every source is drawn into one render texture on the graphics thread. The DDA cursor is a dynamic BGRA texture drawn with alpha or inverse-colour blending ([cursor-capture.c](https://github.com/obsproject/obs-studio/blob/master/plugins/win-capture/cursor-capture.c) `cursor_draw`). Overlays never force a CPU readback.
- **RGB→NV12.** OBS uses its own HLSL in [format_conversion.effect](https://github.com/obsproject/obs-studio/blob/master/libobs/data/format_conversion.effect), with one pass per plane (`PS_Y`, `PS_UV_Wide`; P010/PQ/HLG variants for HDR), run by `render_convert_texture` in [obs-video.c](https://github.com/obsproject/obs-studio/blob/master/libobs/obs-video.c). Scaling happens before conversion with selectable bilinear, bicubic, lanczos or area shaders (`get_scale_effect`). The colour matrix and range come from [video-matrices.c](https://github.com/obsproject/obs-studio/blob/master/libobs/media-io/video-matrices.c) (601/709/2100, partial or full, clamped to `color_range_min/max`). The result is deterministic on every vendor.
- **Texture encoders.** [obs-video-gpu-encode.c](https://github.com/obsproject/obs-studio/blob/master/libobs/obs-video-gpu-encode.c) allocates `NUM_ENCODE_TEXTURES = 10` shared NV12 (or P010) textures with keyed mutexes ([obs-internal.h](https://github.com/obsproject/obs-studio/blob/master/libobs/obs-internal.h)). `queue_frame` swaps the converted texture into the pool, calls `ReleaseSync(++key)`, and signals a dedicated `gpu_encode_thread`.
  - NVENC ([nvenc-d3d11.c](https://github.com/obsproject/obs-studio/blob/master/plugins/obs-nvenc/nvenc-d3d11.c)) opens its own D3D11 device on adapter 0. It `OpenSharedResource`s the handle, then runs `AcquireSync`, `CopyResource` into an `nvEncRegisterResource`'d texture, and `ReleaseSync`. That is one GPU copy, with no CPU involved.
  - AMF ([texture-amf.cpp](https://github.com/obsproject/obs-studio/blob/master/plugins/obs-ffmpeg/texture-amf.cpp) `amf_encode_tex`) runs the same keyed-mutex copy, then `CreateSurfaceFromDX11Native`. When `SubmitInput` returns `AMF_INPUT_FULL` it retries every 1 ms with a timeout.
  - QSV ([obs-qsv11.c](https://github.com/obsproject/obs-studio/blob/master/plugins/obs-qsv11/obs-qsv11.c)) uses `encode_texture2`.
- **Multi-GPU.** The texture encoders only work on the adapter OBS renders on. NVENC reroutes to `obs_nvenc_*_soft` when the user picks another GPU, when CPU scaling is on, or when NV12/P010 is not active (`nvenc_create_base`, [nvenc.c](https://github.com/obsproject/obs-studio/blob/master/plugins/obs-nvenc/nvenc.c)). The soft encoder copies system-memory frames to the GPU through CUDA ([nvenc-cuda.c](https://github.com/obsproject/obs-studio/blob/master/plugins/obs-nvenc/nvenc-cuda.c)). QSV falls back when OBS is not running on an Intel adapter. AMF refuses to run on a non-AMD adapter.
- **Sessions and errors.** `NV_ENC_ERR_OUT_OF_MEMORY` and `INCOMPATIBLE_CLIENT_KEY` are shown as "TooManySessions". `NO_ENCODE_DEVICE` and `UNSUPPORTED_DEVICE` are shown as "UnsupportedDevice" ([nvenc-helpers.c](https://github.com/obsproject/obs-studio/blob/master/plugins/obs-nvenc/nvenc-helpers.c)). OBS also checks the driver's maximum API version at load. GeForce now allows 12 concurrent sessions ([NVIDIA support matrix](https://developer.nvidia.com/video-encode-decode-support-matrix)).
- **Pacing.** The graphics thread is a fixed clock. `video_sleep` (obs-video.c) sleeps to `t + interval`. If it oversleeps, it counts the missed intervals as `lagged_frames` and passes `vframe_info.count` to the encoders. `queue_frame` then increments the last queued texture's `count` instead of copying it, so a duplicate costs nothing. The output is constant frame rate (CFR), and capture rate is decoupled from encode rate.
- **NVENC defaults** ([nvenc-properties.c](https://github.com/obsproject/obs-studio/blob/master/plugins/obs-nvenc/nvenc-properties.c)): preset `p5`, tune `hq`, multipass `qres`, CBR at 10 Mbps, 2 B-frames, adaptive quantization (AQ) on, lookahead on when the GPU supports it. The UHQ tune forces at least 4 B-frames. The lookahead depth is clamped by the buffer count.

## 2. NVIDIA App / ShadowPlay

- The app is closed source and NVIDIA publishes no pipeline details. NvFBC is "deprecated on Windows 10 and above", with Windows 10 1803 as the last supported build. NVIDIA points developers to the native Windows capture APIs and its DDA sample ([Capture SDK](https://developer.nvidia.com/capture-sdk)).
- NVIDIA's reference sample [nvEncDXGIOutputDuplicationSample](https://github.com/NVIDIA/video-sdk-samples/tree/master/nvEncDXGIOutputDuplicationSample) captures with DDA, converts with an **ID3D11VideoProcessor** BGRA→NV12 blit (`Preproc.cpp`, the same approach as ours), and encodes with NVENC on D3D11. It can also feed **ARGB straight to NVENC** (`NV_ENC_BUFFER_FORMAT_ARGB`), and NVENC then converts internally.
- Advertised capabilities: up to 4K 120 FPS or 8K 60 FPS, AV1 on RTX 40 and later, and 120 FPS on every codec ([NVIDIA app news](https://www.nvidia.com/en-us/geforce/news/nvidia-app-download-and-features/), [AV1 update](https://www.nvidia.com/en-gb/geforce/news/nvidia-app-beta-update-av1-performance-tuning)).
- NVENC guide section 9, "Recommended settings", **Recording/Archiving** row: High Quality or Ultra High Quality tuning, **VBR**, a 4 s VBV buffer, B-frames, **lookahead**, B-frames as reference, a 2 s finite GOP, and AQ. Low-latency tuning is meant for streaming and conferencing ([NVENC programming guide](https://docs.nvidia.com/video-technologies/video-codec-sdk/13.0/nvenc-video-encoder-api-prog-guide/index.html)).
- The same guide covers threading. Submit work from the main thread and call `nvEncLockBitstream` on a secondary thread. For a DXGI-capture application it recommends async mode (`enableEncodeAsync=1`).
- The guide also covers **split-frame encoding** for HEVC and AV1 only. It turns on implicitly on GPUs with two or more NVENCs when the frame height is at least 2112 for HEVC or 2048 for AV1, at presets P1–P2 with HQ tuning or P1–P4 with LL/ULL tuning.

## 3. FFmpeg: ddagrab / gfxcapture → scale_d3d11 → hardware encoders

- [`ddagrab`](https://github.com/FFmpeg/FFmpeg/blob/master/libavfilter/vsrc_ddagrab.c) always outputs D3D11 frames. It uses `DuplicateOutput1` for 8, 10 or 16-bit formats and falls back to `DuplicateOutput`.
  - It draws the hardware cursor **on the GPU** with its own vertex and pixel shaders (`draw_mouse_pointer`).
  - The frame pool holds 8 frames plus `extra_hw_frames`, with `D3D11_BIND_RENDER_TARGET`.
  - Pacing: it sleeps to a target time and, with `dup_frames=1`, re-sends `last_frame` when DDA times out, which gives near-CFR output ([docs](https://ffmpeg.org/ffmpeg-filters.html#ddagrab)).
- [`gfxcapture`](https://ffmpeg.org/ffmpeg-filters.html#gfxcapture) is the WGC source. It "does NOT hold a stable FPS", so the docs say to add an `fps` filter.
- [`scale_d3d11`](https://github.com/FFmpeg/FFmpeg/blob/master/libavfilter/vf_scale_d3d11.c) uses ID3D11VideoProcessor to produce NV12 or P010. It sets **no colour space**, so the driver defaults apply. We set BT.709 studio explicitly (`d3d11_hw.rs`), which is better.
- [`AVD3D11VADeviceContext`](https://github.com/FFmpeg/FFmpeg/blob/master/libavutil/hwcontext_d3d11va.h) has `lock`/`unlock`/`lock_ctx` callbacks. They protect the immediate context during FFmpeg's own use and must be recursive. Code that touches the same context outside FFmpeg must take the same lock, or turn on `ID3D10Multithread`. The frames context's `BindFlags`/`MiscFlags` decide which consumers can use the textures.
- [`nvenc.c`](https://github.com/FFmpeg/FFmpeg/blob/master/libavcodec/nvenc.c) registers each incoming D3D11 texture and subresource index once (`nvenc_register_frame`, up to `MAX_REGISTERED_FRAMES=64`), then maps it per frame. This is zero-copy.
- [`amfenc.c`](https://github.com/FFmpeg/FFmpeg/blob/master/libavcodec/amfenc.c) accepts `AV_PIX_FMT_D3D11` directly. It derives an AMF device from the frames' D3D11 device (`InitDX11`) and wraps each slice with `CreateSurfaceFromDX11Native`, tagging it with `AMFTextureArrayIndexGUID`. It holds a reference to each frame until the encoder releases it, so the pool must cover `hwsurfaces_in_queue_max`.

## 4. ShareX and others

- ShareX ([ScreenRecordingOptions.cs](https://github.com/ShareX/ShareX/blob/develop/ShareX.ScreenCaptureLib/ScreenRecording/ScreenRecordingOptions.cs)) runs FFmpeg as a child process with one of three sources: `gdigrab` (GDI, CPU), dshow `screen-capture-recorder`, or `ddagrab`.
  - With ddagrab it keeps D3D11 frames only for `h264_nvenc`/`hevc_nvenc`. For AMF, QSV and software encoders it inserts `hwdownload,format=bgra`, which is a CPU readback, the same limitation as ours.
- Captura is effectively dormant. ScreenToGif targets GIF. Neither is a better reference than OBS.

## 5. AMD AMF and Intel QSV zero-copy through FFmpeg

- **AMF:** pass our `AV_PIX_FMT_D3D11` frames context (sw_format NV12) as `hw_frames_ctx` to `h264_amf`, `hevc_amf` or `av1_amf`. The D3D11 device must be on the AMD adapter.
  - Make the pool larger than AMF's input queue, because AMF holds frames.
  - AMF can also take RGBA input and convert itself, with `AMF_VIDEO_ENCODER_INPUT_COLOR_PROFILE` and `OUTPUT_*` set ([AMF encode API, table 5](https://github.com/GPUOpen-LibrariesAndSDKs/AMF/blob/master/amf/doc/AMF_Video_Encode_API.md)).
  - QVBR, HQVBR and HQCBR need PreAnalysis.
- **QSV:** `*_qsv` encoders only accept `AV_PIX_FMT_QSV`, so derive the QSV device from the D3D11 device and `av_hwframe_map` or `hwmap=derive_device=qsv` the frames.
  - The textures need QSV-compatible bind flags: `D3D11_BIND_RENDER_TARGET` for VPP-style input, `DECODER|VIDEO_ENCODER` for internal frames, and `D3D11_RESOURCE_MISC_SHARED` when shared ([hwcontext_qsv.c](https://github.com/FFmpeg/FFmpeg/blob/master/libavutil/hwcontext_qsv.c) `qsv_get_d3d11va_bind_flags`).
  - Dual-GPU Intel setups ("Dual GFX") require the D3D11 path ([qsvenc.c](https://github.com/FFmpeg/FFmpeg/blob/master/libavcodec/qsvenc.c)).
- **Caveat:** zero-copy needs capture, conversion and encode on one adapter. On a hybrid laptop, create the D3D11 device on the encoder's adapter and let WGC/DWM do the cross-adapter copy into that device's frame pool. OBS makes the same choice by preferring WGC on multi-adapter laptops.

## 6. HEVC and AV1 for 4K

- **H.264** is the most compatible choice and the fastest for our editor to decode, but 4K60 needs very high bitrates. NVENC split-frame encoding does not apply to H.264.
- **HEVC** gives roughly the same quality at a much lower bitrate. It is available on NVENC since Maxwell gen 2, on AMF and on QSV. On dual-NVENC GPUs (RTX 4070 Ti and up, 5080, 5090) 4K turns on split-frame encoding, which raises throughput at a small quality cost. HEVC also supports 10-bit for HDR. It is the best default for 4K.
- **AV1** is best per bit. It needs RTX 40/50 ([support matrix](https://developer.nvidia.com/video-encode-decode-support-matrix)), Radeon RX 7000 or later (AMF AV1 API), or Intel Arc / Xe-LPG. Choose it when the GPU supports it and file size matters. Editor scrubbing then depends on hardware AV1 decode.

## Comparison

| Dimension | OBS | NVIDIA App | FFmpeg ddagrab | Ours |
|---|---|---|---|---|
| Capture API | DDA by default, WGC on hybrid laptops or other-adapter monitors, game hook (shtex/shmem) | Undisclosed. NvFBC deprecated on Win10+; sample uses DDA | DDA (`ddagrab`); WGC (`gfxcapture`) | WGC, free-threaded pool of 2–4 |
| GPU colour conversion | Own HLSL per plane; 601/709/2100, range clamp; shader scalers | Sample: VideoProcessor, or ARGB straight to NVENC | `scale_d3d11` VideoProcessor, colour space left at driver default | VideoProcessor RGBA→NV12 plus scale, BT.709 studio set explicitly |
| Encoder feeding | Shared NV12 pool of 10, keyed mutex, one GPU copy into the encoder's own device | NVENC D3D11 | Zero-copy registration (nvenc); AMF wraps D3D11 | Zero-copy D3D11 frames into nvenc only |
| Overlays/cursor | All on GPU | Game/desktop only | Cursor shader on GPU | CPU-drawn, so overlays force a readback |
| Multi-GPU | Auto-WGC; reroute to CUDA-copy "soft" encoder | n/a | Single device | Not handled explicitly |
| Vendor coverage | NVENC, AMF, QSV texture paths | NVIDIA only | nvenc/amf zero-copy, qsv by derive | Zero-copy NVIDIA only; AMD/Intel read back to CPU |
| Pacing | Fixed clock, CFR, duplicates cost nothing | n/a | Sleep to target time, `dup_frames` | Frame-arrival driven, cadence gate (VFR) |
| Errors/fallback | Reroute to non-texture variant; TooManySessions/driver messages | n/a | Error codes only | CPU swscale fallback |
| NVENC settings | p5, hq, qres, CBR, bf 2, AQ, lookahead | Guide: HQ, VBR, lookahead, B-ref, 2 s GOP | User-set | **p4, tune ll, VBR**, spatial/temporal AQ |

## Top gaps, ranked by impact on smoothness and quality

1. **CPU overlays force a full-frame readback.** A 4K BGRA frame is about 33 MB, so readback plus swscale at 60 fps moves about 2 GB/s and stalls the GPU queue.
   - Reference: OBS draws the cursor and every source as textured quads before conversion ([cursor-capture.c](https://github.com/obsproject/obs-studio/blob/master/plugins/win-capture/cursor-capture.c), [obs-video.c](https://github.com/obsproject/obs-studio/blob/master/libobs/obs-video.c)). ddagrab draws the cursor with a pixel shader (`draw_mouse_pointer`).
   - Technique: rasterise overlay sprites on the CPU only when they change, copy them to the GPU as small textures, and alpha-blend them into the BGRA frame on our D3D11 device before the VideoProcessor blit.
2. **AMD and Intel always take the CPU path.**
   - Reference: OBS has texture paths for all three vendors ([texture-amf.cpp](https://github.com/obsproject/obs-studio/blob/master/plugins/obs-ffmpeg/texture-amf.cpp), [obs-qsv11.c](https://github.com/obsproject/obs-studio/blob/master/plugins/obs-qsv11/obs-qsv11.c)). FFmpeg accepts D3D11 frames for AMF directly ([amfenc.c](https://github.com/FFmpeg/FFmpeg/blob/master/libavcodec/amfenc.c)) and for QSV through a derived device ([hwcontext_qsv.c](https://github.com/FFmpeg/FFmpeg/blob/master/libavutil/hwcontext_qsv.c)).
   - Technique: reuse our existing D3D11 frames context. For AMF, give the pool headroom for its input queue. For QSV, set bind flags QSV can use and map the frames.
3. **Recording uses the low-latency tune.** `tune ll` is meant for streaming. For files, the guide recommends HQ tuning, VBR, lookahead, B-frames as reference, a 2 s GOP and AQ.
   - Reference: [NVENC guide §9](https://docs.nvidia.com/video-technologies/video-codec-sdk/13.0/nvenc-video-encoder-api-prog-guide/index.html); OBS defaults p5/hq/qres/bf 2 ([nvenc-properties.c](https://github.com/obsproject/obs-studio/blob/master/plugins/obs-nvenc/nvenc-properties.c)).
   - Technique: `tune hq`, `rc vbr`, `bf 2`, `b_ref_mode middle`, `rc-lookahead 8–16` with `-delay`/surface headroom, and `g = 2 s`. Measure encode time per frame at 4K60 before shipping it.
4. **H.264 is the only option at 4K.** Split-frame encoding only applies to HEVC and AV1.
   - Reference: NVENC guide, split-frame encoding; [support matrix](https://developer.nvidia.com/video-encode-decode-support-matrix).
   - Technique: default to HEVC at 1440p and above, use AV1 where the GPU supports it, and keep H.264 for compatibility.
5. **Hybrid GPUs are not handled.** If the D3D11 device sits on the iGPU, NVENC cannot see the frames, and if it sits on the dGPU, capture of a monitor driven by the iGPU must cross adapters.
   - Reference: OBS `choose_method` prefers WGC on multi-adapter laptops, and NVENC reroutes to a CUDA copy when adapters differ ([duplicator-monitor-capture.c](https://github.com/obsproject/obs-studio/blob/master/plugins/win-capture/duplicator-monitor-capture.c), [nvenc.c](https://github.com/obsproject/obs-studio/blob/master/plugins/obs-nvenc/nvenc.c)).
   - Technique: pick the encoder's adapter (by LUID) for our D3D11 device and WGC pool. If that fails, copy frames with CUDA (`h264_nvenc` with a CUDA frames context) rather than using swscale.
6. **VFR output from frame arrival.** Static periods produce no frames, and timing jitter goes straight into the file. That is correct for the editor, but less even than a fixed clock.
   - Reference: OBS's CFR clock with free duplicates (`video_sleep`/`queue_frame`, [obs-video.c](https://github.com/obsproject/obs-studio/blob/master/libobs/obs-video.c)), and ddagrab's `dup_frames`.
   - Technique: optionally snap timestamps to a fixed grid and re-send the last NV12 texture. NVENC encodes a repeated frame as a near-empty P-frame.
7. **No mapping of session or driver errors.**
   - Reference: OBS maps `OUT_OF_MEMORY`/`INCOMPATIBLE_CLIENT_KEY` to "too many sessions" and checks `NvEncodeAPIGetMaxSupportedVersion` ([nvenc-helpers.c](https://github.com/obsproject/obs-studio/blob/master/plugins/obs-nvenc/nvenc-helpers.c)).
   - Technique: surface these errors as specific messages, then fall back to the CUDA-copy path before falling back to the CPU encoder.

Not a gap: our `MinUpdateInterval` use, a pool of 10 (OBS also uses 10), `SetMultithreadProtected` on the capture device, and the explicit BT.709 studio output colour space all match or beat the references. VideoProcessor scaling quality depends on the driver. If downscaling 4K→1080p looks soft, OBS's bicubic and lanczos shaders are the alternative.
