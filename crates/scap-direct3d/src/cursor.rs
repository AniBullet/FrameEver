use windows::{
    Win32::Graphics::{
        Direct3D::{D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP, Fxc::D3DCompile, ID3DBlob},
        Direct3D11::{
            D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_SHADER_RESOURCE, D3D11_BLEND_DESC,
            D3D11_BLEND_INV_SRC_ALPHA, D3D11_BLEND_ONE, D3D11_BLEND_OP_ADD, D3D11_BLEND_SRC_ALPHA,
            D3D11_BUFFER_DESC, D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_COMPARISON_NEVER, D3D11_FILTER,
            D3D11_FILTER_MIN_MAG_MIP_POINT, D3D11_RENDER_TARGET_BLEND_DESC, D3D11_SAMPLER_DESC,
            D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE2D_DESC,
            D3D11_USAGE_DEFAULT, D3D11_VIEWPORT, ID3D11BlendState, ID3D11Buffer, ID3D11Device,
            ID3D11DeviceContext, ID3D11PixelShader, ID3D11SamplerState, ID3D11ShaderResourceView,
            ID3D11Texture2D, ID3D11VertexShader,
        },
        Dxgi::{
            Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC},
            DXGI_OUTDUPL_FRAME_INFO, DXGI_OUTDUPL_POINTER_SHAPE_INFO,
            DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR, DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR,
            DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME, IDXGIOutputDuplication,
        },
    },
    core::PCSTR,
};

const SHADER: &str = r#"
cbuffer Rect : register(b0) { float4 rect; };
struct Vertex { float4 position : SV_Position; float2 uv : TEXCOORD0; };
Vertex vs_main(uint id : SV_VertexID) {
    float2 t = float2(id & 1, id >> 1);
    Vertex v;
    v.position = float4(lerp(rect.x, rect.z, t.x), lerp(rect.y, rect.w, t.y), 0, 1);
    v.uv = t;
    return v;
}
Texture2D source_texture : register(t0);
SamplerState source_sampler : register(s0);
float4 ps_main(Vertex v) : SV_Target { return source_texture.Sample(source_sampler, v.uv); }
float4 copy_bgra(Vertex v) : SV_Target { return source_texture.Load(int3(v.position.xy, 0)); }
float4 rotate90(Vertex v) : SV_Target {
    uint w, h;
    source_texture.GetDimensions(w, h);
    uint2 p = uint2(v.position.xy);
    return source_texture.Load(int3(p.y, h - 1 - p.x, 0));
}
float4 rotate180(Vertex v) : SV_Target {
    uint w, h;
    source_texture.GetDimensions(w, h);
    uint2 p = uint2(v.position.xy);
    return source_texture.Load(int3(w - 1 - p.x, h - 1 - p.y, 0));
}
float4 rotate270(Vertex v) : SV_Target {
    uint w, h;
    source_texture.GetDimensions(w, h);
    uint2 p = uint2(v.position.xy);
    return source_texture.Load(int3(w - 1 - p.y, p.x, 0));
}
"#;

struct Shape {
    view: ID3D11ShaderResourceView,
    width: u32,
    height: u32,
}

pub(crate) struct CursorPainter {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    vertex: ID3D11VertexShader,
    pixel: ID3D11PixelShader,
    sampler: ID3D11SamplerState,
    blend: ID3D11BlendState,
    rect: ID3D11Buffer,
    shape: Option<Shape>,
    position: (i32, i32),
    visible: bool,
}

impl CursorPainter {
    pub(crate) fn new(device: &ID3D11Device) -> windows::core::Result<Self> {
        Self::with_shader(device, c"ps_main", Some(D3D11_BLEND_SRC_ALPHA))
    }

    pub(crate) fn opaque(
        device: &ID3D11Device,
        filter: D3D11_FILTER,
        context: ID3D11DeviceContext,
    ) -> windows::core::Result<Self> {
        Self::build(device, c"ps_main", None, filter, context)
    }

    pub(crate) fn context(&self) -> &ID3D11DeviceContext {
        &self.context
    }

