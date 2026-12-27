//! Shared, renderer-independent history contracts. Times are UTC Unix seconds.
use crate::metrics::MetricKind;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

/// Duration-weighted measurements. Integral is value * observed seconds.
#[derive(Clone, Debug, Default)]
pub struct HistoricalMetric {
    pub average: f64,
    pub peak: f64,
    pub observed_secs: f64,
    pub integral: f64,
}

#[derive(Clone, Debug, Default)]
pub struct DeviceHistory {
    pub id: String,
    pub name: String,
    pub metrics: BTreeMap<MetricKind, HistoricalMetric>,
}

pub const BUCKET_SECONDS: i64 = 30;
pub const MAX_COMPARISON_APPS: usize = 8;

/// Persistent application identity. A path must never match by name alone.
pub fn application_key(name: &str, executable: &str) -> String {
    let (kind, value) = if executable.is_empty() {
        ("name", name)
    } else {
        ("path", executable)
    };
    #[cfg(target_os = "windows")]
    let value = value.to_lowercase();
    format!("{kind}:{value}")
}

/// Resource shared by the history query and display. RamPercent is used
/// only for the memory overlay on a percentage axis.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Metric {
    #[default]
    Cpu,
    Ram,
    Traffic,
    Download,
    Upload,
    Gpu,
    Read,
    Write,
    RamPercent(u64),
}

impl Metric {
    pub fn io(self) -> MetricKind {
        if self == Self::Read {
            MetricKind::IoRead
        } else {
            MetricKind::IoWrite
        }
    }

    pub fn weight(self, a: &ApplicationSummary) -> Option<f64> {
        match self {
            Self::Cpu => a.cpu_seconds,
            Self::Ram | Self::RamPercent(_) => Some(a.ram_avg? * a.ram_observed_secs),
            Self::Traffic => Some(a.uploaded_bytes? + a.downloaded_bytes?),
            Self::Download => a.downloaded_bytes,
            Self::Upload => a.uploaded_bytes,
            Self::Gpu => None,
            Self::Read | Self::Write => Some(a.metrics.get(&self.io())?.integral),
        }
    }

    pub fn measured(self, a: &ApplicationSummary) -> f64 {
        match self {
            Self::Cpu => a.cpu_observed_secs,
            Self::Ram | Self::RamPercent(_) => a.ram_observed_secs,
            Self::Gpu => a.gpu_observed_secs,
            Self::Read | Self::Write => a.metrics.get(&self.io()).map_or(0., |m| m.observed_secs),
            _ => a.network_observed_secs,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistoryConfig {
    pub enabled: bool,
    pub retention_days: u32,
    /// An unreadable preference file requires explicit recovery before any deletion.
    pub protected: bool,
}
impl Default for HistoryConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            retention_days: 1,
            protected: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HistoryQuery {
    /// Fetch at most four measured leaders from the same window as the series.
    /// Mutually exclusive with explicit application_ids.
    pub leaders_by: Option<Metric>,
    pub request_id: u64,
    pub from: i64,
    pub to: i64,
    pub application_ids: Vec<i64>,
}

#[derive(Clone, Debug, Default)]
pub struct HistoryPoint {
    pub metrics: BTreeMap<MetricKind, HistoricalMetric>,
    pub timestamp: i64,
    pub duration_secs: f64,
    pub cpu_avg: Option<f64>,
    pub cpu_observed_secs: f64,
    pub cpu_peak: Option<f64>,
    pub ram_avg: Option<f64>,
    pub ram_observed_secs: f64,
    pub ram_peak: Option<u64>,
    pub gpu_avg: Option<f64>,
    pub gpu_observed_secs: f64,
    pub network_observed_secs: f64,
    pub down_bps: Option<f64>,
    pub up_bps: Option<f64>,
    pub downloaded_bytes: Option<f64>,
    pub uploaded_bytes: Option<f64>,
}

#[derive(Clone, Debug, Default)]
pub struct ApplicationSummary {
    pub metrics: BTreeMap<MetricKind, HistoricalMetric>,
    pub id: i64,
    pub name: String,
    pub executable: String,
    pub observed_secs: f64,
    pub cpu_avg: Option<f64>,
    pub cpu_observed_secs: f64,
    pub cpu_peak: Option<f64>,
    pub cpu_seconds: Option<f64>,
    pub ram_avg: Option<f64>,
    pub ram_observed_secs: f64,
    pub ram_peak: Option<u64>,
    pub gpu_avg: Option<f64>,
    pub gpu_observed_secs: f64,
    pub downloaded_bytes: Option<f64>,
    pub uploaded_bytes: Option<f64>,
    pub network_observed_secs: f64,
    pub last_seen: i64,
}

#[derive(Clone, Debug, Default)]
pub struct ApplicationSeries {
    pub application: ApplicationSummary,
    pub points: Vec<HistoryPoint>,
}

#[derive(Clone, Debug, Default)]
pub struct HistoryData {
    pub devices: Vec<DeviceHistory>,
    pub systems: Vec<HistoryPoint>,
    pub applications: Vec<ApplicationSummary>,
    pub series: Vec<ApplicationSeries>,
    pub earliest_timestamp: Option<i64>,
    pub latest_timestamp: Option<i64>,
    pub recorded_secs: f64,
    pub ram_total_bytes: u64,
}

#[derive(Clone, Debug, Default)]
pub struct HistoryStatus {
    pub ready: bool,
    pub enabled: bool,
    pub retention_days: u32,
    pub protected: bool,
    pub database_path: Option<PathBuf>,
    pub database_bytes: u64,
    pub dropped_samples: u64,
    pub lost_intervals: u64,
    pub write_error: Option<String>,
    pub clear_result: Option<(u64, bool)>,
    pub error: Option<String>,
}

impl HistoryStatus {
    pub fn warning(&self) -> bool {
        self.error.is_some() || self.write_error.is_some()
    }

    pub fn matches(&self, config: HistoryConfig) -> bool {
        self.ready
            && self.enabled == config.enabled
            && self.retention_days == config.retention_days
            && self.protected == config.protected
    }
}

#[derive(Clone, Debug, Default)]
pub struct HistoryView {
    pub request_id: u64,
    /// Query outcome is independent from sticky recording/storage warnings.
    pub query_error: Option<String>,
    /// Status-only updates must never duplicate the displayed time series.
    pub data: Arc<HistoryData>,
    pub status: HistoryStatus,
}
