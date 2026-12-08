use bytemuck::{Pod, Zeroable};
use frameever_project::XY;
use wgpu::{include_wgsl, util::DeviceExt};

pub struct CompositeVideoFramePipeline {
    pub bind_group_layout: wgpu::BindGroupLayout,
    plain_pipeline: Option<wgpu::RenderPipeline>,
    full_pipeline: std::sync::OnceLock<wgpu::RenderPipeline>,
    full_pipeline_build: std::sync::Mutex<Option<FullPipelineBuild>>,
    sampler: wgpu::Sampler,
    no_enhancement: wgpu::TextureView,
}

enum FullPipelineBuild {
    Background(std::thread::JoinHandle<wgpu::RenderPipeline>),
    OnFirstUse(Box<dyn FnOnce() -> wgpu::RenderPipeline + Send>),
}

#[derive(Debug, Clone, Copy, Pod, Zeroable)]
#[repr(C)]
pub struct CompositeVideoFrameUniforms {
    pub crop_bounds: [f32; 4],
    pub target_bounds: [f32; 4],
    pub output_size: [f32; 2],
    pub frame_size: [f32; 2],
    pub motion_blur_vector: [f32; 2],
    pub motion_blur_zoom_center: [f32; 2],
    pub motion_blur_params: [f32; 4],
    pub target_size: [f32; 2],
    pub rounding_px: f32,
    pub rounding_type: f32,
    pub mirror_x: f32,
    pub shadow: f32,
    pub shadow_size: f32,
    pub shadow_opacity: f32,
    pub shadow_blur: f32,
    pub opacity: f32,
    pub border_enabled: f32,
    pub border_width: f32,
    pub preserve_source_alpha: f32,
    pub motion_blur_kernel: f32,
    pub _padding1: [f32; 2],
    pub border_color: [f32; 4],
    /// Per-corner multipliers on `rounding_px` (top-left, top-right,
    /// bottom-left, bottom-right). All 1s = uniform rounding; the display
    /// squares its top corners against decorative frame chrome with
    /// `[0, 0, 1, 1]`.
    pub corner_radii: [f32; 4],
    /// (exposure stops, contrast, saturation, temperature).
    pub color_adjust_a: [f32; 4],
    /// (tint, fade, split_tone, vignette).
    pub color_adjust_b: [f32; 4],
    /// (grain amount, grain seed, grade-active flag, full-frame vignette
    /// flag). The active flag gates the shader's whole color pass in one
    /// uniform branch, keeping ungraded layers bit-identical to before.
    pub grain_params: [f32; 4],
    pub enhance_region: [f32; 4],
    pub enhance_params: [f32; 4],
}

impl Default for CompositeVideoFrameUniforms {
    fn default() -> Self {
        Self {
            crop_bounds: Default::default(),
            target_bounds: Default::default(),
            output_size: Default::default(),
            frame_size: Default::default(),
            motion_blur_vector: Default::default(),
            motion_blur_zoom_center: [0.5, 0.5],
            motion_blur_params: Default::default(),
            target_size: Default::default(),
            rounding_px: Default::default(),
            rounding_type: 0.0,
            mirror_x: Default::default(),
            shadow: Default::default(),
            shadow_size: Default::default(),
            shadow_opacity: Default::default(),
            shadow_blur: Default::default(),
            opacity: 1.0,
            border_enabled: 0.0,
            border_width: 5.0,
            preserve_source_alpha: 0.0,
            motion_blur_kernel: 0.0,
            _padding1: [0.0; 2],
            border_color: [0.0, 0.0, 0.0, 0.0],
            corner_radii: [1.0; 4],
            color_adjust_a: [0.0; 4],
            color_adjust_b: [0.0; 4],
            grain_params: [0.0; 4],
            enhance_region: [0.0; 4],
            enhance_params: [0.0; 4],
        }
    }
}

/// Intensity scaling and range clamping happen here, Rust-side, so the
/// shader never sees unscaled values and a hand-edited config can't push it
/// outside its designed ranges.
#[derive(Debug, Clone, Copy)]
pub struct ColorGradeUniformParams {
    pub color_adjust_a: [f32; 4],
    pub color_adjust_b: [f32; 4],
    pub grain_params: [f32; 4],
}

impl ColorGradeUniformParams {
    pub const IDENTITY: Self = Self {
        color_adjust_a: [0.0; 4],
        color_adjust_b: [0.0; 4],
        grain_params: [0.0; 4],
    };

