use crate::model::SortColumn;
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ChartOptions {
    pub overlay: bool,
    pub split: bool,
    pub extra: Option<usize>,
    pub nearest: bool,
    pub volume: bool,
    pub ceiling: Option<f64>,
    pub auto_scale: bool,
    pub unit: u8,
    pub step: u8,
    pub smoothing: u8,
    pub peaks: u8,
    pub fill: bool,
    pub hide_legend: bool,
    pub hide_cursor: bool,
    pub colors: [Option<[u8; 3]>; 8],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub start_hidden: bool,
    pub charts: [ChartOptions; 8],
    pub process_columns: Vec<SortColumn>,
    pub close_to_tray: bool,
    pub alerts: crate::alerts::AlertConfig,
    pub poll_interval_ms: u64,
    pub enable_linux_traffic: bool,
    pub enable_windows_traffic: bool,
    pub network_setup_complete: bool,
    pub history_enabled: bool,
    pub history_retention_days: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            start_hidden: false,
            charts: Default::default(),
            process_columns: SortColumn::BASIC.to_vec(),
            close_to_tray: true,
            alerts: crate::alerts::AlertConfig::default(),
            poll_interval_ms: 2000,
            enable_linux_traffic: false,
            enable_windows_traffic: false,
            network_setup_complete: false,
            history_enabled: true,
            history_retention_days: 1,
        }
    }
}

pub struct LoadedSettings {
    pub settings: Settings,
    pub recovery: Option<String>,
    pub initial_save: Option<SaveKind>,
}

impl LoadedSettings {
    fn protected(error: impl ToString) -> Self {
        Self {
            settings: Settings::default().without_recording(),
            recovery: Some(error.to_string()),
            initial_save: None,
        }
    }
}

impl Settings {
    pub fn without_recording(mut self) -> Self {
        self.history_enabled = false;
        self.history_retention_days = 7;
        self
    }

    pub fn network_enabled(&self) -> bool {
        (cfg!(target_os = "linux") && self.enable_linux_traffic)
            || (cfg!(target_os = "windows") && self.enable_windows_traffic)
    }

    pub fn should_offer_network_setup(&self) -> bool {
        !self.network_setup_complete && !self.network_enabled()
    }

    pub fn choose_network(&mut self, enabled: bool) {
        self.network_setup_complete = true;
        if cfg!(target_os = "linux") {
            self.enable_linux_traffic = enabled;
        }
        if cfg!(target_os = "windows") {
            self.enable_windows_traffic = enabled;
        }
    }

    pub fn file_path() -> Option<PathBuf> {
        ProjectDirs::from("dev", "97Dmitry", "PCActivityScanner")
            .map(|dirs| dirs.config_dir().join("settings.json"))
    }

    pub fn load() -> LoadedSettings {
        let Some(path) = Self::file_path() else {
            return LoadedSettings::protected("Settings directory is unavailable");
        };
        let history_exists = crate::history::HistoryService::database_path()
            .is_none_or(|db| db.try_exists().unwrap_or(true));
        Self::load_from(&path, history_exists)
    }

