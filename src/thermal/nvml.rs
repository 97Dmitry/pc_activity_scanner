//! Read-only subset of the NVIDIA driver ABI. Bind every channel to the
//! device UUID; adapter indices in other APIs need not match NVML indices.
use super::*;
use libloading::Library;
use std::ffi::{CStr, c_void};

type Device = *mut c_void;
type Control = unsafe extern "C" fn() -> i32;
type Scalar = unsafe extern "C" fn(Device, *mut u32) -> i32;
type Indexed = unsafe extern "C" fn(Device, u32, *mut u32) -> i32;
type Mask = unsafe extern "C" fn(Device, *mut u64) -> i32;
type Text = unsafe extern "C" fn(Device, *mut u8, u32) -> i32;
#[repr(C)]
#[derive(Default)]
struct Utilization {
    gpu: u32,
    memory: u32,
}

pub(super) struct Driver {
    lib: Library,
    shutdown: Control,
}
impl Drop for Driver {
    fn drop(&mut self) {
        // Every Driver owns one successful initialization.
        unsafe {
            (self.shutdown)();
        }
    }
}
fn thermal_flags(supported: u64, current: u64) -> Option<bool> {
    const THERMAL: u64 = 0x20 | 0x40;
    if current & THERMAL != 0 {
        Some(true)
    } else if supported & THERMAL == THERMAL {
        Some(false)
    } else {
        None
    }
}
impl Driver {
    pub(super) fn open() -> Option<Self> {
        // Only load from system driver locations, never from the working directory.
        unsafe {
            #[cfg(target_os = "linux")]
            let lib = [
                "/usr/lib/x86_64-linux-gnu/libnvidia-ml.so.1",
                "/usr/lib64/libnvidia-ml.so.1",
                "/usr/lib/libnvidia-ml.so.1",
                "/usr/lib/wsl/lib/libnvidia-ml.so.1",
            ]
            .iter()
            .find_map(|p| Library::new(p).ok())?;
            #[cfg(target_os = "windows")]
            let lib: Library = libloading::os::windows::Library::load_with_flags("nvml.dll", 0x800)
                .ok()?
                .into();
            let shutdown = *lib.get::<Control>(b"nvmlShutdown").ok()?;
            if lib.get::<Control>(b"nvmlInit_v2").ok()?() != 0 {
                return None;
            }
            Some(Self { lib, shutdown })
        }
    }
    pub(super) fn sample(&self, out: &mut Batch) -> Option<()> {
        // NVML functions are synchronous. Outputs have the exact C layout,
        // are initialized, and are consumed only after NVML_SUCCESS.
        unsafe {
            let count = self
                .lib
                .get::<unsafe extern "C" fn(*mut u32) -> i32>(b"nvmlDeviceGetCount_v2")
                .ok()?;
            let handle = self
                .lib
                .get::<unsafe extern "C" fn(u32, *mut Device) -> i32>(
                    b"nvmlDeviceGetHandleByIndex_v2",
                )
                .ok()?;
            let mut n = 0;
            if count(&mut n) != 0 {
                return None;
            }
            for i in 0..n.min(32) {
                let mut d = std::ptr::null_mut();
                if handle(i, &mut d) != 0 || d.is_null() {
                    continue;
                }
                let text = |key: &[u8]| {
                    let mut buf = [0u8; 128];
                    (self.lib.get::<Text>(key).ok()?(d, buf.as_mut_ptr(), 128) == 0)
                        .then_some(())?;
                    Some(
                        CStr::from_bytes_until_nul(&buf)
                            .ok()?
                            .to_string_lossy()
                            .into_owned(),
                    )
                };
                let Some(uuid) = text(b"nvmlDeviceGetUUID").filter(|s| s.starts_with("GPU-"))
                else {
                    continue;
                };
                let name = text(b"nvmlDeviceGetName").unwrap_or_else(|| uuid.clone());
                let mask = |key: &[u8]| {
                    let mut bits = 0;
                    (self.lib.get::<Mask>(key).ok()?(d, &mut bits) == 0).then_some(bits)
                };
                let indexed = |key: &[u8], index| {
                    let mut v = 0;
                    (self.lib.get::<Indexed>(key).ok()?(d, index, &mut v) == 0).then_some(v as f64)
                };
                let scalar = |key: &[u8]| {
                    let mut v = 0;
                    (self.lib.get::<Scalar>(key).ok()?(d, &mut v) == 0).then_some(v as f64)
                };
                let base = ThermalReading {
                    group: ThermalGroup::Gpu,
                    id: format!("nvidia:{uuid}"),
                    label: format!("Температура · NV #{i}"),
                    source: format!("NVIDIA NVML · {name} #{i}"),
                    ..Default::default()
                };
                let throttled = mask(b"nvmlDeviceGetCurrentClocksEventReasons")
                    .or_else(|| mask(b"nvmlDeviceGetCurrentClocksThrottleReasons"))
                    .and_then(|bits| {
                        thermal_flags(
                            mask(b"nvmlDeviceGetSupportedClocksEventReasons")
                                .or_else(|| mask(b"nvmlDeviceGetSupportedClocksThrottleReasons"))
                                .unwrap_or_default(),
                            bits,
                        )
                    });
                out.readings.push(ThermalReading {
                    celsius: indexed(b"nvmlDeviceGetTemperature", 0).and_then(celsius),
                    throttled,
                    ..base.clone()
                });
                let mut add = |key: &str, v: f64, unit| {
                    out.readings.push(ThermalReading {
                        id: format!("{}:{key}", base.id),
                        label: format!("{key} · NV #{i}"),
                        extra: Some((v, unit)),
                        gpu_load: key == "Загрузка",
                        ..base.clone()
                    });
                };
                if let Some(v) = scalar(b"nvmlDeviceGetPowerUsage") {
                    add("Мощность", v / 1000., "Вт")
                }
                if let Some(v) = scalar(b"nvmlDeviceGetFanSpeed") {
                    add("Вентилятор", v, "%")
                }
                if let Some(v) = indexed(b"nvmlDeviceGetClockInfo", 0) {
                    add("Ядро", v, "МГц")
                }
                if let Some(v) = indexed(b"nvmlDeviceGetClockInfo", 2) {
                    add("Память", v, "МГц")
                }
                let mut util = Utilization::default();
                if let Ok(read) = self
                    .lib
                    .get::<unsafe extern "C" fn(Device, *mut Utilization) -> i32>(
                        b"nvmlDeviceGetUtilizationRates",
                    )
                    && read(d, &mut util) == 0
                {
                    add("Загрузка", util.gpu as f64, "%");
                    add("Активность памяти", util.memory as f64, "%");
                }
            }
        }
        Some(())
    }
}
#[test]
fn generic_slowdown_is_not_thermal() {
    assert_eq!(thermal_flags(0x60, 8), Some(false));
    assert_eq!(thermal_flags(0x20, 0), None);
    assert_eq!(thermal_flags(0x60, 0x40), Some(true));
    assert_eq!(thermal_flags(0, 0x20), Some(true));
}
