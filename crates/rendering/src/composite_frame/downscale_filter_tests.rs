use super::{
    CompositeUniformsBuffer, CompositeVideoFramePipeline, CompositeVideoFrameUniforms,
    editor_plain_pipeline_enabled, plain_pipeline_enabled,
};

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: CompositeVideoFramePipeline,
    plain_enabled: bool,
    adapter: wgpu::AdapterInfo,
}

fn gpu() -> Option<Gpu> {
    let instance = crate::create_wgpu_instance_sync();
    let Ok(adapter) =
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
    else {
        eprintln!("no GPU adapter available, skipping downscale filter tests");
        return None;
    };
    eprintln!("Downscale filter adapter: {:?}", adapter.get_info());
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .expect("create downscale filter test device");
    let info = adapter.get_info();
    let pipeline = CompositeVideoFramePipeline::new_for_export(&device, &info, true);
    Some(Gpu {
        device,
        queue,
        pipeline,
        plain_enabled: plain_pipeline_enabled(&info),
        adapter: info,
    })
}

struct Source {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl Source {
    fn from_fn(width: u32, height: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> Self {
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            for x in 0..width {
                rgba.extend_from_slice(&f(x, y));
            }
        }
        Self {
            width,
            height,
            rgba,
        }
    }
}

struct Draw {
    output: [u32; 2],
    crop: [f32; 4],
    target: [f32; 4],
    preserve_alpha: bool,
    motion_blur: [f32; 2],
    detail: bool,
    adjust: fn(&mut CompositeVideoFrameUniforms),
}

struct Prepared {
    bind_group: wgpu::BindGroup,
    output: wgpu::Texture,
}

fn uniforms_for(source: &Source, draw: &Draw) -> CompositeVideoFrameUniforms {
    let [width, height] = draw.output;
    let target_size = [
        draw.target[2] - draw.target[0],
        draw.target[3] - draw.target[1],
    ];
    let mut uniforms = CompositeVideoFrameUniforms {
        output_size: [width as f32, height as f32],
        frame_size: [source.width as f32, source.height as f32],
        crop_bounds: draw.crop,
        target_bounds: draw.target,
        target_size,
        rounding_px: 0.0,
        corner_radii: [0.0; 4],
        preserve_source_alpha: if draw.preserve_alpha { 1.0 } else { 0.0 },
        motion_blur_vector: draw.motion_blur,
        motion_blur_params: if draw.motion_blur == [0.0; 2] {
            [0.0; 4]
        } else {
            [1.0, 1.0, 0.0, 0.0]
        },
        enhance_params: [0.0, if draw.detail { 1.0 } else { 0.0 }, 0.0, 0.0],
        ..Default::default()
    };
    (draw.adjust)(&mut uniforms);
    uniforms
}

fn prepare(gpu: &Gpu, source: &Source, draw: &Draw) -> Prepared {
    let uniforms_buffer = uniforms_for(source, draw).to_buffer(&gpu.device);
    prepare_from_buffer(gpu, source, draw, &uniforms_buffer)
}

fn prepare_from_buffer(
    gpu: &Gpu,
    source: &Source,
    draw: &Draw,
    uniforms_buffer: &wgpu::Buffer,
) -> Prepared {
    let Gpu {
        device,
        queue,
        pipeline,
        ..
    } = gpu;
    let frame = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: source.width,
            height: source.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &frame,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &source.rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(source.width * 4),
            rows_per_image: Some(source.height),
        },
        frame.size(),
    );
    let [width, height] = draw.output;
    let frame_view = frame.create_view(&Default::default());
    let bind_group = pipeline.bind_group(device, uniforms_buffer, &frame_view);
    let output = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    Prepared { bind_group, output }
}

fn draw_into(
    prepared: &Prepared,
    render_pipeline: &wgpu::RenderPipeline,
    encoder: &mut wgpu::CommandEncoder,
) {
    let view = prepared.output.create_view(&Default::default());
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: None,
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_pipeline(render_pipeline);
    pass.set_bind_group(0, &prepared.bind_group, &[]);
    pass.draw(0..3, 0..1);
}