    /// Must mirror the shader's own gate on `grain_params.z`.
    pub fn is_active(&self) -> bool {
        self.grain_params[2] > 0.5
    }

    /// `full_frame_vignette` selects the vignette's coordinate space: full
    /// output frame for the screen (one continuous field across card and
    /// backdrop), card-local for the camera.
    pub fn from_config(
        config: &frameever_project::ColorCorrection,
        frame_number: u32,
        full_frame_vignette: bool,
    ) -> Self {
        let intensity = config.intensity.clamp(0.0, 1.0);
        let exposure_stops = config.exposure.clamp(-1.0, 1.0) * 1.5 * intensity;
        let contrast = config.contrast.clamp(-1.0, 1.0) * intensity;
        let saturation = config.saturation.clamp(-1.0, 1.0) * intensity;
        let temperature = config.temperature.clamp(-1.0, 1.0) * intensity;
        let tint = config.tint.clamp(-1.0, 1.0) * intensity;
        let fade = config.fade.clamp(0.0, 1.0) * intensity;
        let split_tone = config.split_tone.clamp(-1.0, 1.0) * intensity;
        let vignette = config.vignette.clamp(0.0, 1.0) * intensity;
        let grain = config.grain.clamp(0.0, 1.0);

        let active = [
            exposure_stops,
            contrast,
            saturation,
            temperature,
            tint,
            fade,
            split_tone,
            vignette,
            grain,
        ]
        .iter()
        .any(|v| v.abs() > 1e-4);

        // Seed is deterministic per frame number so preview and export match.
        let grain_seed = (frame_number % 600) as f32;

        Self {
            color_adjust_a: [exposure_stops, contrast, saturation, temperature],
            color_adjust_b: [tint, fade, split_tone, vignette],
            grain_params: [
                grain,
                grain_seed,
                if active { 1.0 } else { 0.0 },
                if full_frame_vignette { 1.0 } else { 0.0 },
            ],
        }
    }
}

impl CompositeVideoFrameUniforms {
    pub(crate) fn for_source_frame(mut self, source_size: XY<u32>) -> Self {
        let scale_x = source_size.x as f32 / self.frame_size[0].max(1.0);
        let scale_y = source_size.y as f32 / self.frame_size[1].max(1.0);

        self.crop_bounds = [
            self.crop_bounds[0] * scale_x,
            self.crop_bounds[1] * scale_y,
            self.crop_bounds[2] * scale_x,
            self.crop_bounds[3] * scale_y,
        ];
        self.frame_size = [source_size.x as f32, source_size.y as f32];

        let crop_w = self.crop_bounds[2] - self.crop_bounds[0];
        let crop_h = self.crop_bounds[3] - self.crop_bounds[1];
        let target_w = self.target_bounds[2] - self.target_bounds[0];
        let target_h = self.target_bounds[3] - self.target_bounds[1];

        if crop_w > 0.0 && crop_h > 0.0 && target_w > 0.0 && target_h > 0.0 {
            let source_aspect = crop_w / crop_h;
            let target_aspect = target_w / target_h;

            if (source_aspect - target_aspect).abs() > 0.001 {
                let scale = (target_w / crop_w).min(target_h / crop_h);
                let fitted_w = crop_w * scale;
                let fitted_h = crop_h * scale;
                let new_x0 = self.target_bounds[0] + (target_w - fitted_w) * 0.5;
                let new_y0 = self.target_bounds[1] + (target_h - fitted_h) * 0.5;

                self.target_bounds = [new_x0, new_y0, new_x0 + fitted_w, new_y0 + fitted_h];
                self.target_size = [fitted_w, fitted_h];
            }
        }

        self
    }

    pub(crate) fn source_uv_to_target(&self, position: XY<f64>) -> XY<f64> {
        let crop_size = XY::new(
            (self.crop_bounds[2] - self.crop_bounds[0]).max(f32::EPSILON) as f64,
            (self.crop_bounds[3] - self.crop_bounds[1]).max(f32::EPSILON) as f64,
        );
        let source_position =
            position * XY::new(self.frame_size[0] as f64, self.frame_size[1] as f64);
        let mut position_in_crop = (source_position
            - XY::new(self.crop_bounds[0] as f64, self.crop_bounds[1] as f64))
            / crop_size;
        if self.mirror_x != 0.0 {
            position_in_crop.x = 1.0 - position_in_crop.x;
        }

        XY::new(self.target_bounds[0] as f64, self.target_bounds[1] as f64)
            + position_in_crop * XY::new(self.target_size[0] as f64, self.target_size[1] as f64)
    }

