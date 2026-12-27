use super::*;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows_sys::Wdk::Graphics::Direct3D::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::{IO::DeviceIoControl, Ioctl::*};

pub(super) fn sample(batch: &mut Batch) {
    if let Ok(mut query) =
        crate::pdh::Query::new(&[r"\Processor Information(*)\Processor Frequency"])
        && query.collect().is_ok()
        && let Ok(values) = query.values(0)
    {
        for (name, freq) in values
            .into_iter()
            .filter(|(n, v)| !n.contains("_Total") && v.is_finite() && *v > 0.)
            .take(128)
        {
            let cpu = name.strip_prefix("0,").unwrap_or(&name);
            batch.readings.push(ThermalReading {
                group: ThermalGroup::Cpu,
                id: format!("pdh:frequency:{name}"),
                label: format!("CPU {cpu} · Частота"),
                source: format!("PDH Processor Frequency · {name}"),
                extra: Some((freq, "МГц")),
                ..Default::default()
            });
        }
    }
    adapters(batch);
    for index in 0..32 {
        storage(index, batch);
    }
}

fn adapters(batch: &mut Batch) {
    let mut adapters = [D3DKMT_ADAPTERINFO::default(); 16];
    let mut list = D3DKMT_ENUMADAPTERS2 {
        NumAdapters: adapters.len() as u32,
        pAdapters: adapters.as_mut_ptr(),
    };
    // The array lives through enumeration; close every returned handle even
    // when the display driver does not implement performance queries.
    if unsafe { D3DKMTEnumAdapters2(&mut list) } != 0 {
        return;
    }
    for (i, a) in adapters.iter().take(list.NumAdapters as usize).enumerate() {
        let mut perf = D3DKMT_ADAPTER_PERFDATA::default();
        let mut query = D3DKMT_QUERYADAPTERINFO {
            hAdapter: a.hAdapter,
            Type: KMTQAITYPE_ADAPTERPERFDATA,
            pPrivateDriverData: (&raw mut perf).cast(),
            PrivateDriverDataSize: size_of_val(&perf) as u32,
        };
        let status = unsafe {
            let s = D3DKMTQueryAdapterInfo(&mut query);
            D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER {
                hAdapter: a.hAdapter,
            });
            s
        };
        if status != 0 {
            continue;
        }
        let base = ThermalReading {
            group: ThermalGroup::Gpu,
            id: format!("wddm:{}:{}", a.AdapterLuid.HighPart, a.AdapterLuid.LowPart),
            label: format!("Температура · WDDM #{i}"),
            source: "WDDM AdapterPerfData".into(),
            ..Default::default()
        };
        if perf.Temperature > 0
            && let Some(t) = celsius(perf.Temperature as f64 / 10.)
        {
            batch.readings.push(ThermalReading {
                celsius: Some(t),
                ..base.clone()
            });
        }
        for (key, v, unit) in [
            ("Вентилятор", perf.FanRPM as f64, "об/мин"),
            ("Память", perf.MemoryFrequency as f64 / 1e6, "МГц"),
        ] {
            if v > 0. {
                batch.readings.push(ThermalReading {
                    id: format!("{}:{key}", base.id),
                    label: format!("{key} · WDDM #{i}"),
                    extra: Some((v, unit)),
                    ..base.clone()
                });
            }
        }
    }
}

fn storage(index: u32, batch: &mut Batch) {
    let path: Vec<u16> = format!(r"\\.\PhysicalDrive{index}")
        .encode_utf16()
        .chain([0])
        .collect();
    // Query metadata only; no read/write access to sectors.
    let raw = unsafe {
        CreateFileW(
            path.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };
    if raw == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
        return;
    }
    let file = unsafe { OwnedHandle::from_raw_handle(raw) };
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceTemperatureProperty,
        QueryType: PropertyStandardQuery,
        ..Default::default()
    };
    let mut buf = [0u8; 4096];
    let mut bytes = 0;
    // Synchronous query, buffers live until return. Parse only reported bytes.
    if unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            IOCTL_STORAGE_QUERY_PROPERTY,
            (&raw const query).cast(),
            size_of_val(&query) as u32,
            buf.as_mut_ptr().cast(),
            buf.len() as u32,
            &mut bytes,
            std::ptr::null_mut(),
        )
    } != 0
        && let Some(data) = buf.get(..bytes as usize)
    {
        decode(index, data, batch);
    }
}
fn decode(index: u32, data: &[u8], batch: &mut Batch) {
    const HEADER: usize =
        std::mem::offset_of!(STORAGE_TEMPERATURE_DATA_DESCRIPTOR, TemperatureInfo);
    if data.len() < HEADER {
        return;
    }
    let size = u32::from_le_bytes(data[4..8].try_into().unwrap()) as usize;
    let count = u16::from_le_bytes([data[12], data[13]]) as usize;
    let Some(body) = data.get(HEADER..size) else {
        return;
    };
    let chunks = body.chunks_exact(size_of::<STORAGE_TEMPERATURE_INFO>());
    if count > chunks.len() {
        return;
    }
    for info in chunks.take(count.min(32)) {
        let channel = u16::from_le_bytes([info[0], info[1]]);
        let Some(t) = celsius(i16::from_le_bytes([info[2], info[3]]) as f64) else {
            continue;
        };
        batch.readings.push(ThermalReading {
            group: ThermalGroup::Storage,
            id: format!("storage:{index}:{channel}"),
            label: format!("PhysicalDrive{index} · Датчик {channel}"),
            celsius: Some(t),
            source: "StorageDeviceTemperatureProperty".into(),
            ..Default::default()
        });
    }
}
#[test]
fn storage_rejects_short_and_unreported_values() {
    let mut data = [0u8; 40];
    data[4] = 40;
    data[12] = 1;
    data[26] = 45;
    let mut batch = Batch::default();
    decode(1, &data[..39], &mut batch);
    data[26..28].copy_from_slice(&i16::MIN.to_le_bytes());
    decode(1, &data, &mut batch);
    assert!(batch.readings.is_empty());
    data[26..28].copy_from_slice(&45i16.to_le_bytes());
    decode(1, &data, &mut batch);
    assert_eq!(batch.readings[0].celsius, Some(45.));
}
