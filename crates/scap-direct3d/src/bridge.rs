use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicU64, Ordering},
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, GENERIC_ALL, HANDLE, HMODULE},
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_UNKNOWN,
            Direct3D11::{
                D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BOX,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_FENCE_FLAG_SHARED,
                D3D11_RESOURCE_MISC_SHARED, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC,
                D3D11_USAGE_DEFAULT, D3D11CreateDevice, ID3D11Device, ID3D11Device5,
                ID3D11DeviceContext4, ID3D11Fence, ID3D11Multithread,
                ID3D11Texture2D,
            },
            Dxgi::{Common::DXGI_SAMPLE_DESC, IDXGIDevice, IDXGIDevice1, IDXGIResource},
        },
    },
    core::Interface,
};

use crate::PixelFormat;

pub(crate) struct Slot {
    pub(crate) capture: ID3D11Texture2D,
    pub(crate) consumer: ID3D11Texture2D,
    pub(crate) ready_at: u64,
    width: u32,
    height: u32,
    released_at: u64,
}

pub(crate) struct Bridge {
    pub(crate) capture_device: ID3D11Device,
    capture_context: ID3D11DeviceContext4,
    consumer_device: ID3D11Device,
    consumer_context: ID3D11DeviceContext4,
    ready_on_capture: ID3D11Fence,
    ready_on_consumer: ID3D11Fence,
    back_on_capture: ID3D11Fence,
    back_on_consumer: ID3D11Fence,
    ready: AtomicU64,
    back: AtomicU64,
    free: Mutex<Vec<Slot>>,
    pixel_format: PixelFormat,
}

unsafe impl Send for Bridge {}
unsafe impl Sync for Bridge {}

impl Bridge {
    pub(crate) fn new(
        consumer_device: &ID3D11Device,
        pixel_format: PixelFormat,
    ) -> windows::core::Result<Arc<Self>> {
        let adapter = unsafe { consumer_device.cast::<IDXGIDevice>()?.GetAdapter() }?;
        let mut capture_device = None;
        unsafe {
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut capture_device),
                None,
                None,
            )
        }?;
        let capture_device = capture_device.ok_or_else(windows::core::Error::from_thread)?;
        for device in [&capture_device, consumer_device] {
            if let Ok(multithread) = device.cast::<ID3D11Multithread>() {
                unsafe {
                    let _ = multithread.SetMultithreadProtected(true);
                }
            }
        }
        if let Ok(dxgi) = capture_device.cast::<IDXGIDevice1>() {
            let _ = unsafe { dxgi.SetGPUThreadPriority(7) };
            let _ = unsafe { dxgi.SetMaximumFrameLatency(16) };
        }
        let capture_context: ID3D11DeviceContext4 =
            unsafe { capture_device.GetImmediateContext() }?.cast()?;
        let consumer_context: ID3D11DeviceContext4 =
            unsafe { consumer_device.GetImmediateContext() }?.cast()?;
        let (ready_on_capture, ready_on_consumer) =
            shared_fence(&capture_device.cast()?, &consumer_device.cast()?)?;
        let (back_on_consumer, back_on_capture) =
            shared_fence(&consumer_device.cast()?, &capture_device.cast()?)?;
        Ok(Arc::new(Self {
            capture_device,
            capture_context,
            consumer_device: consumer_device.clone(),
            consumer_context,
            ready_on_capture,
            ready_on_consumer,
            back_on_capture,
            back_on_consumer,
            ready: AtomicU64::new(0),
            back: AtomicU64::new(0),
            free: Mutex::new(Vec::new()),
            pixel_format,
        }))
    }

    pub(crate) fn hand_over(
        &self,
        source: &ID3D11Texture2D,
        region: D3D11_BOX,
    ) -> windows::core::Result<Slot> {
        self.hand_over_painted(source, region, |_| Ok(()))
    }

    pub(crate) fn hand_over_painted(
        &self,
        source: &ID3D11Texture2D,
        region: D3D11_BOX,
        paint: impl FnOnce(&ID3D11Texture2D) -> windows::core::Result<()>,
    ) -> windows::core::Result<Slot> {
        let width = region.right - region.left;
        let height = region.bottom - region.top;
        let mut slot = self.take(width, height)?;
        unsafe {
            if slot.released_at > 0 {
                self.capture_context
                    .Wait(&self.back_on_capture, slot.released_at)?;
            }
            self.capture_context.CopySubresourceRegion(
                &slot.capture,
                0,
                0,
                0,
                0,
                source,
                0,
                Some(&region),
            );
            if let Err(error) = paint(&slot.capture) {
                tracing::warn!(%error, "Could not draw the cursor");
            }
            let value = self.ready.fetch_add(1, Ordering::SeqCst) + 1;
            self.capture_context.Signal(&self.ready_on_capture, value)?;
            self.capture_context.Flush();
            slot.ready_at = value;
        }
        Ok(slot)
    }

    pub(crate) fn wait_ready(&self, value: u64) -> windows::core::Result<()> {
        unsafe { self.consumer_context.Wait(&self.ready_on_consumer, value) }
    }

    pub(crate) fn give_back(&self, mut slot: Slot) {
        let value = self.back.fetch_add(1, Ordering::SeqCst) + 1;
        if unsafe { self.consumer_context.Signal(&self.back_on_consumer, value) }.is_ok() {
            unsafe { self.consumer_context.Flush() };
            slot.released_at = value;
            self.free
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(slot);
        }
    }

    pub(crate) fn private_texture(
        &self,
        (width, height): (u32, u32),
    ) -> windows::core::Result<ID3D11Texture2D> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: self.pixel_format.as_dxgi(),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut texture = None;
        unsafe {
            self.capture_device
                .CreateTexture2D(&desc, None, Some(&mut texture))
        }?;
        let texture = texture.ok_or_else(windows::core::Error::from_thread)?;
        crate::keep_resident(&texture);
        Ok(texture)
    }

    fn take(&self, width: u32, height: u32) -> windows::core::Result<Slot> {
        let mut free = self.free.lock().unwrap_or_else(PoisonError::into_inner);
        free.retain(|slot| slot.width == width && slot.height == height);
        if let Some(slot) = free.pop() {
            return Ok(slot);
        }
        drop(free);
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: self.pixel_format.as_dxgi(),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            CPUAccessFlags: 0,
            MiscFlags: D3D11_RESOURCE_MISC_SHARED.0 as u32,
        };
        let mut capture = None;
        unsafe {
            self.capture_device
                .CreateTexture2D(&desc, None, Some(&mut capture))
        }?;
        let capture = capture.ok_or_else(windows::core::Error::from_thread)?;
        crate::keep_resident(&capture);
        let handle = unsafe { capture.cast::<IDXGIResource>()?.GetSharedHandle() }?;
        let mut consumer: Option<ID3D11Texture2D> = None;
        unsafe {
            self.consumer_device
                .OpenSharedResource(handle, &mut consumer)
        }?;
        Ok(Slot {
            capture,
            consumer: consumer.ok_or_else(windows::core::Error::from_thread)?,
            ready_at: 0,
            width,
            height,
            released_at: 0,
        })
    }
}