    fn with_shader(
        device: &ID3D11Device,
        entry: &std::ffi::CStr,
        source_blend: Option<windows::Win32::Graphics::Direct3D11::D3D11_BLEND>,
    ) -> windows::core::Result<Self> {
        let context = unsafe { device.GetImmediateContext() }?;
        Self::build(
            device,
            entry,
            source_blend,
            D3D11_FILTER_MIN_MAG_MIP_POINT,
            context,
        )
    }

    fn build(
        device: &ID3D11Device,
        entry: &std::ffi::CStr,
        source_blend: Option<windows::Win32::Graphics::Direct3D11::D3D11_BLEND>,
        filter: D3D11_FILTER,
        context: ID3D11DeviceContext,
    ) -> windows::core::Result<Self> {
        let vertex_code = compile(c"vs_main", c"vs_5_0")?;
        let pixel_code = compile(entry, c"ps_5_0")?;
        let mut vertex = None;
        let mut pixel = None;
        let mut sampler = None;
        let mut blend = None;
        let mut rect = None;
        unsafe {
            device.CreateVertexShader(blob(&vertex_code), None, Some(&mut vertex))?;
            device.CreatePixelShader(blob(&pixel_code), None, Some(&mut pixel))?;
            device.CreateSamplerState(
                &D3D11_SAMPLER_DESC {
                    Filter: filter,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    ComparisonFunc: D3D11_COMPARISON_NEVER,
                    MaxLOD: f32::MAX,
                    ..Default::default()
                },
                Some(&mut sampler),
            )?;
            let mut blend_desc = D3D11_BLEND_DESC::default();
            blend_desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: source_blend.is_some().into(),
                SrcBlend: source_blend.unwrap_or(D3D11_BLEND_ONE),
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            device.CreateBlendState(&blend_desc, Some(&mut blend))?;
            device.CreateBuffer(
                &D3D11_BUFFER_DESC {
                    ByteWidth: 16,
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut rect),
            )?;
        }
        let missing = windows::core::Error::from_thread;
        Ok(Self {
            device: device.clone(),
            context,
            vertex: vertex.ok_or_else(missing)?,
            pixel: pixel.ok_or_else(missing)?,
            sampler: sampler.ok_or_else(missing)?,
            blend: blend.ok_or_else(missing)?,
            rect: rect.ok_or_else(missing)?,
            shape: None,
            position: (0, 0),
            visible: false,
        })
    }