    pub fn to_buffer(self, device: &wgpu::Device) -> wgpu::Buffer {
        device.create_buffer_init(
            &(wgpu::util::BufferInitDescriptor {
                label: Some("CompositeVideoFrameUniforms Buffer"),
                contents: bytemuck::cast_slice(&[self]),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            }),
        )
    }

    pub fn uses_layer_filters(&self) -> bool {
        let plain_sample = self.enhance_params[0] <= 0.0 && self.enhance_params[1] < 0.5;
        let no_zoom_blur = self.motion_blur_params[0] < 1.5 || self.motion_blur_params[1] < 0.001;
        let no_path_blur = self.motion_blur_kernel < 0.5
            || self.motion_blur_params[0] < 0.5
            || self.motion_blur_params[1] < 0.001;
        if !plain_sample || !no_zoom_blur || !no_path_blur {
            return true;
        }
        if self.preserve_source_alpha > 0.5 {
            return false;
        }
        let ratio = |axis: usize| {
            let crop_uv = self.crop_bounds[axis + 2] / self.frame_size[axis]
                - self.crop_bounds[axis] / self.frame_size[axis];
            self.frame_size[axis] * crop_uv / self.target_size[axis]
        };
        let below_ring = ratio(0) <= 2.19 && ratio(1) <= 2.19;
        !below_ring
    }

    pub fn write_to_buffer(&self, queue: &wgpu::Queue, buffer: &wgpu::Buffer) {
        queue.write_buffer(buffer, 0, bytemuck::bytes_of(self));
    }
}

pub fn plain_pipeline_enabled(adapter: &wgpu::AdapterInfo) -> bool {
    match (adapter.backend, adapter.device_type) {
        (wgpu::Backend::Dx12 | wgpu::Backend::Metal, _) => true,
        (wgpu::Backend::Vulkan, wgpu::DeviceType::Cpu) => adapter.name.contains("llvmpipe"),
        _ => false,
    }
}

pub fn editor_plain_pipeline_enabled(adapter: &wgpu::AdapterInfo) -> bool {
    adapter.device_type == wgpu::DeviceType::Cpu && plain_pipeline_enabled(adapter)
}

pub struct CompositeUniformsBuffer {
    buffer: wgpu::Buffer,
    layer_filters: bool,
}

impl CompositeUniformsBuffer {
    pub fn new(device: &wgpu::Device) -> Self {
        let uniforms = CompositeVideoFrameUniforms::default();
        Self {
            buffer: uniforms.to_buffer(device),
            layer_filters: uniforms.uses_layer_filters(),
        }
    }

    pub fn write(&mut self, queue: &wgpu::Queue, uniforms: &CompositeVideoFrameUniforms) {
        uniforms.write_to_buffer(queue, &self.buffer);
        self.layer_filters = uniforms.uses_layer_filters();
    }

    pub fn buffer(&self) -> &wgpu::Buffer {
        &self.buffer
    }

    pub fn pipeline<'a>(
        &self,
        pipeline: &'a CompositeVideoFramePipeline,
    ) -> &'a wgpu::RenderPipeline {
        match &pipeline.plain_pipeline {
            Some(plain) if !self.layer_filters => plain,
            _ => pipeline.render_pipeline(),
        }
    }
}

// pub struct CompositeFrameResources {
//     pub bind_group: wgpu::BindGroup,
//     pub bind_group_layout: wgpu::BindGroupLayout,
//     pub uniforms_buffer: wgpu::Buffer,
//     pub sampler: wgpu::Sampler,
// }

pub(crate) fn plain_composite_shader() -> String {
    let mut shader = include_str!("shaders/composite-video-frame.wgsl").to_string();
    let stand_ins = include_str!("shaders/composite-video-frame-plain.wgsl");
    for section in stand_ins.split("// stand-in: ").skip(1) {
        let (name, stand_in) = section.split_once('\n').expect("stand-in name line");
        let name = name.trim();
        let begin = format!("// layer filters: begin {name}");
        let end = format!("// layer filters: end {name}");
        let start = shader.find(&begin).expect("layer filter region begins");
        let stop = start
            + shader[start..]
                .find(&end)
                .expect("layer filter region ends")
            + end.len();
        shader.replace_range(start..stop, stand_in.trim());
    }
    shader
}