fn read_back(gpu: &Gpu, output: &wgpu::Texture, mut encoder: wgpu::CommandEncoder) -> Vec<u8> {
    let (width, height) = (output.width(), output.height());
    let padded_row = (width * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
        * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (padded_row * height) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: output,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_row),
                rows_per_image: Some(height),
            },
        },
        output.size(),
    );
    gpu.queue.submit([encoder.finish()]);
    readback.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("wait for downscale readback");
    let mapped = readback
        .slice(..)
        .get_mapped_range()
        .expect("map downscale readback");
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for row in 0..height {
        let start = (row * padded_row) as usize;
        pixels.extend_from_slice(&mapped[start..start + (width * 4) as usize]);
    }
    pixels
}

fn render(gpu: &Gpu, source: &Source, draw: &Draw) -> Vec<u8> {
    render_with(gpu, source, draw, gpu.pipeline.render_pipeline())
}

fn render_with(
    gpu: &Gpu,
    source: &Source,
    draw: &Draw,
    render_pipeline: &wgpu::RenderPipeline,
) -> Vec<u8> {
    let prepared = prepare(gpu, source, draw);
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    draw_into(&prepared, render_pipeline, &mut encoder);
    read_back(gpu, &prepared.output, encoder)
}

fn render_from_buffer(
    gpu: &Gpu,
    source: &Source,
    draw: &Draw,
    render_pipeline: &wgpu::RenderPipeline,
    uniforms_buffer: &wgpu::Buffer,
) -> Vec<u8> {
    let prepared = prepare_from_buffer(gpu, source, draw, uniforms_buffer);
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    draw_into(&prepared, render_pipeline, &mut encoder);
    read_back(gpu, &prepared.output, encoder)
}

fn full_frame_draw(source: &Source, output: [u32; 2]) -> Draw {
    Draw {
        output,
        crop: [0.0, 0.0, source.width as f32, source.height as f32],
        target: [0.0, 0.0, output[0] as f32, output[1] as f32],
        preserve_alpha: false,
        motion_blur: [0.0; 2],
        detail: false,
        adjust: |_| {},
    }
}

fn luma_spread(pixels: &[u8], width: u32, inset: u32) -> (f64, f64) {
    let height = pixels.len() as u32 / 4 / width;
    let mut values = Vec::new();
    for y in inset..height - inset {
        for x in inset..width - inset {
            values.push(pixels[((y * width + x) * 4 + 1) as usize] as f64);
        }
    }
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    let variance = values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / values.len() as f64;
    (mean, variance.sqrt())
}

#[test]
fn one_to_one_draw_returns_the_source() {
    let Some(gpu) = gpu() else { return };
    let source = Source::from_fn(96, 64, |x, y| {
        let v = ((x * 37 + y * 91 + (x * y) % 13 * 17) % 256) as u8;
        [v, v.wrapping_mul(3), 255 - v, 255]
    });
    let pixels = render(&gpu, &source, &full_frame_draw(&source, [96, 64]));
    for y in 3..61 {
        for x in 3..93 {
            let at = ((y * 96 + x) * 4) as usize;
            assert_eq!(pixels[at..at + 4], source.rgba[at..at + 4], "pixel {x},{y}");
        }
    }
}

#[test]
fn shrunk_one_pixel_stripes_average_instead_of_beating() {
    let Some(gpu) = gpu() else { return };
    let source = Source::from_fn(192, 96, |x, _| {
        let v = if x % 2 == 0 { 0 } else { 255 };
        [v, v, v, 255]
    });
    let output = [128, 64];
    for preserve_alpha in [false, true] {
        let draw = Draw {
            preserve_alpha,
            ..full_frame_draw(&source, output)
        };
        let pixels = render(&gpu, &source, &draw);
        let (mean, spread) = luma_spread(&pixels, output[0], 3);
        assert!(
            (mean - 127.5).abs() < 4.0,
            "preserve_alpha {preserve_alpha}: mean {mean:.1}"
        );
        assert!(
            spread < 45.0,
            "preserve_alpha {preserve_alpha}: spread {spread:.1}"
        );
    }
}