    pub(crate) fn update(
        &mut self,
        duplication: &IDXGIOutputDuplication,
        info: &DXGI_OUTDUPL_FRAME_INFO,
    ) -> windows::core::Result<()> {
        if info.LastMouseUpdateTime != 0 {
            self.visible = info.PointerPosition.Visible.as_bool();
            self.position = (
                info.PointerPosition.Position.x,
                info.PointerPosition.Position.y,
            );
        }
        if info.PointerShapeBufferSize == 0 {
            return Ok(());
        }
        let mut buffer = vec![0u8; info.PointerShapeBufferSize as usize];
        let mut required = 0;
        let mut shape = DXGI_OUTDUPL_POINTER_SHAPE_INFO::default();
        unsafe {
            duplication.GetFramePointerShape(
                buffer.len() as u32,
                buffer.as_mut_ptr().cast(),
                &mut required,
                &mut shape,
            )
        }?;
        let Some((width, height, pixels)) = shape_pixels(&shape, &buffer) else {
            return Ok(());
        };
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
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            ..Default::default()
        };
        let data = D3D11_SUBRESOURCE_DATA {
            pSysMem: pixels.as_ptr().cast(),
            SysMemPitch: width * 4,
            SysMemSlicePitch: 0,
        };
        let mut texture: Option<ID3D11Texture2D> = None;
        let mut view = None;
        unsafe {
            self.device
                .CreateTexture2D(&desc, Some(&data), Some(&mut texture))?;
            let texture = texture.ok_or_else(windows::core::Error::from_thread)?;
            self.device
                .CreateShaderResourceView(&texture, None, Some(&mut view))?;
        }
        self.shape = Some(Shape {
            view: view.ok_or_else(windows::core::Error::from_thread)?,
            width,
            height,
        });
        Ok(())
    }

    pub(crate) fn paint(
        &self,
        target: &ID3D11Texture2D,
        (width, height): (u32, u32),
        (left, top): (u32, u32),
    ) -> windows::core::Result<()> {
        let Some(shape) = self.shape.as_ref().filter(|_| self.visible) else {
            return Ok(());
        };
        self.draw(
            target,
            (width, height),
            (self.position.0 - left as i32, self.position.1 - top as i32),
            (shape.width, shape.height),
            &shape.view,
        )
    }

    pub(crate) fn draw(
        &self,
        target: &ID3D11Texture2D,
        (width, height): (u32, u32),
        (x, y): (i32, i32),
        (shape_width, shape_height): (u32, u32),
        view: &ID3D11ShaderResourceView,
    ) -> windows::core::Result<()> {
        if x + shape_width as i32 <= 0
            || y + shape_height as i32 <= 0
            || x >= width as i32
            || y >= height as i32
        {
            return Ok(());
        }
        let to_x = |px: i32| px as f32 / width as f32 * 2.0 - 1.0;
        let to_y = |py: i32| 1.0 - py as f32 / height as f32 * 2.0;
        let rect = [
            to_x(x),
            to_y(y),
            to_x(x + shape_width as i32),
            to_y(y + shape_height as i32),
        ];
        let mut target_view = None;
        unsafe {
            self.device
                .CreateRenderTargetView(target, None, Some(&mut target_view))?;
            self.context
                .UpdateSubresource(&self.rect, 0, None, rect.as_ptr().cast(), 0, 0);
            self.context.OMSetRenderTargets(Some(&[target_view]), None);
            self.context.OMSetBlendState(&self.blend, None, u32::MAX);
            self.context.RSSetViewports(Some(&[D3D11_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: width as f32,
                Height: height as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            }]));
            self.context.IASetInputLayout(None);
            self.context
                .IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            self.context.VSSetShader(&self.vertex, None);
            self.context
                .VSSetConstantBuffers(0, Some(&[Some(self.rect.clone())]));
            self.context.PSSetShader(&self.pixel, None);
            self.context
                .PSSetShaderResources(0, Some(&[Some(view.clone())]));
            self.context
                .PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            self.context.Draw(4, 0);
            self.context.OMSetRenderTargets(None, None);
            self.context.PSSetShaderResources(0, Some(&[None]));
        }
        Ok(())
    }
}

pub(crate) struct DesktopRotation {
    quad: CursorPainter,
    view: ID3D11ShaderResourceView,
}

impl DesktopRotation {
    pub(crate) fn new(
        device: &ID3D11Device,
        source: &ID3D11Texture2D,
        rotation: windows::Win32::Graphics::Dxgi::Common::DXGI_MODE_ROTATION,
    ) -> windows::core::Result<Self> {
        use windows::Win32::Graphics::Dxgi::Common::*;
        let entry = match rotation {
            DXGI_MODE_ROTATION_IDENTITY => c"copy_bgra",
            DXGI_MODE_ROTATION_ROTATE90 => c"rotate90",
            DXGI_MODE_ROTATION_ROTATE180 => c"rotate180",
            DXGI_MODE_ROTATION_ROTATE270 => c"rotate270",
            _ => return Err(windows::Win32::Graphics::Dxgi::DXGI_ERROR_UNSUPPORTED.into()),
        };
        let mut view = None;
        unsafe { device.CreateShaderResourceView(source, None, Some(&mut view)) }?;
        Ok(Self {
            quad: CursorPainter::with_shader(device, entry, None)?,
            view: view.ok_or_else(windows::core::Error::from_thread)?,
        })
    }

    pub(crate) fn draw(
        &self,
        target: &ID3D11Texture2D,
        size: (u32, u32),
    ) -> windows::core::Result<()> {
        self.quad.draw(target, size, (0, 0), size, &self.view)
    }
}

pub struct LayerPainter {
    quad: CursorPainter,
    layers: Vec<Option<Layer>>,
    writes: usize,
}

struct Layer {
    texture: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    size: (u32, u32),
    written: Vec<u8>,
}

