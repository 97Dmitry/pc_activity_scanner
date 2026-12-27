//! CPU identity and the OS-reported mapping from sysinfo samples to cores.
use std::collections::BTreeMap;
#[cfg(target_os = "windows")]
use windows_sys::Win32::System::SystemInformation::{
    CpuSetInformation, GetSystemCpuSetInformation, SYSTEM_CPU_SET_INFORMATION as CpuSetRecord,
};

pub const MAX_LOGICAL: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CoreId {
    pub package: u32,
    pub number: u32,
}

#[derive(Debug)]
pub struct Core {
    pub id: CoreId,
    /// Positions in Snapshot::logical_cpus, not necessarily OS processor IDs.
    pub threads: Vec<usize>,
}

#[derive(Debug, Default)]
pub struct CpuInfo {
    pub brand: String,
    /// Ascending OS IDs in the same order as Snapshot::logical_cpus.
    pub logical_ids: Vec<u32>,
    /// Sorted by package and core. Empty if the mapping is incomplete.
    pub cores: Vec<Core>,
}

impl CpuInfo {
    /// Read topology on the collector, only when the logical CPU list changes.
    pub fn detect(cpus: &[sysinfo::Cpu]) -> Self {
        let brand = cpus.first().map_or("", |cpu| cpu.brand().trim()).to_owned();
        let mut logical_ids = logical_ids(cpus).collect::<Vec<_>>();
        if logical_ids.len() != cpus.len().min(MAX_LOGICAL) {
            logical_ids.clear();
        }
        let cores = if cpus.len() <= MAX_LOGICAL && !logical_ids.is_empty() {
            topology(&logical_ids)
                .and_then(|ids| group_cores(&logical_ids, ids))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        Self {
            brand,
            logical_ids,
            cores,
        }
    }

    pub fn matches(&self, cpus: &[sysinfo::Cpu]) -> bool {
        self.logical_ids.len() == cpus.len().min(MAX_LOGICAL)
            && self.logical_ids.iter().copied().eq(logical_ids(cpus))
            && (cpus.len() <= MAX_LOGICAL || self.cores.is_empty())
    }
}

#[cfg(target_os = "linux")]
fn logical_ids(cpus: &[sysinfo::Cpu]) -> impl Iterator<Item = u32> + '_ {
    cpus.iter()
        .take(MAX_LOGICAL)
        .filter_map(|cpu| cpu.name().strip_prefix("cpu")?.parse().ok())
}

#[cfg(not(target_os = "linux"))]
fn logical_ids(cpus: &[sysinfo::Cpu]) -> impl Iterator<Item = u32> {
    // Windows sysinfo queries Processor(i); its display names start at 1.
    0..cpus.len().min(MAX_LOGICAL) as u32
}

fn group_cores(logical: &[u32], ids: Vec<CoreId>) -> Option<Vec<Core>> {
    if logical.len() != ids.len() || !logical.windows(2).all(|ids| ids[0] < ids[1]) {
        return None;
    }
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for (index, id) in ids.into_iter().enumerate() {
        groups.entry(id).or_default().push(index);
    }
    Some(
        groups
            .into_iter()
            .map(|(id, threads)| Core { id, threads })
            .collect(),
    )
}

#[cfg(target_os = "linux")]
fn topology(logical: &[u32]) -> Option<Vec<CoreId>> {
    use std::io::Read;
    logical
        .iter()
        .map(|id| {
            let read = |name| {
                let path = format!("/sys/devices/system/cpu/cpu{id}/topology/{name}");
                let mut text = String::new();
                std::fs::File::open(path)
                    .ok()?
                    .take(32)
                    .read_to_string(&mut text)
                    .ok()?;
                text.trim().parse().ok()
            };
            Some(CoreId {
                package: read("physical_package_id")?,
                number: read("core_id")?,
            })
        })
        .collect()
}

#[cfg(target_os = "windows")]
fn topology(logical: &[u32]) -> Option<Vec<CoreId>> {
    use std::ptr::null_mut;
    let mut bytes = 0;
    // Size query, then one bounded read. A concurrent topology change may fail
    // the second call; in that case only show the individual logical processors.
    unsafe { GetSystemCpuSetInformation(null_mut(), 0, &mut bytes, null_mut(), 0) };
    let capacity = bytes as usize;
    let size = size_of::<CpuSetRecord>();
    if !(size..=MAX_LOGICAL * 64).contains(&capacity) {
        return None;
    }
    let mut buffer = vec![CpuSetRecord::default(); capacity.div_ceil(size)];
    // SAFETY: the aligned allocation covers `bytes` and lives through parsing.
    if unsafe { GetSystemCpuSetInformation(buffer.as_mut_ptr(), bytes, &mut bytes, null_mut(), 0) }
        == 0
        || bytes as usize > capacity
    {
        return None;
    }
    decode_cpu_sets(&buffer, bytes as usize, logical.len())
}

