use std::collections::HashMap;

use windows::{
    Win32::Graphics::{
        Direct3D::{D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST, Fxc::D3DCompile, ID3DBlob},
        Direct3D11::{
            D3D11_BIND_CONSTANT_BUFFER, D3D11_BOX, D3D11_BUFFER_DESC, D3D11_COMPARISON_NEVER,
            D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_RENDER_TARGET_VIEW_DESC,
            D3D11_RENDER_TARGET_VIEW_DESC_0, D3D11_RTV_DIMENSION_TEXTURE2DARRAY,
            D3D11_SAMPLER_DESC, D3D11_TEX2D_ARRAY_RTV, D3D11_TEXTURE_ADDRESS_CLAMP,
            D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_VIEWPORT, ID3D11Buffer, ID3D11Device,
            ID3D11DeviceContext, ID3D11PixelShader, ID3D11RenderTargetView, ID3D11SamplerState,
            ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
        },
        Dxgi::Common::{DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R8G8_UNORM},
    },
    core::{Interface, PCSTR},
};

const SHADER: &str = r#"
cbuffer Source : register(b0) { float2 uv_scale; float2 unused; };
Texture2D source_texture : register(t0);
SamplerState source_sampler : register(s0);
struct Vertex { float4 position : SV_Position; float2 uv : TEXCOORD0; };
Vertex vs_main(uint id : SV_VertexID) {
    float2 t = float2((id << 1) & 2, id & 2);
    Vertex v;
    v.position = float4(t * float2(2, -2) + float2(-1, 1), 0, 1);
    v.uv = t * uv_scale;
    return v;
}
float ps_luma(Vertex v) : SV_Target {
    float3 c = source_texture.Sample(source_sampler, v.uv).rgb;
    return 0.0625 + dot(c, float3(0.182586, 0.614231, 0.062007));
}
float2 ps_chroma(Vertex v) : SV_Target {
    float3 c = source_texture.Sample(source_sampler, v.uv).rgb;
    return float2(
        0.5 + dot(c, float3(-0.100644, -0.338572, 0.439216)),
        0.5 + dot(c, float3(0.439216, -0.398942, -0.040274)));
}
"#;

const MAX_CACHED_VIEWS: usize = 64;

pub(crate) struct ShaderNv12 {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    vertex: ID3D11VertexShader,
    luma: ID3D11PixelShader,
    chroma: ID3D11PixelShader,
    sampler: ID3D11SamplerState,
    source: ID3D11Buffer,
    output_size: (u32, u32),
    inputs: HashMap<usize, ID3D11ShaderResourceView>,
    outputs: HashMap<(usize, u32), (ID3D11RenderTargetView, ID3D11RenderTargetView)>,
}

