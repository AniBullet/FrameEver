#[cfg(not(windows))]
fn main() {
    eprintln!("frameever-gpu-load runs on Windows only");
    std::process::exit(2);
}

#[cfg(windows)]
fn main() {
    if let Err(e) = app::run() {
        eprintln!("error {e:#}");
        std::process::exit(1);
    }
}

#[cfg(windows)]
mod app {
    use std::{
        sync::Arc,
        time::{Duration, Instant},
    };

    use anyhow::{Context, anyhow};
    use winit::{
        application::ApplicationHandler,
        dpi::PhysicalSize,
        event::WindowEvent,
        event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
        window::{Window, WindowId},
    };

    pub const TITLE: &str = "FrameEver GPU Load";

    const SHADER: &str = r#"
struct Params { time: f32, iterations: u32, width: f32, height: f32 };
@group(0) @binding(0) var<uniform> params: Params;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let x = f32((i << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(i & 2u) * 2.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = p.xy / vec2<f32>(params.width, params.height);
    var a = uv.x * 6.2831 + params.time;
    var b = uv.y * 6.2831 - params.time * 0.7;
    for (var i = 0u; i < params.iterations; i = i + 1u) {
        let t = a;
        a = sin(a * 1.0001 + b) + cos(b * 0.9999);
        b = cos(t - b * 1.0002) + sin(a);
    }
    let bar = step(0.48, fract(uv.x * 8.0 - params.time * 0.5)) * 0.25;
    return vec4<f32>(0.5 + 0.25 * a, 0.5 + 0.25 * b, fract(params.time) * 0.5 + bar, 1.0);
}
"#;

    struct Options {
        iterations: u32,
        immediate: bool,
        size: Option<(u32, u32)>,
        seconds: Option<f64>,
        undecorated: bool,
        resize_after: Option<f64>,
    }

    const MAX_WORK_PER_FRAME: u64 = 2_000_000_000;

    fn options() -> anyhow::Result<Options> {
        let mut options = Options {
            iterations: 200,
            immediate: true,
            size: None,
            seconds: None,
            undecorated: false,
            resize_after: None,
        };
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            let mut value = || args.next().ok_or_else(|| anyhow!("{arg} needs a value"));
            match arg.as_str() {
                "--iterations" => options.iterations = value()?.parse()?,
                "--vsync" => options.immediate = false,
                "--undecorated" => options.undecorated = true,
                "--resize-after" => options.resize_after = Some(value()?.parse()?),
                "--seconds" => options.seconds = Some(value()?.parse()?),
                "--size" => {
                    let v = value()?;
                    let (w, h) = v
                        .split_once('x')
                        .ok_or_else(|| anyhow!("--size takes WIDTHxHEIGHT"))?;
                    options.size = Some((w.parse()?, h.parse()?));
                }
                other => return Err(anyhow!("unknown argument {other}")),
            }
        }
        let (width, height) = options.size.unwrap_or((3840, 2160));
        let work = u64::from(width) * u64::from(height) * u64::from(options.iterations);
        if work > MAX_WORK_PER_FRAME {
            return Err(anyhow!(
                "{width}x{height} at {} iterations is past {MAX_WORK_PER_FRAME} shader steps a frame, which can reset the display driver",
                options.iterations
            ));
        }
        Ok(options)
    }

    struct Gpu {
        window: Arc<Window>,
        surface: wgpu::Surface<'static>,
        device: wgpu::Device,
        queue: wgpu::Queue,
        config: wgpu::SurfaceConfiguration,
        pipeline: wgpu::RenderPipeline,
        params: wgpu::Buffer,
        bind_group: wgpu::BindGroup,
    }

    struct LoadApp {
        options: Options,
        gpu: Option<Gpu>,
        started: Instant,
        frames: u32,
        window_start: Instant,
        error: Option<anyhow::Error>,
    }