fn create_composite_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    label: &'static str,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            buffers: &[],
            compilation_options: wgpu::PipelineCompilationOptions {
                constants: &[],
                zero_initialize_workgroup_memory: false,
            },
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8Unorm,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions {
                constants: &[],
                zero_initialize_workgroup_memory: false,
            },
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: Some(wgpu::Face::Back),
            polygon_mode: wgpu::PolygonMode::Fill,
            unclipped_depth: false,
            conservative: false,
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState {
            count: 1,
            mask: !0,
            alpha_to_coverage_enabled: false,
        },
        multiview_mask: None,
        cache: None,
    })
}

impl CompositeVideoFramePipeline {
    pub fn new(device: &wgpu::Device) -> Self {
        Self::build(device, false, true)
    }

    pub fn new_for_export(
        device: &wgpu::Device,
        adapter: &wgpu::AdapterInfo,
        may_need_layer_filters: bool,
    ) -> Self {
        let plain = plain_pipeline_enabled(adapter);
        tracing::info!(
            adapter = %adapter.name,
            backend = ?adapter.backend,
            device_type = ?adapter.device_type,
            plain,
            may_need_layer_filters,
            "export composite pipelines: {}",
            match (plain, may_need_layer_filters) {
                (false, _) => "full only",
                (true, true) => "plain, full compiling in the background",
                (true, false) => "plain, full compiled on first use",
            }
        );
        Self::build(device, plain, may_need_layer_filters)
    }

    pub fn new_for_editor(device: &wgpu::Device, adapter: &wgpu::AdapterInfo) -> Self {
        let plain = editor_plain_pipeline_enabled(adapter);
        tracing::info!(
            adapter = %adapter.name,
            backend = ?adapter.backend,
            device_type = ?adapter.device_type,
            plain,
            "editor composite pipelines: {}",
            if plain {
                "plain, full compiling in the background"
            } else {
                "full only"
            }
        );
        Self::build(device, plain, true)
    }

    fn build(device: &wgpu::Device, plain: bool, full_in_background: bool) -> Self {
        let bind_group_layout = Self::bind_group_layout(device);

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Composite Render Pipeline Layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let plain_pipeline = plain.then(|| {
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("composite-video-frame.wgsl (plain stand-ins)"),
                source: wgpu::ShaderSource::Wgsl(plain_composite_shader().into()),
            });
            create_composite_pipeline(
                device,
                &pipeline_layout,
                &shader,
                "Composite Render Pipeline (plain sample)",
            )
        });
        let build_full = {
            let device = device.clone();
            let layout = pipeline_layout.clone();
            move || {
                let shader = device
                    .create_shader_module(include_wgsl!("shaders/composite-video-frame.wgsl"));
                create_composite_pipeline(&device, &layout, &shader, "Composite Render Pipeline")
            }
        };
        let full_pipeline = std::sync::OnceLock::new();
        let full_pipeline_build = if plain_pipeline.is_some() && !full_in_background {
            Some(FullPipelineBuild::OnFirstUse(Box::new(build_full)))
        } else if plain_pipeline.is_some() {
            match std::thread::Builder::new()
                .name("composite-pipeline".into())
                .spawn(build_full.clone())
            {
                Ok(build) => Some(FullPipelineBuild::Background(build)),
                Err(error) => {
                    tracing::warn!(%error, "compiling the composite pipeline on this thread");
                    let _ = full_pipeline.set(build_full());
                    None
                }
            }
        } else {
            let _ = full_pipeline.set(build_full());
            None
        };

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });

        let no_enhancement = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("Composite no-enhancement texture"),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());

        Self {
            bind_group_layout,
            plain_pipeline,
            full_pipeline,
            full_pipeline_build: std::sync::Mutex::new(full_pipeline_build),
            sampler,
            no_enhancement,
        }
    }

    pub fn render_pipeline(&self) -> &wgpu::RenderPipeline {
        self.full_pipeline.get_or_init(|| {
            let build = self
                .full_pipeline_build
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take()
                .expect("composite pipeline build runs once");
            match build {
                FullPipelineBuild::Background(build) => build
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
                FullPipelineBuild::OnFirstUse(build) => {
                    tracing::info!("compiling the full composite pipeline for its first draw");
                    build()
                }
            }
        })
    }

    pub fn pipeline_for(&self, uniforms: &CompositeVideoFrameUniforms) -> &wgpu::RenderPipeline {
        match &self.plain_pipeline {
            Some(plain) if !uniforms.uses_layer_filters() => plain,
            _ => self.render_pipeline(),
        }
    }

    fn bind_group_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("composite-video-frame.wgsl Bind Group Layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        })
    }

    pub fn bind_group(
        &self,
        device: &wgpu::Device,
        uniforms: &wgpu::Buffer,
        frame: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        self.bind_group_with_enhancement(device, uniforms, frame, None)
    }

    pub fn bind_group_with_enhancement(
        &self,
        device: &wgpu::Device,
        uniforms: &wgpu::Buffer,
        frame: &wgpu::TextureView,
        enhanced: Option<&wgpu::TextureView>,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(frame),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(
                        enhanced.unwrap_or(&self.no_enhancement),
                    ),
                },
            ],
            label: Some("bind_group"),
        })
    }

    pub fn create_frame_texture(device: &wgpu::Device, width: u32, height: u32) -> wgpu::Texture {
        #[cfg(target_os = "macos")]
        let usage = wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::STORAGE_BINDING
            | wgpu::TextureUsages::COPY_DST;
        #[cfg(not(target_os = "macos"))]
        let usage = wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_DST;
        device.create_texture(
            &(wgpu::TextureDescriptor {
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage,
                label: Some("Frame Composite texture"),
                view_formats: &[],
            }),
        )
    }
}