#[test]
fn shrunk_cutout_edges_keep_their_colour() {
    let Some(gpu) = gpu() else { return };
    let source = Source::from_fn(192, 96, |x, y| {
        if (40..150).contains(&x) && (20..76).contains(&y) {
            [255, 255, 255, 255]
        } else {
            [0, 0, 0, 0]
        }
    });
    let draw = Draw {
        preserve_alpha: true,
        ..full_frame_draw(&source, [64, 32])
    };
    let pixels = render(&gpu, &source, &draw);
    let mut edge_pixels = 0;
    for (index, pixel) in pixels.chunks_exact(4).enumerate() {
        let (x, y) = (index as u32 % 64, index as u32 / 64);
        let (cx, cy) = (3 * x + 1, 3 * y + 1);
        if !((40..150).contains(&cx) && (20..76).contains(&cy)) {
            continue;
        }
        let alpha = pixel[3] as i32;
        for channel in &pixel[..3] {
            assert!(
                (*channel as i32 - alpha).abs() <= 2,
                "pixel {x},{y} is {pixel:?}"
            );
        }
        if alpha < 255 {
            edge_pixels += 1;
        }
    }
    assert!(
        edge_pixels > 0,
        "the shrunk edge should be partly transparent"
    );
}

#[test]
fn heavily_shrunk_stripes_stay_flat() {
    let Some(gpu) = gpu() else { return };
    let source = Source::from_fn(330, 99, |x, _| {
        let v = if x % 2 == 0 { 0 } else { 255 };
        [v, v, v, 255]
    });
    let output = [100, 30];
    let pixels = render(&gpu, &source, &full_frame_draw(&source, output));
    let (mean, spread) = luma_spread(&pixels, output[0], 4);
    assert!((mean - 127.5).abs() < 4.0, "mean {mean:.1}");
    assert!(spread < 25.0, "spread {spread:.1}");
}

#[test]
fn motion_blur_keeps_the_shrink_filter() {
    let Some(gpu) = gpu() else { return };
    let source = Source::from_fn(330, 99, |_, y| {
        let v = if y % 2 == 0 { 0 } else { 255 };
        [v, v, v, 255]
    });
    let output = [100, 30];
    let still = render(&gpu, &source, &full_frame_draw(&source, output));
    let moving = render(
        &gpu,
        &source,
        &Draw {
            motion_blur: [0.02, 0.0],
            ..full_frame_draw(&source, output)
        },
    );
    let (_, still_spread) = luma_spread(&still, output[0], 4);
    let (mean, moving_spread) = luma_spread(&moving, output[0], 4);
    assert!((mean - 127.5).abs() < 4.0, "mean {mean:.1}");
    assert!(
        moving_spread < 25.0,
        "still {still_spread:.1}, moving {moving_spread:.1}"
    );
}

#[test]
#[ignore]
fn benchmark_shrunk_layer_draw() {
    let Some(gpu) = gpu() else { return };
    let cases = [
        ("1080p shown 1:1", [1920, 1080], [1920, 1080], [0.0; 2]),
        (
            "1440p in 1080p (1.33x)",
            [2560, 1440],
            [1920, 1080],
            [0.0; 2],
        ),
        ("4K in 1080p (2x)", [3840, 2160], [1920, 1080], [0.0; 2]),
        ("4K in 720p (3x)", [3840, 2160], [1280, 720], [0.0; 2]),
        (
            "4K in 720p (3x), motion blur",
            [3840, 2160],
            [1280, 720],
            [0.02, 0.0],
        ),
    ];
    const DRAWS_PER_SUBMIT: u32 = 50;
    const ROUNDS: usize = 9;
    for (name, [source_width, source_height], output, motion_blur) in cases {
        let source = Source::from_fn(source_width, source_height, |x, y| {
            let v = ((x * 37 + y * 91) % 256) as u8;
            [v, v.wrapping_mul(3), 255 - v, 255]
        });
        let prepared = prepare(
            &gpu,
            &source,
            &Draw {
                motion_blur,
                ..full_frame_draw(&source, output)
            },
        );
        let mut per_draw_ms = (0..=ROUNDS)
            .map(|_| {
                let started = std::time::Instant::now();
                let mut encoder = gpu.device.create_command_encoder(&Default::default());
                for _ in 0..DRAWS_PER_SUBMIT {
                    draw_into(&prepared, gpu.pipeline.render_pipeline(), &mut encoder);
                }
                read_back(&gpu, &prepared.output, encoder);
                started.elapsed().as_secs_f64() * 1000.0 / DRAWS_PER_SUBMIT as f64
            })
            .skip(1)
            .collect::<Vec<_>>();
        per_draw_ms.sort_by(f64::total_cmp);
        eprintln!(
            "{name}: median {:.3} ms per draw, min {:.3}",
            per_draw_ms[ROUNDS / 2],
            per_draw_ms[0]
        );
    }
}