fn shared_fence(
    owner: &ID3D11Device5,
    other: &ID3D11Device5,
) -> windows::core::Result<(ID3D11Fence, ID3D11Fence)> {
    let mut fence: Option<ID3D11Fence> = None;
    unsafe { owner.CreateFence(0, D3D11_FENCE_FLAG_SHARED, &mut fence) }?;
    let fence = fence.ok_or_else(windows::core::Error::from_thread)?;
    let handle: HANDLE = unsafe { fence.CreateSharedHandle(None, GENERIC_ALL.0, None) }?;
    let mut opened: Option<ID3D11Fence> = None;
    let result = unsafe { other.OpenSharedFence(handle, &mut opened) };
    unsafe {
        let _ = CloseHandle(handle);
    }
    result?;
    Ok((fence, opened.ok_or_else(windows::core::Error::from_thread)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::{
        Direct3D::D3D_DRIVER_TYPE_HARDWARE,
        Direct3D11::{
            D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
            D3D11_SUBRESOURCE_DATA, D3D11_USAGE_STAGING,
        },
    };

    const SIZE: u32 = 64;

    fn device() -> ID3D11Device {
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
        device.unwrap()
    }

    fn solid(device: &ID3D11Device, pixel: u32) -> ID3D11Texture2D {
        let pixels = vec![pixel; (SIZE * SIZE) as usize];
        let desc = D3D11_TEXTURE2D_DESC {
            Width: SIZE,
            Height: SIZE,
            MipLevels: 1,
            ArraySize: 1,
            Format: PixelFormat::R8G8B8A8Unorm.as_dxgi(),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let data = D3D11_SUBRESOURCE_DATA {
            pSysMem: pixels.as_ptr().cast(),
            SysMemPitch: SIZE * 4,
            SysMemSlicePitch: 0,
        };
        let mut texture = None;
        unsafe { device.CreateTexture2D(&desc, Some(&data), Some(&mut texture)) }.unwrap();
        texture.unwrap()
    }

    fn first_pixel(device: &ID3D11Device, texture: &ID3D11Texture2D) -> u32 {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: SIZE,
            Height: SIZE,
            MipLevels: 1,
            ArraySize: 1,
            Format: PixelFormat::R8G8B8A8Unorm.as_dxgi(),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut staging = None;
        unsafe { device.CreateTexture2D(&desc, None, Some(&mut staging)) }.unwrap();
        let staging = staging.unwrap();
        let context = unsafe { device.GetImmediateContext() }.unwrap();
        unsafe {
            context.CopyResource(&staging, texture);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .unwrap();
            let pixel = *(mapped.pData as *const u32);
            context.Unmap(&staging, 0);
            pixel
        }
    }

    #[test]
    fn frames_copied_on_the_capture_device_reach_the_encoder_device_and_a_held_one_is_not_overwritten()
     {
        let consumer = device();
        let bridge = Bridge::new(&consumer, PixelFormat::R8G8B8A8Unorm).unwrap();
        let whole = D3D11_BOX {
            left: 0,
            top: 0,
            right: SIZE,
            bottom: SIZE,
            front: 0,
            back: 1,
        };
        let red = solid(&bridge.capture_device, 0xff0000ff);
        let held = bridge.hand_over(&red, whole).unwrap();
        let green = solid(&bridge.capture_device, 0xff00ff00);
        let next = bridge.hand_over(&green, whole).unwrap();
        bridge.wait_ready(held.ready_at).unwrap();
        bridge.wait_ready(next.ready_at).unwrap();
        assert_eq!(first_pixel(&consumer, &held.consumer), 0xff0000ff);
        assert_eq!(first_pixel(&consumer, &next.consumer), 0xff00ff00);
        bridge.give_back(held);
        let blue = solid(&bridge.capture_device, 0xffff0000);
        let reused = bridge.hand_over(&blue, whole).unwrap();
        bridge.wait_ready(reused.ready_at).unwrap();
        assert_eq!(first_pixel(&consumer, &reused.consumer), 0xffff0000);
        assert_eq!(first_pixel(&consumer, &next.consumer), 0xff00ff00);
    }
}