#[cfg(target_os = "windows")]
fn decode_cpu_sets(buffer: &[CpuSetRecord], bytes: usize, count: usize) -> Option<Vec<CoreId>> {
    if bytes > size_of_val(buffer) || !(1..=MAX_LOGICAL).contains(&count) {
        return None;
    }
    let size = size_of::<CpuSetRecord>();
    let mut cores = vec![None; count];
    let mut start = 0;
    while start < bytes {
        let remaining = bytes - start;
        if remaining < size {
            return None;
        }
        // SAFETY: a complete record fits in the returned buffer. Advance by
        // Size, since OS records can include additional variable-length data.
        let record = unsafe { buffer.as_ptr().byte_add(start).read_unaligned() };
        if !(size..=remaining).contains(&(record.Size as usize)) || record.Type != CpuSetInformation
        {
            return None;
        }
        start += record.Size as usize;
        // SAFETY: the type tag above selects the CpuSet member.
        let cpu = unsafe { record.Anonymous.CpuSet };
        // Neither a group-local index nor a PDH node-local index is a global
        // CPU ID. Only join these data on a single group and NUMA node.
        if cpu.Group != 0 || cpu.NumaNodeIndex != 0 {
            return None;
        }
        let slot = cores.get_mut(cpu.LogicalProcessorIndex as usize)?;
        if slot.is_some() {
            return None;
        }
        *slot = Some(CoreId {
            package: 0,
            number: u32::from(cpu.CoreIndex),
        });
    }
    cores.into_iter().collect()
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn topology(_: &[u32]) -> Option<Vec<CoreId>> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grouping_follows_package_and_core_ids_even_for_non_adjacent_siblings() {
        let a = CoreId {
            package: 0,
            number: 3,
        };
        let b = CoreId {
            package: 1,
            number: 3,
        };
        let cores = group_cores(&[0, 1, 4, 7], vec![a, b, a, b]).unwrap();
        assert_eq!(cores.len(), 2);
        assert_eq!(cores[0].threads, [0, 2]);
        assert_eq!(cores[1].threads, [1, 3]);
        assert!(group_cores(&[0, 1], vec![a]).is_none());
        assert!(group_cores(&[1, 1], vec![a, b]).is_none());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_cpu_sets_require_one_unambiguous_record_per_logical_cpu() {
        use windows_sys::Win32::System::SystemInformation::SYSTEM_CPU_SET_INFORMATION_0_0;

        let size = size_of::<CpuSetRecord>();
        let record = |logical, core, group, node| {
            let mut record = CpuSetRecord {
                Size: size as u32,
                Type: CpuSetInformation,
                ..Default::default()
            };
            record.Anonymous.CpuSet = SYSTEM_CPU_SET_INFORMATION_0_0 {
                LogicalProcessorIndex: logical,
                CoreIndex: core,
                Group: group,
                NumaNodeIndex: node,
                ..Default::default()
            };
            record
        };
        let a = record(0, 3, 0, 0);
        let b = record(1, 6, 0, 0);
        let mut extended = b;
        extended.Size *= 2;
        let records = [extended, CpuSetRecord::default(), a];
        let ids = decode_cpu_sets(&records, 3 * size, 2).unwrap();
        assert_eq!((ids[0].number, ids[1].number), (3, 6));
        for invalid in [
            a,
            record(1, 6, 1, 0),
            record(1, 6, 0, 1),
            record(2, 6, 0, 0),
            extended,
            CpuSetRecord::default(),
        ] {
            assert!(decode_cpu_sets(&[a, invalid], 2 * size, 2).is_none());
        }
        for bytes in [size, size + 1, 2 * size - 1, 2 * size + 1] {
            assert!(decode_cpu_sets(&[a, b], bytes, 2).is_none());
        }
    }

    #[test]
    fn native_topology_covers_every_logical_cpu_exactly_once_or_is_unavailable() {
        let mut system = sysinfo::System::new().unwrap();
        system.refresh_cpu_usage();
        let info = CpuInfo::detect(system.cpus());
        assert!(info.matches(system.cpus()));
        eprintln!(
            "CPU: {} · {} cores · {} logical",
            info.brand,
            info.cores.len(),
            info.logical_ids.len()
        );
        if !info.cores.is_empty() {
            let mut threads: Vec<_> = info
                .cores
                .iter()
                .flat_map(|c| &c.threads)
                .copied()
                .collect();
            threads.sort_unstable();
            assert_eq!(threads, (0..system.cpus().len()).collect::<Vec<_>>());
        }
    }
}