fn text_like(width: u32, height: u32) -> Source {
    Source::from_fn(width, height, |x, y| {
        let ink = (x / 3 + y / 5) % 4 == 0 || (x * 7 + y * 3) % 11 < 2;
        let v = if ink { 30 } else { 230 };
        [v, v, v, 255]
    })
}

#[test]
fn detail_filter_leaves_large_shrinks_and_their_blur_alone() {
    let Some(gpu) = gpu() else { return };
    let source = text_like(330, 99);
    let output = [100, 30];
    for blur in [0.0, 0.002, 0.005, 0.01, 0.02] {
        let draw = |detail| Draw {
            motion_blur: [blur, 0.0],
            detail,
            ..full_frame_draw(&source, output)
        };
        assert_eq!(
            render(&gpu, &source, &draw(false)),
            render(&gpu, &source, &draw(true)),
            "blur {blur}"
        );
    }
}

#[test]
fn detail_filter_fades_in_from_full_size() {
    let Some(gpu) = gpu() else { return };
    let source = text_like(420, 210);
    let change = |ratio: f32| {
        let output = [(420.0 / ratio).ceil() as u32, (210.0 / ratio).ceil() as u32];
        let draw = |detail| Draw {
            target: [0.0, 0.0, 420.0 / ratio, 210.0 / ratio],
            detail,
            ..full_frame_draw(&source, output)
        };
        let off = render(&gpu, &source, &draw(false));
        let on = render(&gpu, &source, &draw(true));
        let total: u64 = off
            .iter()
            .zip(&on)
            .map(|(a, b)| a.abs_diff(*b) as u64)
            .sum();
        total as f64 / off.len() as f64
    };
    assert_eq!(change(1.0), 0.0);
    let steps = [1.005, 1.02, 1.04, 1.06].map(change);
    assert!(
        steps.windows(2).all(|pair| pair[0] <= pair[1]),
        "change should grow towards full strength: {steps:?}"
    );
    assert!(
        steps[0] * 4.0 < steps[3],
        "a near-1:1 shrink should barely change: {steps:?}"
    );
}

#[test]
fn detail_filter_keeps_sharpness_when_motion_stops() {
    let Some(gpu) = gpu() else { return };
    let source = text_like(500, 250);
    let output = [200, 100];
    let worst = |detail| {
        let draw = |blur| Draw {
            motion_blur: [blur, 0.0],
            detail,
            ..full_frame_draw(&source, output)
        };
        let still = render(&gpu, &source, &draw(0.0));
        let settling = render(&gpu, &source, &draw(0.0001));
        still
            .iter()
            .zip(&settling)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap_or(0)
    };
    let (plain, detail) = (worst(false), worst(true));
    assert!(
        detail <= plain + 1,
        "largest difference {detail} levels with the filter, {plain} without"
    );
}

fn shrunk_draw(source: &Source, ratio: f32) -> Draw {
    let output = [
        (source.width as f32 / ratio).ceil() as u32,
        (source.height as f32 / ratio).ceil() as u32,
    ];
    Draw {
        target: [
            0.0,
            0.0,
            source.width as f32 / ratio,
            source.height as f32 / ratio,
        ],
        ..full_frame_draw(source, output)
    }
}

const SOFTWARE_BORDER_BAND_PX: f32 = 3.0;

fn assert_nearly_identical(plain: &[u8], full: &[u8], case: &str) {
    let mut differing = 0;
    for (plain_pixel, full_pixel) in plain.chunks_exact(4).zip(full.chunks_exact(4)) {
        let largest = plain_pixel
            .iter()
            .zip(full_pixel)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap_or(0);
        assert!(largest <= 1, "{case}: a pixel {largest} levels apart");
        differing += usize::from(largest > 0);
    }
    assert!(
        differing * 2000 <= plain.len() / 4,
        "{case}: {differing} pixels one level apart"
    );
}