impl ShaderNv12 {
    pub(crate) fn new(
        device: &ID3D11Device,
        output_size: (u32, u32),
    ) -> windows::core::Result<Self> {
        let context = unsafe { device.GetImmediateContext() }?;
        let mut vertex = None;
        let mut luma = None;
        let mut chroma = None;
        let mut sampler = None;
        let mut source = None;
        unsafe {
            device.CreateVertexShader(
                bytes(&compile(c"vs_main", c"vs_5_0")?),
                None,
                Some(&mut vertex),
            )?;
            device.CreatePixelShader(
                bytes(&compile(c"ps_luma", c"ps_5_0")?),
                None,
                Some(&mut luma),
            )?;
            device.CreatePixelShader(
                bytes(&compile(c"ps_chroma", c"ps_5_0")?),
                None,
                Some(&mut chroma),
            )?;
            device.CreateSamplerState(
                &D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    ComparisonFunc: D3D11_COMPARISON_NEVER,
                    MaxLOD: f32::MAX,
                    ..Default::default()
                },
                Some(&mut sampler),
            )?;
            device.CreateBuffer(
                &D3D11_BUFFER_DESC {
                    ByteWidth: 16,
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut source),
            )?;
        }
        let missing = windows::core::Error::from_thread;
        Ok(Self {
            device: device.clone(),
            context,
            vertex: vertex.ok_or_else(missing)?,
            luma: luma.ok_or_else(missing)?,
            chroma: chroma.ok_or_else(missing)?,
            sampler: sampler.ok_or_else(missing)?,
            source: source.ok_or_else(missing)?,
            output_size,
            inputs: HashMap::new(),
            outputs: HashMap::new(),
        })
    }

    pub(crate) fn convert(
        &mut self,
        texture: &ID3D11Texture2D,
        area: D3D11_BOX,
        surface: &ID3D11Texture2D,
        index: u32,
    ) -> windows::core::Result<()> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { texture.GetDesc(&mut desc) };
        let scale = [
            (area.right - area.left) as f32 / desc.Width as f32,
            (area.bottom - area.top) as f32 / desc.Height as f32,
            0.0,
            0.0,
        ];
        let input = self.input(texture)?;
        let (luma_view, chroma_view) = self.output(surface, index)?;
        let (width, height) = self.output_size;
        unsafe {
            let context = &self.context;
            context.UpdateSubresource(&self.source, 0, None, scale.as_ptr().cast(), 0, 0);
            context.IASetInputLayout(None);
            context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            context.VSSetShader(&self.vertex, None);
            context.VSSetConstantBuffers(0, Some(&[Some(self.source.clone())]));
            context.PSSetShaderResources(0, Some(&[Some(input)]));
            context.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            context.OMSetBlendState(None, None, u32::MAX);
            for (view, shader, divisor) in
                [(luma_view, &self.luma, 1), (chroma_view, &self.chroma, 2)]
            {
                context.OMSetRenderTargets(Some(&[Some(view)]), None);
                context.RSSetViewports(Some(&[D3D11_VIEWPORT {
                    TopLeftX: 0.0,
                    TopLeftY: 0.0,
                    Width: (width / divisor) as f32,
                    Height: (height / divisor) as f32,
                    MinDepth: 0.0,
                    MaxDepth: 1.0,
                }]));
                context.PSSetShader(shader, None);
                context.Draw(3, 0);
            }
            context.OMSetRenderTargets(None, None);
            context.PSSetShaderResources(0, Some(&[None]));
        }
        Ok(())
    }

    fn input(
        &mut self,
        texture: &ID3D11Texture2D,
    ) -> windows::core::Result<ID3D11ShaderResourceView> {
        let key = texture.as_raw() as usize;
        if let Some(view) = self.inputs.get(&key) {
            return Ok(view.clone());
        }
        if self.inputs.len() >= MAX_CACHED_VIEWS {
            self.inputs.clear();
        }
        let mut view = None;
        unsafe {
            self.device
                .CreateShaderResourceView(texture, None, Some(&mut view))
        }?;
        let view = view.ok_or_else(windows::core::Error::from_thread)?;
        self.inputs.insert(key, view.clone());
        Ok(view)
    }

    fn output(
        &mut self,
        surface: &ID3D11Texture2D,
        index: u32,
    ) -> windows::core::Result<(ID3D11RenderTargetView, ID3D11RenderTargetView)> {
        let key = (surface.as_raw() as usize, index);
        if let Some(views) = self.outputs.get(&key) {
            return Ok(views.clone());
        }
        if self.outputs.len() >= MAX_CACHED_VIEWS {
            self.outputs.clear();
        }
        let plane = |format| -> windows::core::Result<ID3D11RenderTargetView> {
            let desc = D3D11_RENDER_TARGET_VIEW_DESC {
                Format: format,
                ViewDimension: D3D11_RTV_DIMENSION_TEXTURE2DARRAY,
                Anonymous: D3D11_RENDER_TARGET_VIEW_DESC_0 {
                    Texture2DArray: D3D11_TEX2D_ARRAY_RTV {
                        MipSlice: 0,
                        FirstArraySlice: index,
                        ArraySize: 1,
                    },
                },
            };
            let mut view = None;
            unsafe {
                self.device
                    .CreateRenderTargetView(surface, Some(&desc), Some(&mut view))
            }?;
            view.ok_or_else(windows::core::Error::from_thread)
        };
        let views = (plane(DXGI_FORMAT_R8_UNORM)?, plane(DXGI_FORMAT_R8G8_UNORM)?);
        self.outputs.insert(key, views.clone());
        Ok(views)
    }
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

fn bytes(code: &ID3DBlob) -> &[u8] {
    unsafe { std::slice::from_raw_parts(code.GetBufferPointer().cast(), code.GetBufferSize()) }
}