    impl LoadApp {
        fn create(&mut self, event_loop: &ActiveEventLoop) -> anyhow::Result<()> {
            let mut attributes = Window::default_attributes()
                .with_title(TITLE)
                .with_decorations(!self.options.undecorated);
            match self.options.size {
                Some((w, h)) => attributes = attributes.with_inner_size(PhysicalSize::new(w, h)),
                None => attributes = attributes.with_maximized(true),
            }
            let window = Arc::new(event_loop.create_window(attributes)?);
            let instance =
                wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
            let surface = instance.create_surface(window.clone())?;
            let adapter =
                pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::HighPerformance,
                    compatible_surface: Some(&surface),
                    force_fallback_adapter: false,
                    ..Default::default()
                }))
                .context("no GPU adapter")?;
            println!("adapter {}", adapter.get_info().name);
            let (device, queue) =
                pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))?;
            let size = window.inner_size();
            let mut config = surface
                .get_default_config(&adapter, size.width.max(1), size.height.max(1))
                .context("surface not supported by the adapter")?;
            config.present_mode = if self.options.immediate {
                wgpu::PresentMode::AutoNoVsync
            } else {
                wgpu::PresentMode::AutoVsync
            };
            config.desired_maximum_frame_latency = 2;
            surface.configure(&device, &config);

            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("gpu-load"),
                source: wgpu::ShaderSource::Wgsl(SHADER.into()),
            });
            let params = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("gpu-load params"),
                size: 16,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: None,
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: params.as_entire_binding(),
                }],
            });
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
            let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("gpu-load"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: config.format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            });
            window.request_redraw();
            self.gpu = Some(Gpu {
                window,
                surface,
                device,
                queue,
                config,
                pipeline,
                params,
                bind_group,
            });
            Ok(())
        }

        fn draw(&mut self) {
            let Some(gpu) = self.gpu.as_mut() else {
                return;
            };
            let texture = match gpu.surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(t)
                | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
                wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                    gpu.surface.configure(&gpu.device, &gpu.config);
                    gpu.window.request_redraw();
                    return;
                }
                _ => {
                    gpu.window.request_redraw();
                    return;
                }
            };
            let time = self.started.elapsed().as_secs_f32();
            let mut bytes = [0u8; 16];
            bytes[0..4].copy_from_slice(&time.to_le_bytes());
            bytes[4..8].copy_from_slice(&self.options.iterations.to_le_bytes());
            bytes[8..12].copy_from_slice(&(gpu.config.width as f32).to_le_bytes());
            bytes[12..16].copy_from_slice(&(gpu.config.height as f32).to_le_bytes());
            gpu.queue.write_buffer(&gpu.params, 0, &bytes);
            let view = texture.texture.create_view(&Default::default());
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: None,
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(&gpu.pipeline);
                pass.set_bind_group(0, &gpu.bind_group, &[]);
                pass.draw(0..3, 0..1);
            }
            gpu.queue.submit([encoder.finish()]);
            gpu.window.pre_present_notify();
            gpu.queue.present(texture);
            self.frames += 1;
            let elapsed = self.window_start.elapsed();
            if elapsed >= Duration::from_secs(1) {
                println!(
                    "fps {:.1} size {}x{}",
                    f64::from(self.frames) / elapsed.as_secs_f64(),
                    gpu.config.width,
                    gpu.config.height
                );
                self.frames = 0;
                self.window_start = Instant::now();
            }
            gpu.window.request_redraw();
        }
    }

    impl ApplicationHandler for LoadApp {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            if self.gpu.is_none()
                && let Err(e) = self.create(event_loop)
            {
                self.error = Some(e);
                event_loop.exit();
            }
        }

        fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
            if let Some(after) = self.options.resize_after
                && self.started.elapsed().as_secs_f64() >= after
                && let Some(gpu) = self.gpu.as_ref()
            {
                self.options.resize_after = None;
                gpu.window.set_maximized(false);
                let size = gpu.window.inner_size();
                let _ = gpu.window.request_inner_size(PhysicalSize::new(
                    size.width.saturating_sub(64).max(64),
                    size.height.saturating_sub(48).max(64),
                ));
            }
            if self
                .options
                .seconds
                .is_some_and(|s| self.started.elapsed().as_secs_f64() >= s)
            {
                event_loop.exit();
            }
        }

        fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
            match event {
                WindowEvent::CloseRequested => event_loop.exit(),
                WindowEvent::Resized(size) => {
                    if let Some(gpu) = self.gpu.as_mut()
                        && size.width > 0
                        && size.height > 0
                    {
                        gpu.config.width = size.width;
                        gpu.config.height = size.height;
                        gpu.surface.configure(&gpu.device, &gpu.config);
                    }
                }
                WindowEvent::RedrawRequested => self.draw(),
                _ => {}
            }
        }
    }

    pub fn run() -> anyhow::Result<()> {
        let options = options()?;
        let event_loop = EventLoop::new()?;
        event_loop.set_control_flow(ControlFlow::Poll);
        let mut app = LoadApp {
            options,
            gpu: None,
            started: Instant::now(),
            frames: 0,
            window_start: Instant::now(),
            error: None,
        };
        event_loop.run_app(&mut app)?;
        match app.error {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}