fn card_edge_distance(uniforms: &CompositeVideoFrameUniforms, x: u32, y: u32) -> f32 {
    let [left, top, right, bottom] = uniforms.target_bounds;
    let p = [
        x as f32 + 0.5 - (left + right) * 0.5,
        y as f32 + 0.5 - (top + bottom) * 0.5,
    ];
    let corner = match (p[0] < 0.0, p[1] < 0.0) {
        (true, true) => 0,
        (false, true) => 1,
        (true, false) => 2,
        (false, false) => 3,
    };
    let radius = uniforms.rounding_px * uniforms.corner_radii[corner];
    let q = [
        p[0].abs() - (right - left) * 0.5 + radius,
        p[1].abs() - (bottom - top) * 0.5 + radius,
    ];
    let (outside_x, outside_y) = (q[0].max(0.0), q[1].max(0.0));
    let outside = if uniforms.rounding_type < 0.5 {
        outside_x.hypot(outside_y)
    } else {
        (outside_x.powi(4) + outside_y.powi(4)).powf(0.25)
    };
    outside + q[0].max(q[1]).min(0.0) - radius
}

#[test]
fn plain_pipeline_draws_the_same_pixels_when_no_layer_filter_applies() {
    let Some(gpu) = gpu() else { return };
    let software_renderer = cfg!(windows) && crate::is_software_wgpu_adapter(&gpu.adapter);
    let opaque = text_like(440, 220);
    let cutout = Source::from_fn(440, 220, |x, y| {
        let (dx, dy) = (x as f32 - 220.0, y as f32 - 110.0);
        if dx * dx / 160.0f32.powi(2) + dy * dy / 90.0f32.powi(2) < 1.0 {
            let v = if (x / 3 + y / 5) % 4 == 0 { 40 } else { 220 };
            [v, v, v, 255]
        } else {
            [255, 0, (x % 256) as u8, 0]
        }
    });
    let styled: fn(&mut CompositeVideoFrameUniforms) = |uniforms| {
        uniforms.target_bounds = [
            6.0,
            5.0,
            uniforms.target_bounds[2] - 6.0,
            uniforms.target_bounds[3] - 5.0,
        ];
        uniforms.target_size = [
            uniforms.target_bounds[2] - uniforms.target_bounds[0],
            uniforms.target_bounds[3] - uniforms.target_bounds[1],
        ];
        uniforms.rounding_px = 9.0;
        uniforms.corner_radii = [1.0; 4];
        uniforms.shadow = 40.0;
        uniforms.shadow_size = 30.0;
        uniforms.shadow_opacity = 60.0;
        uniforms.shadow_blur = 50.0;
        uniforms.border_enabled = 1.0;
        uniforms.border_width = 2.0;
        uniforms.border_color = [0.2, 0.4, 0.9, 1.0];
        uniforms.mirror_x = 1.0;
    };
    let zoom_blur: fn(&mut CompositeVideoFrameUniforms) = |uniforms| {
        uniforms.motion_blur_params = [2.0, 1.0, 0.08, 0.0];
        uniforms.motion_blur_zoom_center = [0.3, 0.6];
    };
    let graded: fn(&mut CompositeVideoFrameUniforms) = |uniforms| {
        uniforms.color_adjust_a = [0.3, 0.2, -0.3, 0.4];
        uniforms.color_adjust_b = [0.1, 0.3, 0.5, 0.6];
        uniforms.grain_params = [0.4, 17.0, 1.0, 0.0];
    };
    let vignette: fn(&mut CompositeVideoFrameUniforms) = |uniforms| {
        uniforms.color_adjust_a = [-0.2, -0.1, 0.25, -0.3];
        uniforms.color_adjust_b = [-0.2, 0.0, -0.4, 0.8];
        uniforms.grain_params = [0.0, 3.0, 1.0, 1.0];
    };
    let camera_like: fn(&mut CompositeVideoFrameUniforms) = |uniforms| {
        let [width, height] = uniforms.output_size;
        uniforms.target_bounds = [width * 0.35, height * 0.25, width * 0.95, height * 0.9];
        uniforms.crop_bounds = [
            uniforms.frame_size[0] * 0.05,
            uniforms.frame_size[1] * 0.05,
            uniforms.frame_size[0] * 0.95,
            uniforms.frame_size[1] * 0.95,
        ];
        uniforms.target_size = [width * 0.6, height * 0.65];
        uniforms.rounding_px = height * 0.25;
        uniforms.rounding_type = 1.0;
        uniforms.corner_radii = [0.0, 0.0, 1.0, 1.0];
        uniforms.opacity = 0.8;
        uniforms.shadow = 60.0;
        uniforms.shadow_size = 33.0;
        uniforms.shadow_opacity = 44.0;
        uniforms.shadow_blur = 10.0;
    };
    let mut checked = 0;
    for (source, ratio) in [
        0.45, 0.8, 1.0, 1.03, 1.5, 2.0, 2.17, 2.18, 2.2, 2.21, 2.5, 3.3,
    ]
    .into_iter()
    .flat_map(|ratio| [(&opaque, ratio), (&cutout, ratio)])
    {
        for preserve_alpha in [false, true] {
            for motion_blur in [[0.0; 2], [0.004, 0.0], [0.03, 0.01]] {
                for (kind, adjust) in [
                    ("plain", (|_| {}) as fn(&mut CompositeVideoFrameUniforms)),
                    ("styled", styled),
                    ("zoom blur", zoom_blur),
                    ("graded", graded),
                    ("vignette", vignette),
                    ("camera", camera_like),
                ] {
                    let draw = Draw {
                        preserve_alpha,
                        motion_blur,
                        adjust,
                        ..shrunk_draw(source, ratio)
                    };
                    let uniforms = uniforms_for(source, &draw);
                    let chosen = gpu.pipeline.pipeline_for(&uniforms);
                    let shrink = ((uniforms.crop_bounds[2] - uniforms.crop_bounds[0])
                        / uniforms.target_size[0])
                        .max(
                            (uniforms.crop_bounds[3] - uniforms.crop_bounds[1])
                                / uniforms.target_size[1],
                        );
                    let zoom_blur = uniforms.motion_blur_params[0] > 1.5;
                    let filtered =
                        !gpu.plain_enabled || zoom_blur || (shrink > 2.19 && !preserve_alpha);
                    assert_eq!(
                        std::ptr::eq(chosen, gpu.pipeline.render_pipeline()),
                        filtered,
                        "{kind} ratio {ratio} preserve_alpha {preserve_alpha}"
                    );
                    if filtered {
                        continue;
                    }
                    let case = format!(
                        "{kind} ratio {ratio} preserve_alpha {preserve_alpha} blur {motion_blur:?}"
                    );
                    let plain = render_with(&gpu, source, &draw, chosen);
                    let full = render(&gpu, source, &draw);
                    if software_renderer && motion_blur != [0.0; 2] && uniforms.border_enabled > 0.0
                    {
                        let band = -SOFTWARE_BORDER_BAND_PX
                            ..=uniforms.border_width + SOFTWARE_BORDER_BAND_PX;
                        for (index, (plain_pixel, full_pixel)) in
                            plain.chunks_exact(4).zip(full.chunks_exact(4)).enumerate()
                        {
                            let (x, y) =
                                (index as u32 % draw.output[0], index as u32 / draw.output[0]);
                            if !band.contains(&card_edge_distance(&uniforms, x, y)) {
                                assert_eq!(plain_pixel, full_pixel, "{case} pixel {x},{y}");
                            }
                        }
                    } else {
                        assert_nearly_identical(&plain, &full, &case);
                    }
                    checked += 1;
                }
            }
        }
    }
    assert!(
        !gpu.plain_enabled || checked > 100,
        "{checked} draws compared"
    );
}