    fn load_from(path: &Path, history_exists: bool) -> LoadedSettings {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound && !history_exists => {
                return LoadedSettings {
                    settings: Self::default().validated(),
                    recovery: None,
                    initial_save: Some(SaveKind::FirstRun),
                };
            }
            Err(error) => return LoadedSettings::protected(error),
        };
        // Serde defaults still support pre-history settings on an upgrade.
        // With existing data, a missing policy must not imply one-day expiry.
        #[derive(Deserialize)]
        struct Policy {
            history_retention_days: Option<u32>,
            history_enabled: Option<bool>,
        }
        let complete = serde_json::from_slice::<Policy>(&bytes)
            .is_ok_and(|p| p.history_enabled.is_some() && p.history_retention_days.is_some());
        if !complete && history_exists {
            return LoadedSettings::protected("Missing or invalid history settings");
        }
        match serde_json::from_slice::<Self>(&bytes) {
            Ok(settings) if [1, 3, 7].contains(&settings.history_retention_days) => {
                LoadedSettings {
                    settings: settings.validated(),
                    recovery: None,
                    initial_save: (!complete).then_some(SaveKind::Upgrade),
                }
            }
            Ok(_) => LoadedSettings::protected("Invalid history retention period"),
            Err(error) => LoadedSettings::protected(error),
        }
    }

    pub fn validated(mut self) -> Self {
        self.process_columns = SortColumn::ALL
            .into_iter()
            .map(|(c, _)| c)
            .filter(|&c| c == SortColumn::Name || self.process_columns.contains(&c))
            .collect();
        for (index, c) in self.charts.iter_mut().enumerate() {
            c.extra = c.extra.filter(|&v| v < 8 && v != index);
            c.ceiling = c.ceiling.filter(|v| v.is_finite() && *v > 0. && *v <= 1e18);
            c.unit = c.unit.min(3);
            c.step = c.step.min(3);
            c.volume &= matches!(index, 2..=4 | 6..=7);
            // Traffic (combined, incoming, outgoing) and GPU only record averages.
            c.peaks = if matches!(index, 2..=5) {
                0
            } else {
                c.peaks.min(2)
            };
            c.smoothing = c.smoothing.clamp(1, 10);
        }
        self.alerts = self.alerts.validated();
        if ![1000, 2000, 5000].contains(&self.poll_interval_ms) {
            self.poll_interval_ms = 2000;
        }
        if ![1, 3, 7].contains(&self.history_retention_days) {
            self.history_retention_days = 7;
            self.history_enabled = false;
        }
        self
    }

    #[cfg(test)]
    fn save_to(&self, path: &Path) -> Result<(), String> {
        self.write(path, SaveKind::Normal).map(|_| ())
    }

    fn write(&self, path: &Path, kind: SaveKind) -> Result<Option<PathBuf>, String> {
        let parent = path
            .parent()
            .ok_or("Settings path has no parent directory")?;
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        // Recovery must be safe even if the first write failed while the
        // application still held its fresh-install defaults.
        let safe;
        let settings = if kind == SaveKind::Recover {
            safe = self.clone().without_recording();
            &safe
        } else {
            self
        };
        let contents = serde_json::to_vec_pretty(settings).map_err(|e| e.to_string())?;
        // Keep the old file intact until replacement succeeds, on Windows too.
        let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
        tmp.write_all(&contents).map_err(|e| e.to_string())?;
        tmp.as_file().sync_all().map_err(|e| e.to_string())?;
        let mut backup = None;
        if kind == SaveKind::Recover && path.try_exists().map_err(|e| e.to_string())? {
            let mut original = fs::File::open(path).map_err(|e| e.to_string())?;
            let mut copy = tempfile::Builder::new()
                .prefix("settings.json.backup-")
                .tempfile_in(parent)
                .map_err(|e| e.to_string())?;
            std::io::copy(&mut original, &mut copy).map_err(|e| e.to_string())?;
            copy.as_file().sync_all().map_err(|e| e.to_string())?;
            backup = Some(copy.keep().map_err(|e| e.to_string())?.1);
        }
        if kind == SaveKind::FirstRun || (kind == SaveKind::Recover && backup.is_none()) {
            tmp.persist_noclobber(path).map_err(|e| e.to_string())?;
        } else {
            tmp.persist(path).map_err(|e| e.to_string())?;
        }
        Ok(backup)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SaveKind {
    Normal,
    FirstRun,
    Upgrade,
    Recover,
}

type SaveResult = Result<Option<PathBuf>, String>;

/// One operation on the writer and at most one newer snapshot on the UI.
/// The application polls completion even during shutdown; no GUI fsync.
pub struct SettingsWriter {
    jobs: SyncSender<(Settings, SaveKind)>,
    results: Receiver<SaveResult>,
    active: Option<SaveKind>,
    latest: Option<Settings>,
}

impl SettingsWriter {
    pub fn new() -> Self {
        Self::at(Settings::file_path())
    }

    fn at(path: Option<PathBuf>) -> Self {
        let (jobs, worker) = mpsc::sync_channel::<(Settings, SaveKind)>(1);
        let (done, results) = mpsc::sync_channel(1);
        let _ = std::thread::Builder::new()
            .name("settings-writer".into())
            .spawn(move || {
                for (settings, kind) in worker {
                    let result = path
                        .as_deref()
                        .ok_or_else(|| "Settings directory is unavailable".to_string())
                        .and_then(|path| settings.write(path, kind));
                    if done.send(result).is_err() {
                        break;
                    }
                }
            });
        Self {
            jobs,
            results,
            active: None,
            latest: None,
        }
    }

    pub fn busy(&self) -> bool {
        self.active.is_some()
    }

    pub fn submit(&mut self, settings: &Settings, kind: SaveKind) {
        if self.busy() {
            debug_assert_eq!(kind, SaveKind::Normal);
            self.latest = Some(settings.clone());
        } else {
            self.active = Some(kind);
            // A disconnected worker is reported by poll, including spawn failure.
            let _ = self.jobs.try_send((settings.clone(), kind));
        }
    }

    pub fn poll(&mut self) -> Option<(SaveKind, SaveResult)> {
        let kind = self.active?;
        let result = match self.results.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("Settings writer disconnected".into()),
        };
        self.active = None;
        if let Some(latest) = self.latest.take()
            && (result.is_ok() || kind == SaveKind::Normal)
        {
            self.submit(&latest, SaveKind::Normal);
        }
        Some((kind, result))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn process_columns_use_names_and_always_keep_the_process_visible() {
        use crate::metrics::MetricKind::IoRead;
        use crate::model::SortColumn::{Cpu, Metric, Name, Pid, Up};
        let legacy: Settings = serde_json::from_str("{}").unwrap();
        assert!(legacy.process_columns.contains(&Cpu));
        assert!(legacy.process_columns.contains(&Pid));
        let preferences: Settings = serde_json::from_str(
            r#"{"process_columns":["Up",{"Metric":"IoRead"},"Up",{"Metric":"DiskActive"}]}"#,
        )
        .unwrap();
        let expected = vec![Name, Up, Metric(IoRead)];
        let saved = preferences.validated();
        assert_eq!(saved.process_columns, expected);
        let reloaded: Settings =
            serde_json::from_slice(&serde_json::to_vec(&saved).unwrap()).unwrap();
        assert_eq!(reloaded.process_columns, expected);
    }

    #[test]
    fn chart_preferences_are_isolated_and_validated_after_loading() {
        let mut settings = super::Settings::default();
        settings.charts[1].colors[7] = Some([0, 10, 250]);
        settings.charts[1].extra = Some(1);
        settings.charts[2].extra = Some(8);
        settings.charts[2].step = 255;
        settings.charts[2].peaks = 1;
        settings.charts[0].volume = true;
        settings.charts[2].volume = true;
        settings.charts[3].ceiling = Some(-1.);
        let loaded =
            serde_json::from_str::<super::Settings>(&serde_json::to_string(&settings).unwrap())
                .unwrap()
                .validated();
        assert_eq!(loaded.charts[0].colors[7], None);
        assert_eq!(loaded.charts[1].colors[7], Some([0, 10, 250]));
        assert_eq!(loaded.charts[1].extra, None);
        assert_eq!(loaded.charts[2].extra, None);
        assert_eq!(loaded.charts[2].step, 3);
        assert_eq!(loaded.charts[2].peaks, 0);
        assert!(!loaded.charts[0].volume);
        assert!(loaded.charts[2].volume);
        assert_eq!(loaded.charts[3].ceiling, None);
    }
    use super::*;

    #[test]
    fn damaged_settings_must_not_enable_recording_or_shorter_retention() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        for broken in [
            r#"{"history_enabled":false,"history_retention_days":7,"charts":[]}"#,
            r#"{"history_enabled":true,"history_retention_days":0}"#,
            "{",
        ] {
            fs::write(&path, broken).unwrap();
            let loaded = Settings::load_from(&path, true);
            assert!(loaded.recovery.is_some());
            let settings = loaded.settings;
            assert!(!settings.history_enabled);
            assert_eq!(settings.history_retention_days, 7);
            assert_eq!(fs::read_to_string(&path).unwrap(), broken);
        }
    }

    #[test]
    fn only_fresh_installations_can_default_the_recording_policy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let fresh = Settings::load_from(&path, false);
        assert_eq!(fresh.initial_save, Some(SaveKind::FirstRun));
        assert!(fresh.settings.history_enabled);
        assert!(Settings::load_from(&path, true).recovery.is_some());
        fs::write(&path, r#"{"close_to_tray": false}"#).unwrap();
        assert!(Settings::load_from(&path, true).recovery.is_some());
        let legacy = Settings::load_from(&path, false);
        assert_eq!(legacy.initial_save, Some(SaveKind::Upgrade));
        assert!(!legacy.settings.close_to_tray);
        assert!(fresh.settings.write(&path, SaveKind::FirstRun).is_err());
        legacy.settings.save_to(&path).unwrap();
        assert!(Settings::load_from(&path, true).recovery.is_none());
        assert!(Settings::load_from(dir.path(), false).recovery.is_some());
    }

    #[test]
    fn explicit_recovery_preserves_original_and_keeps_recording_off() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, b"damaged").unwrap();
        let protected = Settings::load_from(&path, true);
        let backup = protected
            .settings
            .write(&path, SaveKind::Recover)
            .unwrap()
            .unwrap();
        assert_eq!(fs::read(backup).unwrap(), b"damaged");
        let loaded = Settings::load_from(&path, true);
        assert!(loaded.recovery.is_none());
        assert!(!loaded.settings.history_enabled);
        assert_eq!(loaded.settings.history_retention_days, 7);
    }

    #[test]
    fn recovery_never_persists_unconfirmed_first_run_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let initial = Settings::load_from(&path, false);
        assert!(initial.settings.history_enabled);
        initial.settings.write(&path, SaveKind::Recover).unwrap();
        let recovered = Settings::load_from(&path, true);
        assert!(recovered.recovery.is_none());
        assert!(!recovered.settings.history_enabled);
        assert_eq!(recovered.settings.history_retention_days, 7);
    }

    #[test]
    fn failed_initial_save_cannot_overwrite_another_instances_settings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let initial = Settings::load_from(&path, false);
        let other = br#"{"history_enabled":false,"history_retention_days":7}"#;
        fs::write(&path, other).unwrap();
        let mut writer = SettingsWriter::at(Some(path.clone()));
        writer.submit(&initial.settings, initial.initial_save.unwrap());
        writer.submit(&initial.settings, SaveKind::Normal);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while writer.busy() {
            if let Some((kind, result)) = writer.poll() {
                assert_eq!(kind, SaveKind::FirstRun);
                assert!(result.is_err());
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(fs::read(path).unwrap(), other);
    }

    #[test]
    fn slow_settings_writer_processes_only_the_first_and_latest_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut writer = SettingsWriter::at(Some(path.clone()));
        let mut settings = Settings::default();
        for index in 0..100 {
            settings.poll_interval_ms = if index == 99 { 5000 } else { 1000 };
            writer.submit(&settings, SaveKind::Normal);
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut completions = 0;
        while writer.busy() {
            if let Some((_, result)) = writer.poll() {
                result.unwrap();
                completions += 1;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(completions, 2);
        assert_eq!(
            Settings::load_from(&path, true).settings.poll_interval_ms,
            5000
        );
    }

    #[test]
    fn legacy_settings_leave_alerts_off_and_explicit_preferences_round_trip() {
        let legacy: Settings = serde_json::from_str(r#"{"close_to_tray":false}"#).unwrap();
        assert!(!legacy.alerts.enabled);
        assert!(!legacy.alerts.desktop);
        let mut configured = legacy;
        configured.alerts.enabled = true;
        configured.alerts.rules[0].duration_secs = 42;
        let decoded: Settings =
            serde_json::from_str(&serde_json::to_string(&configured).unwrap()).unwrap();
        assert!(decoded.alerts.enabled);
        assert!(!decoded.alerts.desktop);
        assert_eq!(decoded.alerts.rules[0].duration_secs, 42);
        assert!(!decoded.close_to_tray);
    }

    #[test]
    fn legacy_disabled_network_offers_setup_without_requesting_privileges() {
        let config: Settings = serde_json::from_str(
            r#"{"enable_linux_traffic":false,"enable_windows_traffic":false}"#,
        )
        .unwrap();
        assert!(config.should_offer_network_setup());
        assert!(!config.network_enabled());
    }

    #[test]
    fn explicit_off_survives_reload_and_does_not_offer_setup() {
        let mut config = Settings::default();
        config.choose_network(false);
        let restored: Settings =
            serde_json::from_str(&serde_json::to_string(&config).unwrap()).unwrap();
        assert!(!restored.network_enabled());
        assert!(!restored.should_offer_network_setup());
    }

    #[test]
    fn network_consent_persists_for_retry_and_future_launches() {
        let mut config = Settings::default();
        config.choose_network(true);
        let restored: Settings =
            serde_json::from_str(&serde_json::to_string(&config).unwrap()).unwrap();
        assert!(restored.network_enabled());
        assert!(!restored.should_offer_network_setup());
    }

    #[test]
    fn existing_settings_enable_one_day_history_by_default() {
        let old_json =
            r#"{"close_to_tray":false,"poll_interval_ms":5000,"enable_linux_traffic":true}"#;
        let config: Settings = serde_json::from_str(old_json).unwrap();
        let saved = serde_json::to_value(config.validated()).unwrap();
        assert_eq!(saved["enable_windows_traffic"], false);
        assert_eq!(saved["history_enabled"], true);
        assert_eq!(saved["history_retention_days"], 1);
        assert_eq!(saved["poll_interval_ms"], 5000);
    }

    #[test]
    fn history_preferences_round_trip_without_enabling_recording() {
        let config: Settings =
            serde_json::from_str(r#"{"history_enabled":false,"history_retention_days":7}"#)
                .unwrap();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        config.validated().save_to(&path).unwrap();
        let loaded: Settings = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        let saved = serde_json::to_value(loaded.validated()).unwrap();
        assert_eq!(saved["history_enabled"], false);
        assert_eq!(saved["history_retention_days"], 7);
    }

    #[test]
    fn unsupported_history_retention_never_shortens_existing_history() {
        for (requested, expected) in [(0, 7), (1, 1), (2, 7), (3, 3), (7, 7), (365, 7)] {
            let config: Settings = serde_json::from_value(serde_json::json!({
                "history_retention_days": requested,
            }))
            .unwrap();
            let saved = serde_json::to_value(config.validated()).unwrap();
            assert_eq!(
                saved["history_retention_days"], expected,
                "requested {requested}"
            );
        }
    }

    #[test]
    fn invalid_interval_does_not_create_busy_loop() {
        let config = Settings {
            poll_interval_ms: 0,
            ..Settings::default()
        }
        .validated();
        assert_eq!(config.poll_interval_ms, 2000);
    }

    #[test]
    fn saving_does_not_overwrite_an_unrelated_temporary_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        let unrelated = directory.path().join("settings.json.tmp");
        fs::write(&unrelated, b"do not overwrite").unwrap();
        Settings::default().save_to(&path).unwrap();
        assert_eq!(fs::read(&unrelated).unwrap(), b"do not overwrite");
    }

    #[test]
    fn repeated_save_replaces_existing_settings() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        Settings::default().save_to(&path).unwrap();
        Settings {
            poll_interval_ms: 5000,
            close_to_tray: false,
            ..Settings::default()
        }
        .save_to(&path)
        .unwrap();
        let saved: Settings = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(saved.poll_interval_ms, 5000);
        assert!(!saved.close_to_tray);
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    }

    #[test]
    fn failed_replacement_keeps_existing_contents_and_cleans_temp_file() {
        let directory = tempfile::tempdir().unwrap();
        let destination = directory.path().join("settings.json");
        fs::create_dir(&destination).unwrap();
        let existing = destination.join("keep.json");
        fs::write(&existing, b"existing settings").unwrap();
        assert!(Settings::default().save_to(&destination).is_err());
        assert_eq!(fs::read(existing).unwrap(), b"existing settings");
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    }
}
