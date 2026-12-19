//! AMD Display Library PMLog, using the installed Windows display driver.
//! Reference: LibreHardwareMonitorLib/Hardware/Gpu/AmdGpu.cs and Interop/AtiAdlxx.cs
//! (MPL-2.0). Independent Rust bindings to AMD's ADL SDK; no C# code or binaries.
use super::*;
use libloading::os::windows::Library;
use std::ffi::{CStr, c_void};

type Context = *mut c_void;
type Alloc = unsafe extern "system" fn(i32) -> *mut c_void;
type Create = unsafe extern "C" fn(Alloc, i32, *mut Context) -> i32;
type Destroy = unsafe extern "C" fn(Context) -> i32;
type Count = unsafe extern "C" fn(Context, *mut i32) -> i32;
type Info = unsafe extern "C" fn(Context, *mut Adapter, i32) -> i32;
type Read = unsafe extern "C" fn(Context, i32, *mut Log) -> i32;

#[repr(C)]
#[derive(Clone, Copy)]
struct Adapter {
    size: i32,
    index: i32,
    udid: [u8; 256],
    bus: i32,
    device: i32,
    function: i32,
    vendor: i32,
    name: [u8; 256],
    display: [u8; 256],
    present: i32,
    exists: i32,
    driver: [u8; 256],
    extension: [u8; 256],
    pnp: [u8; 256],
    display_index: i32,
}
#[repr(C)]
struct Log {
    size: i32,
    channels: [[i32; 2]; 256],
}

unsafe extern "system" fn allocate(bytes: i32) -> *mut c_void {
    if bytes <= 0 {
        return std::ptr::null_mut();
    }
    unsafe { windows_sys::Win32::System::Memory::LocalAlloc(0, bytes as usize) }
}
pub(super) struct Driver {
    _lib: Library,
    context: Context,
    destroy: Destroy,
    count: Count,
    info: Info,
    read: Read,
}
impl Drop for Driver {
    fn drop(&mut self) {
        unsafe {
            (self.destroy)(self.context);
        }
    }
}
impl Driver {
    pub(super) fn open() -> Option<Self> {
        // Resolve all exports before acquiring the context; load only System32.
        unsafe {
            let lib = Library::load_with_flags("atiadlxx.dll", 0x800).ok()?;
            let create = *lib.get::<Create>(b"ADL2_Main_Control_Create").ok()?;
            let destroy = *lib.get::<Destroy>(b"ADL2_Main_Control_Destroy").ok()?;
            let count = *lib
                .get::<Count>(b"ADL2_Adapter_NumberOfAdapters_Get")
                .ok()?;
            let info = *lib.get::<Info>(b"ADL2_Adapter_AdapterInfo_Get").ok()?;
            let read = *lib.get::<Read>(b"ADL2_New_QueryPMLogData_Get").ok()?;
            let mut context = std::ptr::null_mut();
            if create(allocate, 1, &mut context) != 0 || context.is_null() {
                return None;
            }
            Some(Self {
                _lib: lib,
                context,
                destroy,
                count,
                info,
                read,
            })
        }
    }
    pub(super) fn sample(&self, batch: &mut Batch) -> Option<()> {
        let mut count = 0;
        if unsafe { (self.count)(self.context, &mut count) } != 0 || !(0..=64).contains(&count) {
            return None;
        }
        if count == 0 {
            return Some(());
        }
        // ADLAdapterInfo contains only C integers and fixed char arrays.
        let mut adapters = vec![unsafe { std::mem::zeroed::<Adapter>() }; count as usize];
        let bytes = std::mem::size_of_val(&adapters[..]) as i32;
        if unsafe { (self.info)(self.context, adapters.as_mut_ptr(), bytes) } != 0 {
            return None;
        }
        let mut seen = std::collections::HashSet::new();
        for a in adapters {
            if a.present == 0 || a.index < 0 {
                continue;
            }
            let Ok(id) = CStr::from_bytes_until_nul(&a.udid) else {
                continue;
            };
            let id = id.to_string_lossy().to_ascii_uppercase();
            if !id.contains("VEN_1002") || !seen.insert((a.bus, a.device, a.function)) {
                continue;
            }
            let mut log = Log {
                size: size_of::<Log>() as i32,
                channels: [[0; 2]; 256],
            };
            if unsafe { (self.read)(self.context, a.index, &mut log) } != 0 {
                continue;
            }
            let name = CStr::from_bytes_until_nul(&a.name)
                .map(|n| n.to_string_lossy())
                .unwrap_or_default();
            log.append(
                &id,
                &format!(
                    "AMD #{} · {name} [PCI {}:{}:{}]",
                    a.index, a.bus, a.device, a.function
                ),
                batch,
            );
        }
        Some(())
    }
}
impl Log {
    fn append(&self, id: &str, name: &str, batch: &mut Batch) {
        for (index, label, unit) in [
            (8, "GPU Edge", "°C"),
            (9, "VRAM", "°C"),
            (27, "Hot Spot", "°C"),
            (10, "VR VDDC", "°C"),
            (11, "VR MVDD", "°C"),
            (24, "VR SoC", "°C"),
            (32, "CPU", "°C"),
            (1, "Ядро", "МГц"),
            (2, "Память", "МГц"),
            (14, "Вентилятор", "об/мин"),
            (19, "Загрузка", "%"),
            (23, "Мощность ASIC", "Вт"),
            (33, "Мощность CPU", "Вт"),
        ] {
            let [supported, raw] = self.channels[index];
            if supported != 1
                || raw < 0
                || (unit == "°C" && !(1..=256).contains(&raw))
                || (unit == "%" && raw > 100)
            {
                continue;
            }
            batch.readings.push(ThermalReading {
                group: if matches!(index, 32 | 33) {
                    ThermalGroup::Cpu
                } else {
                    ThermalGroup::Gpu
                },
                id: format!("adl:{id}:{index}"),
                label: format!("{label} · {name}"),
                source: "AMD ADL PMLog".into(),
                celsius: (unit == "°C").then_some(raw as f64),
                extra: (unit != "°C").then_some((raw as f64, unit)),
                gpu_load: index == 19,
                ..Default::default()
            });
        }
    }
}
#[test]
fn only_supported_plausible_channels_are_published() {
    let mut log = Log {
        size: size_of::<Log>() as i32,
        channels: [[0; 2]; 256],
    };
    log.channels[8] = [0, 60];
    log.channels[9] = [1, 54000];
    log.channels[27] = [1, 92];
    log.channels[32] = [1, 54];
    log.channels[14] = [1, 0];
    let mut batch = Batch::default();
    log.append("a", "Test", &mut batch);
    assert_eq!(batch.readings.len(), 3);
    assert_eq!(batch.readings[0].celsius, Some(92.));
    assert_eq!(batch.readings[1].group, ThermalGroup::Cpu);
    assert_eq!(batch.readings[2].extra, Some((0., "об/мин")));
}