#[test]
fn full_pipeline_compiled_on_first_use_draws_the_same_pixels() {
    let Some(gpu) = gpu() else { return };
    let on_first_use =
        CompositeVideoFramePipeline::new_for_export(&gpu.device, &gpu.adapter, false);
    let source = text_like(440, 220);
    for ratio in [1.0, 3.0] {
        let draw = shrunk_draw(&source, ratio);
        let uniforms = uniforms_for(&source, &draw);
        assert_eq!(uniforms.uses_layer_filters(), ratio > 2.19);
        assert!(
            render_with(&gpu, &source, &draw, on_first_use.pipeline_for(&uniforms))
                == render_with(&gpu, &source, &draw, gpu.pipeline.pipeline_for(&uniforms)),
            "ratio {ratio}"
        );
    }
}

#[test]
fn editor_pipeline_draws_the_same_pixels_through_live_changes() {
    let Some(gpu) = gpu() else { return };
    let editor = CompositeVideoFramePipeline::new_for_editor(&gpu.device, &gpu.adapter);
    let mut uniforms_buffer = CompositeUniformsBuffer::new(&gpu.device);
    let source = text_like(800, 600);
    let none: fn(&mut CompositeVideoFrameUniforms) = |_| {};
    let crop: fn(&mut CompositeVideoFrameUniforms) = |uniforms| {
        uniforms.crop_bounds = [200.0, 150.0, 600.0, 450.0];
    };
    let zoom_blur: fn(&mut CompositeVideoFrameUniforms) = |uniforms| {
        uniforms.motion_blur_params = [2.0, 1.0, 0.08, 0.0];
    };
    let enhance: fn(&mut CompositeVideoFrameUniforms) = |uniforms| {
        uniforms.enhance_params = [0.0, 1.0, 0.0, 0.0];
    };
    let steps = [
        ("full quality", 0.85, none),
        ("crop", 0.85, crop),
        ("half quality", 1.7, none),
        ("large source in a small preview", 3.0, none),
        ("zoom blur", 0.85, zoom_blur),
        ("Enhance in the paused preview", 0.85, enhance),
        ("Enhance off again", 0.85, none),
        ("half quality, cropped", 1.7, crop),
    ];
    let mut plain_draws = 0;
    for (step, ratio, adjust) in steps {
        let draw = Draw {
            adjust,
            ..shrunk_draw(&source, ratio)
        };
        let uniforms = uniforms_for(&source, &draw);
        uniforms_buffer.write(&gpu.queue, &uniforms);
        let chosen = uniforms_buffer.pipeline(&editor);
        assert!(
            std::ptr::eq(chosen, editor.pipeline_for(&uniforms)),
            "{step}"
        );
        if !std::ptr::eq(chosen, editor.render_pipeline()) {
            plain_draws += 1;
        }
        assert!(
            render_from_buffer(&gpu, &source, &draw, chosen, uniforms_buffer.buffer())
                == render(&gpu, &source, &draw),
            "{step}"
        );
    }
    let expected = if editor_plain_pipeline_enabled(&gpu.adapter) {
        5
    } else {
        0
    };
    assert_eq!(plain_draws, expected);
}