unsafe impl Send for LayerPainter {}

impl LayerPainter {
    pub fn new(device: &ID3D11Device) -> windows::core::Result<Self> {
        Ok(Self {
            quad: CursorPainter::with_shader(device, c"ps_main", Some(D3D11_BLEND_ONE))?,
            layers: Vec::new(),
            writes: 0,
        })
    }

    pub fn paint(
        &mut self,
        target: &ID3D11Texture2D,
        target_size: (u32, u32),
        slot: usize,
        (x, y): (u32, u32),
        (width, height): (u32, u32),
        premultiplied_rgba: &[u8],
    ) -> windows::core::Result<()> {
        let bytes = (width * height * 4) as usize;
        if width == 0 || height == 0 || premultiplied_rgba.len() < bytes {
            return Ok(());
        }
        let picture = &premultiplied_rgba[..bytes];
        if self.layers.len() <= slot {
            self.layers.resize_with(slot + 1, || None);
        }
        if !matches!(&self.layers[slot], Some(layer) if layer.size == (width, height)) {
            self.layers[slot] = Some(self.layer((width, height))?);
        }
        let Some(layer) = self.layers[slot].as_mut() else {
            return Ok(());
        };
        if layer.written != picture {
            unsafe {
                self.quad.context.UpdateSubresource(
                    &layer.texture,
                    0,
                    None,
                    picture.as_ptr().cast(),
                    width * 4,
                    0,
                );
            }
            layer.written.clear();
            layer.written.extend_from_slice(picture);
            self.writes += 1;
        }
        self.quad.draw(
            target,
            target_size,
            (x as i32, y as i32),
            (width, height),
            &layer.view,
        )
    }

    fn layer(&self, (width, height): (u32, u32)) -> windows::core::Result<Layer> {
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
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            ..Default::default()
        };
        let mut texture: Option<ID3D11Texture2D> = None;
        let mut view = None;
        unsafe {
            self.quad
                .device
                .CreateTexture2D(&desc, None, Some(&mut texture))?;
            let texture = texture.ok_or_else(windows::core::Error::from_thread)?;
            crate::keep_resident(&texture);
            self.quad
                .device
                .CreateShaderResourceView(&texture, None, Some(&mut view))?;
            Ok(Layer {
                texture,
                view: view.ok_or_else(windows::core::Error::from_thread)?,
                size: (width, height),
                written: Vec::new(),
            })
        }
    }
}

fn shape_pixels(
    shape: &DXGI_OUTDUPL_POINTER_SHAPE_INFO,
    buffer: &[u8],
) -> Option<(u32, u32, Vec<u8>)> {
    let pitch = shape.Pitch as usize;
    let width = shape.Width;
    let kind = shape.Type as i32;
    if kind == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME.0 {
        let height = shape.Height / 2;
        let bit = |row: usize, column: usize| {
            buffer
                .get(row * pitch + column / 8)
                .is_some_and(|byte| byte & (0x80 >> (column % 8)) != 0)
        };
        let mut pixels = Vec::with_capacity((width * height * 4) as usize);
        for row in 0..height as usize {
            for column in 0..width as usize {
                let and = bit(row, column);
                let xor = bit(row + height as usize, column);
                pixels.extend_from_slice(match (and, xor) {
                    (false, false) => &[0, 0, 0, 255],
                    (true, false) => &[0, 0, 0, 0],
                    _ => &[255, 255, 255, 255],
                });
            }
        }
        return Some((width, height, pixels));
    }
    let color = kind == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR.0;
    let masked = kind == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR.0;
    if !color && !masked {
        return None;
    }
    let height = shape.Height;
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for row in 0..height as usize {
        for column in 0..width as usize {
            let at = row * pitch + column * 4;
            let [b, g, r, a] = buffer.get(at..at + 4)?.try_into().ok()?;
            let alpha = match (masked, a) {
                (false, a) => a,
                (true, 0) => 255,
                (true, _) if r | g | b == 0 => 0,
                (true, _) => 255,
            };
            pixels.extend_from_slice(&[r, g, b, alpha]);
        }
    }
    Some((width, height, pixels))
}

