//! Read-only temperature sources and explicit thermal-throttling evidence.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

const MAX_READINGS: usize = 256;
pub const TREND_LIMIT: usize = 60;
pub const FRESH_FOR: Duration = Duration::from_secs(12);
#[cfg(target_os = "windows")]
mod adl;
mod nvml;
#[cfg(target_os = "windows")]
mod windows;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThermalGroup {
    Cpu,
    Gpu,
    Storage,
    Memory,
    Board,
    #[default]
    Other,
    Zones,
    Events,
}

#[derive(Clone, Debug, Default)]
pub struct ThermalReading {
    /// Only set for temperatures explicitly tied to a package and core.
    pub core: Option<crate::cpu::CoreId>,
    pub gpu_load: bool,
    pub extra: Option<(f64, &'static str)>,
    pub trend: Arc<[f64]>,
    pub group: ThermalGroup,
    pub id: String,
    pub label: String,
    pub celsius: Option<f64>,
    pub throttled: Option<bool>,
    pub thermal_events: Option<u64>,
    pub source: String,
}
impl ThermalReading {
    pub fn per_cpu_frequency(&self) -> bool {
        self.id.starts_with("cpufreq:") || self.id.starts_with("pdh:frequency:")
    }
    /// PDH instance names are node-local. Joining node zero to logical IDs
    /// requires a verified single-node topology (see cpu::topology).
    pub fn frequency_cpu(&self) -> Option<u32> {
        if self.group != ThermalGroup::Cpu || !matches!(self.extra, Some((_, "МГц"))) {
            return None;
        }
        self.id
            .strip_prefix("cpufreq:")
            .or_else(|| self.id.strip_prefix("pdh:frequency:0,"))?
            .parse()
            .ok()
    }
    pub fn measurement(&self) -> (Option<f64>, &'static str) {
        if let Some((v, u)) = self.extra {
            (Some(v), u)
        } else if self.group == ThermalGroup::Events {
            (self.thermal_events.map(|v| v as f64), "раз")
        } else {
            (self.celsius, "°C")
        }
    }
}
impl ThermalSnapshot {
    /// Cache one set of supplemental rows per hardware poll. Keep the native
    /// channels (and their sampling limit) independent from collector data.
    pub fn update_host(
        &mut self,
        sensors: &Self,
        now: Instant,
        cpu: Option<f64>,
        used: u64,
        total: u64,
    ) {
        if self.updated_at == sensors.updated_at || !sensors.fresh(now) {
            return;
        }
        let mut next = Self {
            updated_at: sensors.updated_at,
            ..Default::default()
        };
        let mut push = |group, id: &str, label: &str, value: f64, unit, source: &str| {
            next.readings.push(ThermalReading {
                group,
                id: id.into(),
                label: label.into(),
                extra: Some((value, unit)),
                trend: Arc::from([value]),
                source: source.into(),
                ..Default::default()
            });
        };
        if let Some(v) = cpu.filter(|x| x.is_finite()) {
            push(
                ThermalGroup::Cpu,
                "host:cpu",
                "Загрузка CPU",
                v,
                "%",
                "sysinfo",
            );
        }
        if total > 0 {
            let gib = 1073741824.;
            push(
                ThermalGroup::Memory,
                "host:ram",
                &format!("Занято из {:.1} ГиБ", total as f64 / gib),
                used as f64 / gib,
                "ГиБ",
                "sysinfo",
            );
        }
        let (sum, count) = sensors
            .readings
            .iter()
            .filter(|r| r.per_cpu_frequency())
            .filter_map(|r| r.extra.map(|(v, _)| v))
            .fold((0., 0), |(s, n), v| (s + v, n + 1));
        if count > 0 {
            push(
                ThermalGroup::Cpu,
                "host:frequency",
                "Средняя частота",
                sum / count as f64,
                "МГц",
                "Среднее по доступным логическим CPU",
            );
        }
        // The collector can miss a hardware poll even within FRESH_FOR. Every
        // trend ends at the same poll, so a gap must start a new host series.
        if self.updated_at == sensors.previous_poll {
            next.extend_trends(self);
        }
        *self = next;
    }
    pub fn fresh(&self, now: Instant) -> bool {
        self.updated_at
            .is_some_and(|at| now.saturating_duration_since(at) <= FRESH_FOR)
    }
    pub fn gpu_load(&self, now: Instant) -> Option<f64> {
        if !self.fresh(now) {
            return None;
        }
        self.readings
            .iter()
            .filter(|r| r.gpu_load)
            .filter_map(|r| r.extra.map(|p| p.0))
            .filter(|v| v.is_finite())
            .reduce(f64::max)
    }
    pub fn hottest(&self, group: ThermalGroup, now: Instant) -> Option<f64> {
        self.hottest_reading(group, now).map(|(_, value)| value)
    }
    pub fn hottest_reading(
        &self,
        group: ThermalGroup,
        now: Instant,
    ) -> Option<(&ThermalReading, f64)> {
        if !self.fresh(now) {
            return None;
        }
        self.readings
            .iter()
            .filter(|r| r.group == group)
            .filter_map(|r| r.celsius.and_then(celsius).map(|value| (r, value)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
    }
    fn extend_trends(&mut self, previous: &Self) {
        self.previous_poll = previous.updated_at;
        if !previous.fresh(self.updated_at.unwrap_or_else(Instant::now)) {
            return;
        }
        let old: std::collections::HashMap<_, _> = previous
            .readings
            .iter()
            .map(|r| (r.id.as_str(), r))
            .collect();
        for row in &mut self.readings {
            let Some(last) = old.get(row.id.as_str()) else {
                continue;
            };
            if row.label != last.label
                || row.source != last.source
                || row.core != last.core
                || row.group != last.group
                || row.measurement().1 != last.measurement().1
                || row.trend.is_empty()
            {
                continue;
            }
            let mut values =
                last.trend[last.trend.len().saturating_sub(TREND_LIMIT - 1)..].to_vec();
            values.push(row.trend[0]);
            row.trend = values.into();
        }
    }
}
#[derive(Clone, Debug, Default)]
pub struct ThermalSnapshot {
    pub readings: Vec<ThermalReading>,
    pub status: String,
    pub updated_at: Option<Instant>,
    pub(crate) previous_poll: Option<Instant>,
}
pub struct ThermalSampler {
    state: Arc<RwLock<ThermalSnapshot>>,
}
impl ThermalSampler {
    pub fn start(stop: Arc<AtomicBool>) -> Self {
        let state = Arc::new(RwLock::new(ThermalSnapshot::default()));
        let output = Arc::clone(&state);
        std::thread::spawn(move || {
            let mut source = Source::default();
            while !stop.load(Ordering::Relaxed) {
                let next = Instant::now() + Duration::from_secs(5);
                let mut snapshot = source.sample();
                snapshot.extend_trends(&output.read().unwrap_or_else(|e| e.into_inner()));
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                *output.write().unwrap_or_else(|error| error.into_inner()) = snapshot;
                while Instant::now() < next && !stop.load(Ordering::Relaxed) {
                    std::thread::sleep(
                        Duration::from_millis(100)
                            .min(next.saturating_duration_since(Instant::now())),
                    );
                }
            }
        });
        Self { state }
    }
    pub fn snapshot(&self) -> ThermalSnapshot {
        self.state
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }
}
fn celsius(value: f64) -> Option<f64> {
    (value.is_finite() && value > -273.15 && value <= 1000.0).then_some(value)
}
#[cfg(any(target_os = "windows", test))]
fn kelvin(value: f64) -> Option<f64> {
    celsius(value - 273.15)
}
#[derive(Default)]
struct Batch {
    readings: Vec<ThermalReading>,
    notes: Vec<String>,
}
#[derive(Default)]
struct Source {
    platform: platform::Platform,
    nvidia: Option<nvml::Driver>,
    #[cfg(target_os = "windows")]
    amd: Option<adl::Driver>,
}
impl Source {
    fn sample(&mut self) -> ThermalSnapshot {
        let started = Instant::now();
        let mut result = self.platform.sample();
        #[cfg(target_os = "windows")]
        windows::sample(&mut result);
        #[cfg(target_os = "windows")]
        {
            if self.amd.is_none() {
                self.amd = adl::Driver::open();
            }
            if let Some(driver) = &self.amd
                && driver.sample(&mut result).is_none()
            {
                self.amd = None;
                result.notes.push("AMD ADL: опрос недоступен".into());
            }
        }
        if self.nvidia.is_none() {
            self.nvidia = nvml::Driver::open();
        }
        if let Some(driver) = &self.nvidia
            && driver.sample(&mut result).is_none()
        {
            self.nvidia = None;
            result.notes.push("NVML: опрос недоступен".into());
        }
        result
            .readings
            .sort_by_key(|r| r.celsius.is_none() && r.throttled.is_none());
        if result.readings.len() >= MAX_READINGS {
            result
                .notes
                .push("Достигнут лимит 256 датчиков; список может быть неполным".into());
        }
        result.readings.truncate(MAX_READINGS);
        for row in &mut result.readings {
            if let Some(value) = row.measurement().0 {
                row.trend = Arc::from([value]);
            }
        }
        let measured = result
            .readings
            .iter()
            .filter(|reading| {
                reading.measurement().0.is_some()
                    || reading.throttled.is_some()
                    || reading.thermal_events.is_some()
            })
            .count();
        if measured == 0 {
            let message = if result.readings.is_empty() {
                "Источники не предоставили датчиков: источник недоступен или оборудование не поддерживается"
            } else {
                "Датчики/счётчики обнаружены; показания недоступны либо ожидают следующий непрерывный замер"
            };
            result.notes.insert(0, message.into());
        }
        let status = format!(
            "Доступных датчиков/счётчиков: {measured}/{}. {}",
            result.readings.len(),
            result
                .notes
                .into_iter()
                .take(16)
                .map(|note| note.chars().take(256).collect::<String>())
                .collect::<Vec<_>>()
                .join("; ")
        );
        ThermalSnapshot {
            readings: result.readings,
            status,
            updated_at: Some(started),
            previous_poll: None,
        }
    }
}

#[cfg(target_os = "linux")]
#[derive(Clone)]
struct EventCounter {
    id: String,
    label: String,
    path: String,
    value: u64,
}
#[cfg(target_os = "linux")]
#[derive(Default)]
struct EventLedger {
    previous: std::collections::HashMap<String, (String, u64)>,
    at: Option<Instant>,
}
#[cfg(target_os = "linux")]
impl EventLedger {
    fn record(&mut self, counters: Vec<EventCounter>, now: Instant) -> Vec<ThermalReading> {
        let previous = std::mem::take(&mut self.previous);
        let continuous = self.at.is_some_and(|at| {
            let elapsed = now.saturating_duration_since(at).as_secs_f64();
            elapsed > 0.0 && elapsed <= 15.0
        });
        self.at = Some(now);
        counters
            .into_iter()
            .take(MAX_READINGS)
            .map(|counter| {
                let events = previous
                    .get(&counter.id)
                    .filter(|(path, _)| continuous && path == &counter.path)
                    .and_then(|(_, old)| counter.value.checked_sub(*old));
                self.previous
                    .insert(counter.id.clone(), (counter.path.clone(), counter.value));
                ThermalReading {
                    group: ThermalGroup::Events,
                    id: counter.id,
                    label: counter.label,
                    celsius: None,
                    throttled: None,
                    thermal_events: events,
                    source: counter.path,
                    ..Default::default()
                }
            })
            .collect()
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use super::*;
    #[derive(Default)]
    pub(super) struct Platform {
        query: Option<crate::pdh::Query>,
    }
    impl Platform {
        pub(super) fn sample(&mut self) -> Batch {
            let value = (|| {
                if self.query.is_none() {
                    self.query = Some(crate::pdh::Query::new(&[
                        r"\Thermal Zone Information(*)\Temperature",
                    ])?);
                }
                let query = self.query.as_mut().expect("initialized thermal query");
                query.collect()?;
                query.values(0)
            })();
            match value {
                Ok(values)=>Batch {readings:values.into_iter().take(MAX_READINGS).map(|(name,value)|ThermalReading {
                    group:ThermalGroup::Zones,
                    id:format!("acpi:{name}"),label:format!("ACPI zone {name}"),celsius:kelvin(value),throttled:None,thermal_events:None,
                    source:"Windows Thermal Zone Information Temperature (Kelvin); это не идентифицированный CPU-датчик".into(),
                    ..Default::default()
                }).collect(),notes:vec!["Температура CPU Windows не имеет универсального источника; ACPI-зона не означает CPU. CPU throttling этим источником не определяется".into()]},
                Err(error)=>{self.query=None;Batch {notes:vec![format!("Windows ACPI/PDH источник недоступен: {error}; универсальный CPU-датчик не предоставляется")],..Default::default()}},
            }
        }
    }
}
#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use std::path::{Path, PathBuf};
    const MAX_SCAN: usize = 4096;
    #[derive(Default)]
    pub(super) struct Platform {
        events: EventLedger,
    }
    fn text(path: impl AsRef<Path>) -> Result<String, String> {
        use std::io::Read;
        let mut bytes = Vec::new();
        std::fs::File::open(path.as_ref())
            .map_err(|error| error.to_string())?
            .take(4097)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        if bytes.len() > 4096 {
            return Err("sysfs field exceeds limit".into());
        }
        String::from_utf8(bytes)
            .map(|text| text.trim().into())
            .map_err(|_| "Invalid sysfs text".into())
    }
    fn entries(path: &Path, notes: &mut Vec<String>) -> Vec<PathBuf> {
        match std::fs::read_dir(path) {
            Ok(entries) => {
                let mut output = Vec::new();
                for (index, entry) in entries.enumerate() {
                    if index == MAX_SCAN {
                        notes.push(format!("sysfs scan limit: {}", path.display()));
                        break;
                    }
                    if let Ok(entry) = entry {
                        output.push(entry.path());
                    }
                }
                output.sort();
                output
            }
            Err(error) => {
                notes.push(format!("{}: {error}", path.display()));
                Vec::new()
            }
        }
    }
    fn hwmon_group(driver: &str) -> ThermalGroup {
        match driver {
            "coretemp" | "k10temp" | "k8temp" | "zenpower" => ThermalGroup::Cpu,
            "amdgpu" | "radeon" | "nouveau" | "i915" | "xe" => ThermalGroup::Gpu,
            "nvme" | "drivetemp" => ThermalGroup::Storage,
            "spd5118" | "jc42" => ThermalGroup::Memory,
            "asus_ec_sensors" | "asus_wmi_sensors" | "gigabyte_wmi" => ThermalGroup::Board,
            "acpitz" => ThermalGroup::Zones,
            _ => ThermalGroup::Other,
        }
    }
    fn hwmon(root: &Path, batch: &mut Batch) -> Vec<PathBuf> {
        let mut valid_devices = Vec::new();
        for device in entries(root, &mut batch.notes) {
            let name = text(device.join("name")).unwrap_or_else(|_| {
                device
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            });
            let canonical = std::fs::canonicalize(&device).unwrap_or_else(|_| device.clone());
            // coretemp documents temp1_label as "Package id N". Other chips
            // (notably AMD Tctl, Tdie and Tccd*) do not identify a CPU core.
            let package = if name == "coretemp" {
                text(device.join("temp1_label"))
                    .ok()
                    .and_then(|label| label.strip_prefix("Package id ")?.parse::<u32>().ok())
            } else {
                None
            };
            for input in entries(&device, &mut batch.notes) {
                let Some(stem) = input
                    .file_name()
                    .and_then(|name| name.to_str())
                    .and_then(|name| name.strip_suffix("_input"))
                else {
                    continue;
                };
                let Some(index) = stem.find(|c: char| c.is_ascii_digit()) else {
                    continue;
                };
                if !stem[index..].bytes().all(|v| v.is_ascii_digit()) {
                    continue;
                }
                let (scale, unit) = match &stem[..index] {
                    "temp" => (1000., "°C"),
                    "in" => (1000., "В"),
                    "fan" => (1., "об/мин"),
                    "power" => (1e6, "Вт"),
                    "freq" => (1e6, "МГц"),
                    _ => continue,
                };
                if batch.readings.len() == MAX_READINGS {
                    batch.notes.push("Достигнут лимит hwmon датчиков".into());
                    return valid_devices;
                }
                let channel =
                    text(device.join(format!("{stem}_label"))).unwrap_or_else(|_| stem.into());
                let group = hwmon_group(&name);
                let core = package.and_then(|package| {
                    (unit == "°C").then_some(())?;
                    Some(crate::cpu::CoreId {
                        package,
                        number: channel.strip_prefix("Core ")?.parse().ok()?,
                    })
                });
                let label = if let Some(id) = core {
                    format!("Ядро {} · пакет {}", id.number, id.package)
                } else if let Some(package) = package
                    && stem == "temp1"
                {
                    format!("Пакет CPU {package}")
                } else if group == ThermalGroup::Cpu {
                    format!("CPU · {channel}")
                } else {
                    format!("{name}: {channel}")
                };
                let source = if group == ThermalGroup::Cpu {
                    format!("{name} · {channel} · {}", input.display())
                } else {
                    input.display().to_string()
                };
                let reading = ThermalReading {
                    core,
                    group,
                    id: format!("hwmon:{}/{stem}", canonical.display()),
                    label,
                    source,
                    ..Default::default()
                };
                if unit != "°C" {
                    if let Some(raw) = text(&input).ok().and_then(|v| v.parse::<i64>().ok()) {
                        batch.readings.push(ThermalReading {
                            extra: Some((raw as f64 / scale, unit)),
                            ..reading
                        });
                    }
                    continue;
                }
                let analog =
                    text(device.join(format!("{stem}_type"))).is_ok_and(|value| value == "4");
                let value = if analog {
                    batch.notes.push(format!(
                        "{name}/{stem}: analog thermistor units require calibration; unavailable"
                    ));
                    None
                } else {
                    text(&input)
                        .ok()
                        .and_then(|value| value.parse::<i64>().ok())
                        .and_then(|value| celsius(value as f64 / 1000.0))
                };
                if value.is_some() {
                    valid_devices.push(canonical.clone());
                }
                batch.readings.push(ThermalReading {
                    celsius: value,
                    ..reading
                });
            }
        }
        valid_devices
    }
    fn zones(root: &Path, hwmon: &[PathBuf], batch: &mut Batch) {
        for zone in entries(root, &mut batch.notes) {
            if !zone
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("thermal_zone"))
            {
                continue;
            }
            let canonical = std::fs::canonicalize(&zone).unwrap_or_else(|_| zone.clone());
            if hwmon.iter().any(|device| device.starts_with(&canonical)) {
                continue;
            }
            if batch.readings.len() == MAX_READINGS {
                batch
                    .notes
                    .push("Достигнут лимит thermal zone датчиков".into());
                return;
            }
            let name = text(zone.join("type")).unwrap_or_else(|_| {
                zone.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            });
            let value = text(zone.join("temp"))
                .ok()
                .and_then(|value| value.parse::<i64>().ok())
                .and_then(|value| celsius(value as f64 / 1000.0));
            batch.readings.push(ThermalReading {
                group: ThermalGroup::Zones,
                id: format!("thermal:{}", canonical.display()),
                label: format!("Thermal zone {name}"),
                celsius: value,
                throttled: None,
                thermal_events: None,
                source: zone.join("temp").display().to_string(),
                ..Default::default()
            });
        }
    }
    fn counters(root: &Path, batch: &mut Batch) -> Vec<EventCounter> {
        let mut cpus = entries(root, &mut batch.notes)
            .into_iter()
            .filter_map(|path| {
                let number = path
                    .file_name()?
                    .to_str()?
                    .strip_prefix("cpu")?
                    .parse::<u32>()
                    .ok()?;
                Some((number, path))
            })
            .collect::<Vec<_>>();
        cpus.sort_by_key(|(cpu, _)| *cpu);
        let mut seen = std::collections::HashSet::new();
        let mut result = Vec::new();
        for (number, cpu) in cpus {
            let path = cpu.join("cpufreq/scaling_cur_freq");
            if batch.readings.len() < MAX_READINGS
                && let Some(khz) = text(&path)
                    .ok()
                    .and_then(|v| v.parse::<u64>().ok())
                    .filter(|v| *v > 0)
            {
                batch.readings.push(ThermalReading {
                    group: ThermalGroup::Cpu,
                    id: format!("cpufreq:{number}"),
                    label: format!("CPU {number} · Частота"),
                    extra: Some((khz as f64 / 1000., "МГц")),
                    source: path.display().to_string(),
                    ..Default::default()
                });
            }
            let Some(package) = text(cpu.join("topology/physical_package_id"))
                .ok()
                .and_then(|value| value.parse::<u32>().ok())
            else {
                continue;
            };
            let core = text(cpu.join("topology/core_id"))
                .ok()
                .and_then(|value| value.parse::<u32>().ok());
            for (id, label, file) in [
                Some((
                    format!("package:{package}"),
                    format!("CPU package {package}: новые thermal-переходы"),
                    "package_throttle_count",
                )),
                core.map(|core| {
                    (
                        format!("core:{package}:{core}"),
                        format!("CPU package {package} core {core}: новые thermal-переходы"),
                        "core_throttle_count",
                    )
                }),
            ]
            .into_iter()
            .flatten()
            {
                if seen.contains(&id) {
                    continue;
                }
                let path = cpu.join("thermal_throttle").join(file);
                let Some(value) = text(&path).ok().and_then(|value| value.parse::<u64>().ok())
                else {
                    continue;
                };
                seen.insert(id.clone());
                if result.len() == MAX_READINGS {
                    batch
                        .notes
                        .push("Достигнут лимит thermal event counters".into());
                    return result;
                }
                result.push(EventCounter {
                    id,
                    label,
                    path: path.display().to_string(),
                    value,
                });
            }
        }
        result
    }
    impl Platform {
        pub(super) fn sample(&mut self) -> Batch {
            self.sample_paths(
                Path::new("/sys/class/hwmon"),
                Path::new("/sys/class/thermal"),
                Path::new("/sys/devices/system/cpu"),
                Instant::now(),
            )
        }
        fn sample_paths(
            &mut self,
            hwmon_root: &Path,
            zones_root: &Path,
            cpu_root: &Path,
            now: Instant,
        ) -> Batch {
            let mut batch = Batch::default();
            let devices = hwmon(hwmon_root, &mut batch);
            zones(zones_root, &devices, &mut batch);
            let counters = counters(cpu_root, &mut batch);
            if counters.is_empty() {
                batch.notes.push("Intel thermal counters: источник не предоставлен ядром/оборудованием; это не подтверждение отсутствия троттлинга".into());
            }
            batch.readings.extend(self.events.record(counters, now));
            if batch.readings.iter().all(|row| row.celsius.is_none()) {
                batch.notes.push("hwmon/thermal: доступные температурные значения не предоставлены (в том числе возможное ограничение VM/WSL)".into());
            }
            batch
        }
    }
    #[cfg(test)]
    mod tests {
        use super::*;
        fn write(path: &Path, value: &str) {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, value).unwrap();
        }
        #[test]
        fn coretemp_uses_the_package_of_its_own_device_and_keeps_raw_labels_searchable() {
            let dir = tempfile::tempdir().unwrap();
            for (n, driver, label) in [
                (0, "coretemp", "Core 3"),
                (1, "coretemp", "Core 3"),
                (2, "k10temp", "Tccd1"),
                (3, "k10temp", "Core 3"),
            ] {
                let chip = dir.path().join(format!("hwmon{n}"));
                write(&chip.join("name"), driver);
                write(&chip.join("temp1_input"), "68000");
                write(&chip.join("temp1_label"), &format!("Package id {n}"));
                write(&chip.join("temp2_input"), "52000");
                write(&chip.join("temp2_label"), label);
            }
            let mut batch = Batch::default();
            hwmon(dir.path(), &mut batch);
            let rows: Vec<_> = batch
                .readings
                .iter()
                .filter(|r| r.celsius == Some(52.))
                .collect();
            assert_eq!(rows[0].label, "Ядро 3 · пакет 0");
            assert_eq!(rows[1].label, "Ядро 3 · пакет 1");
            assert!(
                batch
                    .readings
                    .iter()
                    .any(|r| r.label == "Пакет CPU 0" && r.source.contains("Package id 0"))
            );
            assert!(rows[0].source.contains("Core 3"));
            assert_eq!(
                rows[0].core,
                Some(crate::cpu::CoreId {
                    package: 0,
                    number: 3
                })
            );
            assert_eq!(
                rows[1].core,
                Some(crate::cpu::CoreId {
                    package: 1,
                    number: 3
                })
            );
            assert!(rows[2].core.is_none() && rows[3].core.is_none());
            assert!(
                batch
                    .readings
                    .iter()
                    .filter(|r| r.celsius == Some(68.))
                    .all(|r| r.core.is_none())
            );
        }
        #[test]
        fn hwmon_scales_nonthermal_channels_without_treating_them_as_heat() {
            let root = tempfile::tempdir().unwrap();
            let chip = root.path().join("hwmon1");
            write(&chip.join("name"), "amdgpu");
            for (field, raw) in [
                ("fan1", "0"),
                ("in0", "925"),
                ("power1", "45500000"),
                ("freq1", "2100000000"),
            ] {
                write(&chip.join(format!("{field}_input")), raw);
            }
            let mut batch = Batch::default();
            assert!(hwmon(root.path(), &mut batch).is_empty());
            assert_eq!(batch.readings.len(), 4);
            for pair in [(0., "об/мин"), (0.925, "В"), (45.5, "Вт"), (2100., "МГц")] {
                assert!(batch.readings.iter().any(|r| r.extra == Some(pair)));
            }
            assert!(
                batch
                    .readings
                    .iter()
                    .all(|r| r.group == ThermalGroup::Gpu && r.celsius.is_none())
            );
        }
        #[test]
        fn hwmon_units_mirrored_zones_and_cpu_topology_are_handled_without_double_counts() {
            let dir = tempfile::tempdir().unwrap();
            let hwmon_root = dir.path().join("hwmon");
            let zones_root = dir.path().join("thermal");
            let cpu_root = dir.path().join("cpu");
            let zone = zones_root.join("thermal_zone0");
            let sensor = zone.join("hwmon0");
            write(&sensor.join("name"), "acpitz");
            write(&sensor.join("temp1_input"), "42500");
            write(&sensor.join("temp1_label"), "Board sensor");
            write(&sensor.join("temp2_input"), "1700");
            write(&sensor.join("temp2_type"), "4");
            write(&zone.join("type"), "acpitz");
            write(&zone.join("temp"), "42500");
            std::fs::create_dir_all(&hwmon_root).unwrap();
            std::os::unix::fs::symlink(&sensor, hwmon_root.join("hwmon0")).unwrap();
            for cpu in 0..2 {
                let root = cpu_root.join(format!("cpu{cpu}"));
                write(&root.join("topology/physical_package_id"), "0");
                write(&root.join("topology/core_id"), "0");
                write(&root.join("thermal_throttle/core_throttle_count"), "10");
                write(&root.join("thermal_throttle/package_throttle_count"), "20");
            }
            let mut source = Platform::default();
            let now = Instant::now();
            let first = source.sample_paths(&hwmon_root, &zones_root, &cpu_root, now);
            assert_eq!(
                first.readings.len(),
                4,
                "two hwmon channels + deduplicated core/package"
            );
            assert_eq!(
                first
                    .readings
                    .iter()
                    .filter(|row| row.celsius == Some(42.5))
                    .count(),
                1
            );
            assert!(
                first
                    .readings
                    .iter()
                    .any(|row| row.label == "acpitz: Board sensor"
                        && row.group == ThermalGroup::Zones)
            );
            assert!(
                first
                    .readings
                    .iter()
                    .any(|row| row.label == "acpitz: temp2" && row.celsius.is_none())
            );
            assert!(
                first
                    .notes
                    .iter()
                    .any(|note| note.contains("analog thermistor"))
            );
            assert!(
                first
                    .readings
                    .iter()
                    .all(|row| row.thermal_events.is_none() && row.throttled.is_none())
            );
            for cpu in 0..2 {
                write(
                    &cpu_root.join(format!("cpu{cpu}/thermal_throttle/package_throttle_count")),
                    "21",
                );
            }
            let next = source.sample_paths(
                &hwmon_root,
                &zones_root,
                &cpu_root,
                now + Duration::from_secs(5),
            );
            assert_eq!(
                next.readings
                    .iter()
                    .find(|row| row.id == "package:0")
                    .unwrap()
                    .thermal_events,
                Some(1)
            );
            assert_eq!(
                next.readings
                    .iter()
                    .find(|row| row.id == "core:0:0")
                    .unwrap()
                    .thermal_events,
                Some(0)
            );
            std::fs::remove_file(sensor.join("temp1_input")).unwrap();
            std::fs::remove_file(zone.join("temp")).unwrap();
            let failed = source.sample_paths(
                &hwmon_root,
                &zones_root,
                &cpu_root,
                now + Duration::from_secs(10),
            );
            assert!(
                failed.readings.iter().all(|row| row.celsius.is_none()),
                "failed sensors kept stale temperature"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_thermal_sources_and_worker_report_real_values_or_explicit_unavailability() {
        let stopped = Arc::new(AtomicBool::new(false));
        let sampler = ThermalSampler::start(Arc::clone(&stopped));
        let deadline = Instant::now() + Duration::from_secs(8);
        let snapshot = loop {
            let snapshot = sampler.snapshot();
            if snapshot.updated_at.is_some() {
                break snapshot;
            }
            assert!(
                Instant::now() < deadline,
                "Thermal worker did not publish bounded result"
            );
            std::thread::sleep(Duration::from_millis(20));
        };
        stopped.store(true, Ordering::Relaxed);
        assert!(snapshot.readings.len() <= MAX_READINGS);
        assert!(!snapshot.status.is_empty());
        assert!(snapshot.readings.iter().all(|row| {
            row.celsius
                .is_none_or(|value| value.is_finite() && value > -273.15)
        }));
        eprintln!(
            "Native thermal sources: {}\n{:?}",
            snapshot.status, snapshot.readings
        );
        if std::env::var_os("PC_ACTIVITY_REQUIRE_NVIDIA_THERMAL").is_some() {
            assert!(
                snapshot
                    .readings
                    .iter()
                    .any(|row| row.id.starts_with("nvidia:")
                        && row.celsius.is_some()
                        && row.throttled.is_some()),
                "NVIDIA thermal source required"
            );
        }
        #[cfg(target_os = "windows")]
        if std::env::var_os("PC_ACTIVITY_REQUIRE_WINDOWS_ACPI").is_some() {
            assert!(
                snapshot
                    .readings
                    .iter()
                    .any(|row| row.id.starts_with("acpi:")
                        && row.celsius.is_some()
                        && row.throttled.is_none()),
                "ACPI zone source required"
            );
        }
    }

    #[test]
    fn group_maximum_identifies_the_fresh_temperature_that_drives_alerts() {
        let at = Instant::now();
        let mut sample = ThermalSnapshot {
            updated_at: Some(at),
            ..Default::default()
        };
        for (group, id, value) in [
            (ThermalGroup::Cpu, "package", Some(61.5)),
            (ThermalGroup::Cpu, "core", Some(52.)),
            (ThermalGroup::Cpu, "missing", None),
            (ThermalGroup::Cpu, "invalid", Some(f64::NAN)),
            (ThermalGroup::Zones, "acpi", Some(85.)),
        ] {
            sample.readings.push(ThermalReading {
                group,
                id: id.into(),
                celsius: value,
                ..Default::default()
            });
        }
        let until = at + FRESH_FOR;
        let (r, value) = sample.hottest_reading(ThermalGroup::Cpu, until).unwrap();
        assert_eq!(r.id, "package");
        assert_eq!(value, 61.5);
        assert_eq!(sample.hottest(ThermalGroup::Cpu, until), Some(value));
        assert_eq!(sample.hottest(ThermalGroup::Memory, until), None);
        assert!(
            sample
                .hottest_reading(ThermalGroup::Cpu, until + Duration::from_nanos(1))
                .is_none()
        );
    }
    #[test]
    fn host_trends_advance_once_per_sensor_sample_and_reset_on_missing_cpu() {
        let at = Instant::now();
        let mut cache = ThermalSnapshot::default();
        let mut sensors = ThermalSnapshot::default();
        for (offset, cpu) in [(0, Some(30.)), (5, Some(40.)), (10, None), (15, Some(50.))] {
            let now = at + Duration::from_secs(offset);
            let mut next = ThermalSnapshot {
                updated_at: Some(now),
                ..Default::default()
            };
            next.extend_trends(&sensors);
            sensors = next;
            cache.update_host(&sensors, now, cpu, 1, 2);
            cache.update_host(&sensors, now, Some(80.), 1, 2);
            if offset == 5 {
                assert_eq!(&*cache.readings[0].trend, &[30., 40.]);
            }
        }
        assert_eq!(&*cache.readings[0].trend, &[50.]);
        assert_eq!(cache.readings[1].trend.len(), 4);
    }
    #[test]
    fn a_skipped_hardware_poll_cannot_shift_host_values_onto_another_sample() {
        let at = Instant::now();
        let mut host = ThermalSnapshot::default();
        let mut sensors = ThermalSnapshot::default();
        for i in 0..4 {
            let now = at + Duration::from_secs(5 * i);
            let mut next = ThermalSnapshot {
                updated_at: Some(now),
                readings: vec![ThermalReading {
                    id: "gpu".into(),
                    extra: Some((i as f64, "%")),
                    trend: Arc::from([i as f64]),
                    ..Default::default()
                }],
                ..Default::default()
            };
            next.extend_trends(&sensors);
            sensors = next;
            if i != 1 {
                host.update_host(&sensors, now, Some(10. + i as f64), 1, 2);
            }
        }
        assert_eq!(&*sensors.readings[0].trend, &[0., 1., 2., 3.]);
        assert_eq!(&*host.readings[0].trend, &[12., 13.]);
        assert_eq!(host.readings[1].trend.len(), 2);
    }
    #[test]
    fn a_changed_source_with_the_same_id_and_label_starts_a_new_trend() {
        let at = Instant::now();
        let sample = |at, source: &str, v| ThermalSnapshot {
            updated_at: Some(at),
            readings: vec![ThermalReading {
                id: "cpu0".into(),
                label: "CPU 0".into(),
                source: source.into(),
                trend: Arc::from([v]),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut current = sample(at + Duration::from_secs(5), "new", 42.);
        current.extend_trends(&sample(at, "old", 55.));
        assert_eq!(&*current.readings[0].trend, &[42.]);
        current.readings[0].core = Some(crate::cpu::CoreId {
            package: 0,
            number: 1,
        });
        current.extend_trends(&sample(at, "new", 55.));
        assert_eq!(&*current.readings[0].trend, &[42.]);
    }
    #[test]
    fn trends_expire_and_keep_only_last_sixty() {
        let now = Instant::now();
        let mut previous = ThermalSnapshot::default();
        for i in 0..65 {
            let mut current = ThermalSnapshot {
                updated_at: Some(now + Duration::from_secs(i)),
                readings: vec![ThermalReading {
                    trend: Arc::from([i as f64]),
                    ..Default::default()
                }],
                ..Default::default()
            };
            current.extend_trends(&previous);
            previous = current;
        }
        assert_eq!(previous.readings[0].trend.len(), 60);
        assert_eq!(previous.readings[0].trend[0], 5.);
        let mut next = previous.clone();
        next.updated_at = Some(now + Duration::from_secs(77));
        next.readings[0].trend = Arc::from([77.]);
        next.extend_trends(&previous);
        assert_eq!(next.readings[0].trend.len(), 1);
    }
    #[test]
    fn temperature_units_and_invalid_values_do_not_become_zero() {
        assert_eq!(celsius(45.0), Some(45.0));
        assert!((kelvin(339.0).unwrap() - 65.85).abs() < 0.001);
        assert_eq!(kelvin(0.0), None);
        assert_eq!(celsius(f64::NAN), None);
        assert_eq!(celsius(f64::INFINITY), None);
        assert_eq!(celsius(-999.0), None);
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn thermal_event_counters_never_claim_current_throttling_and_break_on_resets_gaps() {
        let mut ledger = EventLedger::default();
        let now = Instant::now();
        let counter = |value, path: &str| {
            vec![EventCounter {
                id: "package:0".into(),
                label: "Package 0".into(),
                path: path.into(),
                value,
            }]
        };
        assert_eq!(
            ledger.record(counter(10, "cpu0"), now)[0].thermal_events,
            None
        );
        let next = ledger.record(counter(12, "cpu0"), now + Duration::from_secs(5));
        assert_eq!(next[0].thermal_events, Some(2));
        assert_eq!(next[0].throttled, None);
        assert_eq!(
            ledger.record(counter(12, "cpu0"), now + Duration::from_secs(10))[0].thermal_events,
            Some(0)
        );
        assert_eq!(
            ledger.record(counter(1, "cpu0"), now + Duration::from_secs(15))[0].thermal_events,
            None
        );
        assert_eq!(
            ledger.record(counter(10, "cpu1"), now + Duration::from_secs(20))[0].thermal_events,
            None
        );
        assert_eq!(
            ledger.record(counter(20, "cpu1"), now + Duration::from_secs(40))[0].thermal_events,
            None
        );
        ledger.record(Vec::new(), now + Duration::from_secs(45));
        assert_eq!(
            ledger.record(counter(21, "cpu1"), now + Duration::from_secs(50))[0].thermal_events,
            None
        );
    }
}