#[test]
fn single_pipeline_only_draws_with_the_full_pipeline() {
    let Some(gpu) = gpu() else { return };
    let single = CompositeVideoFramePipeline::new(&gpu.device);
    let source = text_like(440, 220);
    let uniforms = uniforms_for(&source, &shrunk_draw(&source, 1.0));
    assert!(!uniforms.uses_layer_filters());
    assert!(std::ptr::eq(
        single.pipeline_for(&uniforms),
        single.render_pipeline()
    ));
}

#[test]
fn enhance_quality_and_zoom_blur_keep_the_full_pipeline() {
    let Some(gpu) = gpu() else { return };
    let source = text_like(440, 220);
    for ratio in [0.5, 1.0, 1.5, 2.5] {
        let detail = uniforms_for(
            &source,
            &Draw {
                detail: true,
                ..shrunk_draw(&source, ratio)
            },
        );
        assert!(std::ptr::eq(
            gpu.pipeline.pipeline_for(&detail),
            gpu.pipeline.render_pipeline()
        ));
        let mut upscale = uniforms_for(&source, &shrunk_draw(&source, ratio));
        upscale.enhance_params[0] = 0.4;
        assert!(std::ptr::eq(
            gpu.pipeline.pipeline_for(&upscale),
            gpu.pipeline.render_pipeline()
        ));
    }
    let mut broken = uniforms_for(&source, &shrunk_draw(&source, 1.0));
    broken.target_size = [0.0, 0.0];
    assert!(broken.uses_layer_filters());
    broken = uniforms_for(&source, &shrunk_draw(&source, 1.0));
    broken.enhance_params[0] = f32::NAN;
    assert!(broken.uses_layer_filters());
    let mut zooming = uniforms_for(&source, &shrunk_draw(&source, 1.0));
    zooming.motion_blur_params = [2.0, 1.0, 0.05, 0.0];
    assert!(zooming.uses_layer_filters());
    zooming.motion_blur_params = [1.0, 1.0, 0.0, 0.0];
    assert!(!zooming.uses_layer_filters());
}
