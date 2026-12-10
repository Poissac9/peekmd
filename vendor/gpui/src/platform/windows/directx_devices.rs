use anyhow::{Context, Result};
use util::ResultExt;
use windows::Win32::{
    Foundation::HMODULE,
    Graphics::{
        Direct3D::{
            D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL, D3D_FEATURE_LEVEL_10_1,
            D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
        },
        Direct3D11::{
            D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_DEBUG,
            D3D11_FEATURE_D3D10_X_HARDWARE_OPTIONS, D3D11_FEATURE_DATA_D3D10_X_HARDWARE_OPTIONS,
            D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext,
        },
        Dxgi::{
            CreateDXGIFactory2, DXGI_CREATE_FACTORY_DEBUG, DXGI_CREATE_FACTORY_FLAGS,
            DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, DXGI_GPU_PREFERENCE_MINIMUM_POWER,
            IDXGIAdapter1, IDXGIFactory6,
        },
    },
};
use windows::core::Interface;

pub(crate) fn try_to_recover_from_device_lost<T>(
    mut f: impl FnMut() -> Result<T>,
    on_success: impl FnOnce(T),
    on_error: impl FnOnce(),
) {
    let result = (0..5).find_map(|i| {
        if i > 0 {
            // Add a small delay before retrying
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        f().log_err()
    });

    if let Some(result) = result {
        on_success(result);
    } else {
        on_error();
    }
}

#[derive(Clone)]
pub(crate) struct DirectXDevices {
    pub(crate) adapter: IDXGIAdapter1,
    pub(crate) dxgi_factory: IDXGIFactory6,
    pub(crate) device: ID3D11Device,
    pub(crate) device_context: ID3D11DeviceContext,
}

/// PeekMD patch ("WARP first frame"): hardware D3D11 device creation costs 50-90 ms on the
/// machines we measured (driver load, power-state wake). WARP, the software rasterizer,
/// is ready in ~20 ms. We start on WARP, create the hardware device on a helper thread, and the
/// vsync thread swaps it in (through the existing device-lost path) right after the first
/// frames. Set PEEKMD_NO_WARP_START=1 to start directly on the hardware device.
pub(crate) static WARP_ACTIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Set while the windows move from the WARP device to the hardware one.
pub(crate) static SWAPPING_TO_HARDWARE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static HW_DEVICES: std::sync::Mutex<Option<DirectXDevices>> = std::sync::Mutex::new(None);

pub(crate) fn take_hardware_devices() -> Option<DirectXDevices> {
    HW_DEVICES.lock().ok()?.take()
}

impl DirectXDevices {
    pub(crate) fn new_fast_start() -> Result<Self> {
        if std::env::var_os("PEEKMD_NO_WARP_START").is_some() {
            return Self::new();
        }
        let warp = (|| -> Result<Self> {
            let debug_layer_available = check_debug_layer_available();
            let dxgi_factory = get_dxgi_factory(debug_layer_available)?;
            let adapter: IDXGIAdapter1 = unsafe { dxgi_factory.EnumWarpAdapter()? };
            let mut context: Option<ID3D11DeviceContext> = None;
            let mut feature_level = D3D_FEATURE_LEVEL::default();
            let device = get_device(&adapter, Some(&mut context), Some(&mut feature_level), debug_layer_available)?;
            Ok(Self { adapter, dxgi_factory, device, device_context: context.unwrap() })
        })();
        match warp {
            Ok(d) => {
                WARP_ACTIVE.store(true, std::sync::atomic::Ordering::Release);
                // Start the hardware device only now: D3D11CreateDevice calls serialize, and
                // the WARP one must not queue behind a slow driver load.
                let _ = std::thread::Builder::new().name("d3d-hw-init".into()).spawn(|| {
                    if let Ok(d) = DirectXDevices::new() {
                        let t = std::time::Instant::now();
                        super::directx_renderer::warm_up_device(&d).log_err();
                        if std::env::var_os("PEEKMD_TRACE_STARTUP").is_some() {
                            eprintln!("[gpui] hardware device warmed up in {:?}", t.elapsed());
                        }
                        if let Ok(mut slot) = HW_DEVICES.lock() {
                            *slot = Some(d);
                        }
                    }
                });
                Ok(d)
            }
            Err(_) => Self::new(),
        }
    }

    pub(crate) fn new() -> Result<Self> {
        let debug_layer_available = check_debug_layer_available();
        let dxgi_factory =
            get_dxgi_factory(debug_layer_available).context("Creating DXGI factory")?;
        // PeekMD patch: create the device once. Upstream probed every adapter with a throwaway
        // D3D11CreateDevice and then created the real one, paying driver init (~50 ms) twice.
        let (adapter, device, device_context) =
            get_adapter_and_device(&dxgi_factory, debug_layer_available)
                .context("Creating Direct3D device")?;
        Ok(Self {
            adapter,
            dxgi_factory,
            device,
            device_context,
        })
    }
}

#[inline]
fn check_debug_layer_available() -> bool {
    #[cfg(debug_assertions)]
    {
        use windows::Win32::Graphics::Dxgi::{DXGIGetDebugInterface1, IDXGIInfoQueue};

        unsafe { DXGIGetDebugInterface1::<IDXGIInfoQueue>(0) }
            .log_err()
            .is_some()
    }
    #[cfg(not(debug_assertions))]
    {
        false
    }
}

#[inline]
fn get_dxgi_factory(debug_layer_available: bool) -> Result<IDXGIFactory6> {
    let factory_flag = if debug_layer_available {
        DXGI_CREATE_FACTORY_DEBUG
    } else {
        #[cfg(debug_assertions)]
        log::warn!(
            "Failed to get DXGI debug interface. DirectX debugging features will be disabled."
        );
        DXGI_CREATE_FACTORY_FLAGS::default()
    };
    unsafe { Ok(CreateDXGIFactory2(factory_flag)?) }
}

fn get_adapter_and_device(
    dxgi_factory: &IDXGIFactory6,
    debug_layer_available: bool,
) -> Result<(IDXGIAdapter1, ID3D11Device, ID3D11DeviceContext)> {
    let mut last_err = None;
    // PeekMD patch: on hybrid-graphics laptops adapter 0 is often the discrete GPU, which sits
    // in a low-power state and takes 50-80 ms to wake for device creation. A text editor wants
    // the integrated GPU (it already drives the panel and is always awake). Set
    // PEEKMD_GPU=high-performance to get the old behaviour.
    let pref = match std::env::var("PEEKMD_GPU").as_deref() {
        Ok("high-performance") => DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE,
        _ => DXGI_GPU_PREFERENCE_MINIMUM_POWER,
    };
    for adapter_index in 0.. {
        let adapter: IDXGIAdapter1 = unsafe {
            match dxgi_factory.EnumAdapterByGpuPreference::<IDXGIAdapter1>(adapter_index, pref) {
                Ok(a) => a,
                Err(_) => dxgi_factory.EnumAdapters(adapter_index)?.cast()?,
            }
        };
        if std::env::var_os("PEEKMD_TRACE_STARTUP").is_some() {
            if let Ok(desc) = unsafe { adapter.GetDesc1() } {
                eprintln!("[gpui] adapter {}: {}", adapter_index, String::from_utf16_lossy(&desc.Description).trim_matches(char::from(0)));
            }
        }
        let mut context: Option<ID3D11DeviceContext> = None;
        let mut feature_level = D3D_FEATURE_LEVEL::default();
        match get_device(
            &adapter,
            Some(&mut context),
            Some(&mut feature_level),
            debug_layer_available,
        ) {
            Ok(device) => return Ok((adapter, device, context.unwrap())),
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap_or_else(|| anyhow::anyhow!("no adapter")))
}

#[allow(dead_code)]
#[inline]
fn get_adapter(dxgi_factory: &IDXGIFactory6, debug_layer_available: bool) -> Result<IDXGIAdapter1> {
    for adapter_index in 0.. {
        let adapter: IDXGIAdapter1 = unsafe { dxgi_factory.EnumAdapters(adapter_index)?.cast()? };
        if let Ok(desc) = unsafe { adapter.GetDesc1() } {
            let gpu_name = String::from_utf16_lossy(&desc.Description)
                .trim_matches(char::from(0))
                .to_string();
            log::info!("Using GPU: {}", gpu_name);
        }
        // Check to see whether the adapter supports Direct3D 11, but don't
        // create the actual device yet.
        if get_device(&adapter, None, None, debug_layer_available)
            .log_err()
            .is_some()
        {
            return Ok(adapter);
        }
    }

    unreachable!()
}

#[inline]
fn get_device(
    adapter: &IDXGIAdapter1,
    context: Option<*mut Option<ID3D11DeviceContext>>,
    feature_level: Option<*mut D3D_FEATURE_LEVEL>,
    debug_layer_available: bool,
) -> Result<ID3D11Device> {
    let mut device: Option<ID3D11Device> = None;
    let device_flags = if debug_layer_available {
        D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_DEBUG
    } else {
        D3D11_CREATE_DEVICE_BGRA_SUPPORT
    };
    unsafe {
        D3D11CreateDevice(
            adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            device_flags,
            // 4x MSAA is required for Direct3D Feature Level 10.1 or better
            Some(&[
                D3D_FEATURE_LEVEL_11_1,
                D3D_FEATURE_LEVEL_11_0,
                D3D_FEATURE_LEVEL_10_1,
            ]),
            D3D11_SDK_VERSION,
            Some(&mut device),
            feature_level,
            context,
        )?;
    }
    let device = device.unwrap();
    let mut data = D3D11_FEATURE_DATA_D3D10_X_HARDWARE_OPTIONS::default();
    unsafe {
        device
            .CheckFeatureSupport(
                D3D11_FEATURE_D3D10_X_HARDWARE_OPTIONS,
                &mut data as *mut _ as _,
                std::mem::size_of::<D3D11_FEATURE_DATA_D3D10_X_HARDWARE_OPTIONS>() as u32,
            )
            .context("Checking GPU device feature support")?;
    }
    if data
        .ComputeShaders_Plus_RawAndStructuredBuffers_Via_Shader_4_x
        .as_bool()
    {
        Ok(device)
    } else {
        Err(anyhow::anyhow!(
            "Required feature StructuredBuffer is not supported by GPU/driver"
        ))
    }
}