impl Drop for CompositeVideoFramePipeline {
    fn drop(&mut self) {
        let build = self
            .full_pipeline_build
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(FullPipelineBuild::Background(build)) = build {
            let _ = build.join();
        }
    }
}

#[cfg(test)]
mod downscale_filter_tests;

#[cfg(test)]
mod plain_pipeline_gate_tests {
    use super::{
        CompositeVideoFrameUniforms, editor_plain_pipeline_enabled, plain_pipeline_enabled,
    };

    #[test]
    fn the_plain_shader_leaves_the_layer_filters_out() {
        let plain = super::plain_composite_shader();
        let full = include_str!("shaders/composite-video-frame.wgsl");
        for filter_code in [
            "textureDimensions(enhanced_texture)",
            "smoothstep(2.2, 2.8, ratio)",
            "let sharpen = clamp(",
        ] {
            assert!(
                full.contains(filter_code),
                "full shader lacks {filter_code}"
            );
            assert!(
                !plain.contains(filter_code),
                "plain shader keeps {filter_code}"
            );
        }
        assert!(!plain.contains("// layer filters:"));
        for function in [
            "fn sample_texture(",
            "fn shrink_ring(",
            "fn sample_layer(",
            "fn detail_amount(",
            "fn sample_detail(",
            "fn settle_into_detail(",
            "fn fs_main(",
        ] {
            assert_eq!(plain.matches(function).count(), 1, "{function}");
        }
    }

    #[test]
    fn path_kernel_blur_keeps_the_full_pipeline() {
        let pan = |kernel: f32, strength: f32| CompositeVideoFrameUniforms {
            frame_size: [1920.0, 1080.0],
            crop_bounds: [0.0, 0.0, 1920.0, 1080.0],
            target_size: [1920.0, 1080.0],
            motion_blur_vector: [0.01, 0.0],
            motion_blur_params: [1.0, strength, 0.0, 0.0],
            motion_blur_kernel: kernel,
            ..Default::default()
        };
        assert!(!pan(0.0, 1.0).uses_layer_filters());
        assert!(pan(1.0, 1.0).uses_layer_filters());
        assert!(!pan(1.0, 0.0).uses_layer_filters());
        let still = CompositeVideoFrameUniforms {
            motion_blur_params: [0.0, 0.0, 0.0, 0.0],
            ..pan(1.0, 1.0)
        };
        assert!(!still.uses_layer_filters());
    }

    #[test]
    fn the_plain_shader_leaves_the_path_kernel_out() {
        let plain = super::plain_composite_shader();
        for path_code in [
            "PATH_SHADOW_TAPS",
            "i < PATH_MOVE_TAPS",
            "i < PATH_ZOOM_TAPS",
        ] {
            assert!(!plain.contains(path_code), "plain shader keeps {path_code}");
        }
        assert!(plain.contains("fn path_kernel_on(blur_active: bool) -> bool {"));
        let full = include_str!("shaders/composite-video-frame.wgsl");
        assert!(full.contains("i < PATH_MOVE_TAPS"));
    }