fn compile(entry: &std::ffi::CStr, target: &std::ffi::CStr) -> windows::core::Result<ID3DBlob> {
    let mut code = None;
    unsafe {
        D3DCompile(
            SHADER.as_ptr().cast(),
            SHADER.len(),
            None,
            None,
            None,
            PCSTR(entry.as_ptr().cast()),
            PCSTR(target.as_ptr().cast()),
            0,
            0,
            &mut code,
            None,
        )
    }?;
    code.ok_or_else(windows::core::Error::from_thread)
}

fn blob(code: &ID3DBlob) -> &[u8] {
    unsafe { std::slice::from_raw_parts(code.GetBufferPointer().cast(), code.GetBufferSize()) }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use windows::Win32::{
        Foundation::HMODULE,
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::{
                D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_USAGE_STAGING,
                D3D11CreateDevice,
            },
        },
    };

    fn texture(
        device: &ID3D11Device,
        size: u32,
        bind: u32,
        pixel: Option<[u8; 4]>,
    ) -> ID3D11Texture2D {
        let pixels: Vec<u8> = pixel
            .unwrap_or([0, 0, 0, 255])
            .repeat((size * size) as usize);
        let desc = D3D11_TEXTURE2D_DESC {
            Width: size,
            Height: size,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: bind,
            ..Default::default()
        };
        let data = D3D11_SUBRESOURCE_DATA {
            pSysMem: pixels.as_ptr().cast(),
            SysMemPitch: size * 4,
            SysMemSlicePitch: 0,
        };
        let mut texture = None;
        unsafe { device.CreateTexture2D(&desc, Some(&data), Some(&mut texture)) }.unwrap();
        texture.unwrap()
    }

    fn read(device: &ID3D11Device, source: &ID3D11Texture2D, size: u32) -> Vec<u8> {
        read_rect(device, source, size, size)
    }

    pub(crate) fn read_rect(
        device: &ID3D11Device,
        source: &ID3D11Texture2D,
        width: u32,
        height: u32,
    ) -> Vec<u8> {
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
            Usage: D3D11_USAGE_STAGING,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..Default::default()
        };
        let mut staging = None;
        unsafe { device.CreateTexture2D(&desc, None, Some(&mut staging)) }.unwrap();
        let staging = staging.unwrap();
        let context = unsafe { device.GetImmediateContext() }.unwrap();
        unsafe {
            context.CopyResource(&staging, source);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .unwrap();
            let mut out = Vec::new();
            for row in 0..height as usize {
                let start = (mapped.pData as *const u8).add(row * mapped.RowPitch as usize);
                out.extend_from_slice(std::slice::from_raw_parts(start, width as usize * 4));
            }
            context.Unmap(&staging, 0);
            out
        }
    }

    pub(crate) fn red_cursor(device: &ID3D11Device, position: (i32, i32)) -> CursorPainter {
        let mut painter = CursorPainter::new(device).unwrap();
        let shape = texture(
            device,
            2,
            D3D11_BIND_SHADER_RESOURCE.0 as u32,
            Some([255, 0, 0, 255]),
        );
        let mut view = None;
        unsafe { device.CreateShaderResourceView(&shape, None, Some(&mut view)) }.unwrap();
        painter.shape = Some(Shape {
            view: view.unwrap(),
            width: 2,
            height: 2,
        });
        painter.visible = true;
        painter.position = position;
        painter
    }

    #[test]
    fn the_cursor_is_drawn_where_the_pointer_is_inside_the_cropped_frame() {
        let mut device = None;
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )
        }
        .unwrap();
        let device = device.unwrap();
        let painter = red_cursor(&device, (103, 51));
        let frame = texture(&device, 8, D3D11_BIND_RENDER_TARGET.0 as u32, None);
        painter.paint(&frame, (8, 8), (100, 50)).unwrap();
        let pixels = read(&device, &frame, 8);
        let at = |x: usize, y: usize| &pixels[(y * 8 + x) * 4..(y * 8 + x) * 4 + 4];
        assert_eq!(at(3, 1), &[255, 0, 0, 255]);
        assert_eq!(at(4, 2), &[255, 0, 0, 255]);
        assert_eq!(at(2, 1), &[0, 0, 0, 255]);
        assert_eq!(at(5, 3), &[0, 0, 0, 255]);
    }

    #[test]
    fn a_premultiplied_overlay_layer_is_blended_onto_the_frame_where_it_belongs() {
        let mut device = None;
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )
        }
        .unwrap();
        let device = device.unwrap();
        let mut painter = LayerPainter::new(&device).unwrap();
        let frame = texture(
            &device,
            8,
            D3D11_BIND_RENDER_TARGET.0 as u32,
            Some([0, 0, 200, 255]),
        );
        let layer = [
            255, 0, 0, 255, 0, 0, 0, 0, //
            0, 128, 0, 128, 255, 255, 255, 255,
        ];
        painter
            .paint(&frame, (8, 8), 0, (2, 3), (2, 2), &layer)
            .unwrap();
        let pixels = read(&device, &frame, 8);
        let at = |x: usize, y: usize| pixels[(y * 8 + x) * 4..(y * 8 + x) * 4 + 4].to_vec();
        assert_eq!(at(2, 3), [255, 0, 0, 255]);
        assert_eq!(at(3, 3), [0, 0, 200, 255]);
        let half = at(2, 4);
        assert!(
            half[0] == 0 && half[1].abs_diff(128) <= 1 && half[2].abs_diff(100) <= 1,
            "{half:?}"
        );
        assert_eq!(at(3, 4), [255, 255, 255, 255]);
        assert_eq!(at(1, 3), [0, 0, 200, 255]);
        assert_eq!(at(4, 4), [0, 0, 200, 255]);
    }

    #[test]
    fn an_unchanged_overlay_layer_is_written_to_the_gpu_only_once_like_obs_input_overlay() {
        let mut device = None;
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )
        }
        .unwrap();
        let device = device.unwrap();
        let mut painter = LayerPainter::new(&device).unwrap();
        let frame = texture(
            &device,
            8,
            D3D11_BIND_RENDER_TARGET.0 as u32,
            Some([0, 0, 200, 255]),
        );
        let keys = [255u8; 2 * 2 * 4];
        let click = [128u8; 3 * 3 * 4];
        for _ in 0..5 {
            painter
                .paint(&frame, (8, 8), 0, (0, 0), (2, 2), &keys)
                .unwrap();
            painter
                .paint(&frame, (8, 8), 1, (4, 4), (3, 3), &click)
                .unwrap();
        }
        assert_eq!(painter.writes, 2);
        let pressed = [64u8; 2 * 2 * 4];
        painter
            .paint(&frame, (8, 8), 0, (0, 0), (2, 2), &pressed)
            .unwrap();
        assert_eq!(painter.writes, 3);
    }

    #[test]
    fn a_monochrome_cursor_turns_into_opaque_black_and_white_with_a_clear_background() {
        let shape = DXGI_OUTDUPL_POINTER_SHAPE_INFO {
            Type: DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME.0 as u32,
            Width: 8,
            Height: 2,
            Pitch: 1,
            ..Default::default()
        };
        let (width, height, pixels) = shape_pixels(&shape, &[0b0011_1111, 0b0101_0000]).unwrap();
        assert_eq!((width, height), (8, 1));
        assert_eq!(&pixels[0..4], &[0, 0, 0, 255]);
        assert_eq!(&pixels[4..8], &[255, 255, 255, 255]);
        assert_eq!(&pixels[8..12], &[0, 0, 0, 0]);
        assert_eq!(&pixels[12..16], &[255, 255, 255, 255]);
    }

    #[test]
    fn a_color_cursor_keeps_its_alpha_and_swaps_to_rgba() {
        let shape = DXGI_OUTDUPL_POINTER_SHAPE_INFO {
            Type: DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR.0 as u32,
            Width: 1,
            Height: 1,
            Pitch: 4,
            ..Default::default()
        };
        let (_, _, pixels) = shape_pixels(&shape, &[10, 20, 30, 128]).unwrap();
        assert_eq!(pixels, vec![30, 20, 10, 128]);
    }
}
