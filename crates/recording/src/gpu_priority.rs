use windows::{
    Wdk::Graphics::Direct3D::{
        D3DKMT_CLOSEADAPTER, D3DKMT_OPENADAPTERFROMLUID, D3DKMT_QUERYADAPTERINFO,
        D3DKMT_SCHEDULINGPRIORITYCLASS, D3DKMT_SCHEDULINGPRIORITYCLASS_HIGH,
        D3DKMT_SCHEDULINGPRIORITYCLASS_REALTIME, D3DKMT_WDDM_2_7_CAPS, D3DKMTCloseAdapter,
        D3DKMTOpenAdapterFromLuid, D3DKMTQueryAdapterInfo, D3DKMTSetProcessSchedulingPriorityClass,
        KMTQAITYPE_WDDM_2_7_CAPS,
    },
    Win32::{
        Foundation::LUID,
        Graphics::{
            Direct3D11::ID3D11Device,
            Dxgi::{DXGI_ADAPTER_DESC, IDXGIDevice, IDXGIDevice1},
        },
        System::Threading::GetCurrentProcess,
    },
    core::Interface,
};

const INTEL: u32 = 0x8086;
const HIGHEST_THREAD_PRIORITY: i32 = 7;
const HARDWARE_SCHEDULING_ENABLED: u32 = 1 << 1;

pub fn priority_class(hardware_scheduling: bool) -> D3DKMT_SCHEDULINGPRIORITYCLASS {
    if hardware_scheduling {
        D3DKMT_SCHEDULINGPRIORITYCLASS_HIGH
    } else {
        D3DKMT_SCHEDULINGPRIORITYCLASS_REALTIME
    }
}

pub const MAXIMUM_FRAME_LATENCY: u32 = 16;

pub fn raise_for(engine: crate::capture_engine::CaptureEngine, device: &ID3D11Device) {
    if engine == crate::capture_engine::CaptureEngine::Classic {
        return;
    }
    if let Ok(dxgi) = device.cast::<IDXGIDevice1>() {
        match unsafe { dxgi.SetMaximumFrameLatency(MAXIMUM_FRAME_LATENCY) } {
            Ok(()) => tracing::info!(MAXIMUM_FRAME_LATENCY, "raised the GPU frame queue"),
            Err(error) => tracing::info!(?error, "GPU frame queue unchanged"),
        }
    }
    let Ok(dxgi) = device.cast::<IDXGIDevice>() else {
        return;
    };
    let Ok(desc) = (unsafe { dxgi.GetAdapter() }).and_then(|adapter| unsafe { adapter.GetDesc() })
    else {
        return;
    };
    if desc.VendorId == INTEL {
        return;
    }
    let hardware_scheduling = hardware_scheduling(&desc);
    let mut class = priority_class(hardware_scheduling);
    let mut status = unsafe { D3DKMTSetProcessSchedulingPriorityClass(GetCurrentProcess(), class) };
    if status.is_err() && class != D3DKMT_SCHEDULINGPRIORITYCLASS_HIGH {
        class = D3DKMT_SCHEDULINGPRIORITYCLASS_HIGH;
        status = unsafe { D3DKMTSetProcessSchedulingPriorityClass(GetCurrentProcess(), class) };
    }
    if status.is_err() {
        tracing::info!(
            ?status,
            hardware_scheduling,
            "GPU scheduling priority unchanged"
        );
        return;
    }
    match unsafe { dxgi.SetGPUThreadPriority(HIGHEST_THREAD_PRIORITY) } {
        Ok(()) => tracing::info!(hardware_scheduling, class = class.0, "raised GPU priority"),
        Err(error) => tracing::info!(?error, "GPU thread priority unchanged"),
    }
}

fn hardware_scheduling(desc: &DXGI_ADAPTER_DESC) -> bool {
    let mut open = D3DKMT_OPENADAPTERFROMLUID {
        AdapterLuid: LUID {
            LowPart: desc.AdapterLuid.LowPart,
            HighPart: desc.AdapterLuid.HighPart,
        },
        hAdapter: 0,
    };
    if unsafe { D3DKMTOpenAdapterFromLuid(&mut open) }.is_err() {
        return false;
    }
    let mut caps = D3DKMT_WDDM_2_7_CAPS::default();
    let mut query = D3DKMT_QUERYADAPTERINFO {
        hAdapter: open.hAdapter,
        Type: KMTQAITYPE_WDDM_2_7_CAPS,
        pPrivateDriverData: (&raw mut caps).cast(),
        PrivateDriverDataSize: std::mem::size_of::<D3DKMT_WDDM_2_7_CAPS>() as u32,
    };
    let queried = unsafe { D3DKMTQueryAdapterInfo(&mut query) }.is_ok();
    let close = D3DKMT_CLOSEADAPTER {
        hAdapter: open.hAdapter,
    };
    let _ = unsafe { D3DKMTCloseAdapter(&close) };
    queried && unsafe { caps.Anonymous.Value } & HARDWARE_SCHEDULING_ENABLED != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_raised_device_queues_sixteen_frames_like_obs_so_a_saturated_gpu_does_not_block_each_frame()
    {
        let device = crate::capture_pipeline::create_d3d_device(
            crate::capture_engine::CaptureEngine::Smooth,
        )
        .unwrap();
        let latency = unsafe {
            device
                .cast::<IDXGIDevice1>()
                .unwrap()
                .GetMaximumFrameLatency()
        }
        .unwrap();
        assert_eq!(latency, MAXIMUM_FRAME_LATENCY);
    }

    #[test]
    fn classic_capture_leaves_the_device_as_upstream_created_it() {
        use windows::Win32::Graphics::{
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::{D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice},
        };
        let mut device = None;
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                Default::default(),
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
        raise_for(crate::capture_engine::CaptureEngine::Classic, &device);
        let latency = unsafe {
            device
                .cast::<IDXGIDevice1>()
                .unwrap()
                .GetMaximumFrameLatency()
        }
        .unwrap();
        assert_ne!(latency, MAXIMUM_FRAME_LATENCY);
    }

    #[test]
    fn hardware_scheduling_takes_high_and_the_legacy_scheduler_takes_realtime() {
        assert_eq!(priority_class(true), D3DKMT_SCHEDULINGPRIORITYCLASS_HIGH);
        assert_eq!(
            priority_class(false),
            D3DKMT_SCHEDULINGPRIORITYCLASS_REALTIME
        );
    }

    #[test]
    fn raising_the_capture_device_keeps_it_usable() {
        let device = crate::capture_pipeline::create_d3d_device(
            crate::capture_engine::CaptureEngine::Smooth,
        )
        .unwrap();
        let context = unsafe { device.GetImmediateContext() }.unwrap();
        unsafe { context.Flush() };
    }
}