    #[test]
    fn every_uniform_has_a_layer_filter_decision() {
        let CompositeVideoFrameUniforms {
            crop_bounds: _,
            frame_size: _,
            target_size: _,
            motion_blur_params: _,
            motion_blur_kernel: _,
            preserve_source_alpha: _,
            enhance_params: _,
            target_bounds: _,
            output_size: _,
            motion_blur_vector: _,
            motion_blur_zoom_center: _,
            rounding_px: _,
            rounding_type: _,
            mirror_x: _,
            shadow: _,
            shadow_size: _,
            shadow_opacity: _,
            shadow_blur: _,
            opacity: _,
            border_enabled: _,
            border_width: _,
            _padding1: _,
            border_color: _,
            corner_radii: _,
            color_adjust_a: _,
            color_adjust_b: _,
            grain_params: _,
            enhance_region: _,
        } = CompositeVideoFrameUniforms::default();
    }

    fn adapter(
        backend: wgpu::Backend,
        device_type: wgpu::DeviceType,
        vendor: u32,
        name: &str,
    ) -> wgpu::AdapterInfo {
        wgpu::AdapterInfo {
            name: name.to_string(),
            vendor,
            ..wgpu::AdapterInfo::new(device_type, backend)
        }
    }

    #[test]
    fn only_software_adapters_get_the_plain_pipeline_in_the_editor() {
        use wgpu::{Backend::*, DeviceType::*};
        let cases = [
            (Dx12, Cpu, 0x1414, "Microsoft Basic Render Driver", true),
            (
                Vulkan,
                Cpu,
                0x10005,
                "llvmpipe (LLVM 20.1.2, 256 bits)",
                true,
            ),
            (Vulkan, Cpu, 0x1ae0, "SwiftShader Device", false),
            (Gl, Cpu, 0x10005, "llvmpipe (LLVM 20.1.2, 256 bits)", false),
            (
                Dx12,
                DiscreteGpu,
                0x10de,
                "NVIDIA GeForce RTX 4060 Ti",
                false,
            ),
            (
                Dx12,
                IntegratedGpu,
                0x8086,
                "Intel(R) UHD Graphics 770",
                false,
            ),
            (Dx12, VirtualGpu, 0x1414, "Microsoft Hyper-V Video", false),
            (Metal, IntegratedGpu, 0, "Apple M4", false),
            (
                Vulkan,
                DiscreteGpu,
                0x10de,
                "NVIDIA GeForce RTX 4090",
                false,
            ),
        ];
        for (backend, device_type, vendor, name, expected) in cases {
            assert_eq!(
                editor_plain_pipeline_enabled(&adapter(backend, device_type, vendor, name)),
                expected,
                "{name} on {backend:?}"
            );
        }
    }

    #[test]
    fn direct3d_metal_and_lavapipe_get_the_plain_pipeline_for_exports() {
        use wgpu::{Backend::*, DeviceType::*};
        let cases = [
            (Dx12, Cpu, 0x1414, "Microsoft Basic Render Driver", true),
            (
                Vulkan,
                Cpu,
                0x10005,
                "llvmpipe (LLVM 20.1.2, 256 bits)",
                true,
            ),
            (
                Dx12,
                DiscreteGpu,
                0x10de,
                "NVIDIA GeForce RTX 4060 Ti",
                true,
            ),
            (Metal, IntegratedGpu, 0, "Apple M4", true),
            (Vulkan, Cpu, 0x1ae0, "SwiftShader Device", false),
            (
                Dx12,
                IntegratedGpu,
                0x8086,
                "Intel(R) UHD Graphics 770",
                true,
            ),
            (Dx12, VirtualGpu, 0x1414, "Microsoft Hyper-V Video", true),
            (
                Vulkan,
                DiscreteGpu,
                0x10de,
                "NVIDIA GeForce RTX 4090",
                false,
            ),
            (Gl, DiscreteGpu, 0x10de, "NVIDIA GeForce RTX 4090", false),
            (Dx12, Other, 0x5143, "Qualcomm Adreno X1-85", true),
        ];
        for (backend, device_type, vendor, name, expected) in cases {
            assert_eq!(
                plain_pipeline_enabled(&adapter(backend, device_type, vendor, name)),
                expected,
                "{name} on {backend:?}"
            );
        }
    }
}
