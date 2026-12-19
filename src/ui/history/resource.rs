use super::*;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Metric {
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
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Ranking {
    #[default]
    Contribution,
    Mean,
    Peak,
    Volume,
    Measured,
}
impl Ranking {
    pub fn label(self) -> &'static str {
        match self {
            Self::Contribution => "Вклад",
            Self::Mean => "Среднее",
            Self::Peak => "Пик",
            Self::Volume => "Объём",
            Self::Measured => "Измерено",
        }
    }
    pub fn format(self, m: Metric, v: Option<f64>) -> String {
        match self {
            Self::Contribution => v.map_or_else(|| "—".into(), |x| format!("{x:.1}%")),
            Self::Volume => optional_bytes(v),
            Self::Measured => v.map_or_else(|| "—".into(), duration),
            _ => v.map_or_else(|| "—".into(), |x| m.format(x)),
        }
    }
}
impl Metric {
    pub const ALL: [Self; 8] = [
        Self::Cpu,
        Self::Ram,
        Self::Traffic,
        Self::Download,
        Self::Upload,
        Self::Gpu,
        Self::Read,
        Self::Write,
    ];
    pub fn index(self) -> usize {
        Self::ALL.iter().position(|&x| x == self).unwrap_or(1)
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Cpu => "CPU",
            Self::Ram | Self::RamPercent(_) => "Память",
            Self::Traffic => "Трафик",
            Self::Download => "Приём",
            Self::Upload => "Отдача",
            Self::Gpu => "GPU",
            Self::Read => "Чтение",
            Self::Write => "Запись",
        }
    }
    pub fn help(self) -> &'static str {
        match self {
            Self::Cpu => {
                "Вклад — доля измеренного времени CPU всех приложений. Среднее — загрузка всего CPU за время наблюдения приложения."
            }
            Self::Ram | Self::RamPercent(_) => {
                "Вклад — доля байт-секунд резидентной памяти всех приложений. Общие страницы могут учитываться несколько раз."
            }
            Self::Gpu => {
                "Среднее по измерениям самого загруженного участника группы. Проценты GPU не суммируются."
            }
            Self::Read | Self::Write => self.io().description(),
            _ => {
                "Вклад — доля байтов выбранного направления среди всех измеренных приложений. Общий график показывает адаптеры. Средняя скорость — объём за время наблюдения."
            }
        }
    }
    pub fn ranks(self) -> &'static [Ranking] {
        use Ranking::*;
        match self {
            Self::Cpu | Self::Ram | Self::RamPercent(_) => &[Contribution, Mean, Peak],
            Self::Gpu => &[Mean],
            Self::Read | Self::Write => &[Volume, Mean, Peak],
            _ => &[Contribution, Mean, Volume],
        }
    }
    pub fn io(self) -> MetricKind {
        if self == Self::Read {
            MetricKind::IoRead
        } else {
            MetricKind::IoWrite
        }
    }
    pub fn peak(self, p: &HistoryPoint) -> Option<f64> {
        match self {
            Self::Cpu => p.cpu_peak,
            Self::Ram => p.ram_peak.map(|x| x as f64),
            Self::RamPercent(total) => p
                .ram_peak
                .filter(|_| total > 0)
                .map(|x| x as f64 * 100. / total as f64),
            Self::Read | Self::Write => Some(p.metrics.get(&self.io())?.peak),
            _ => None,
        }
    }
    fn weight(self, a: &ApplicationSummary) -> Option<f64> {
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
    pub fn total(self, data: &HistoryData) -> f64 {
        data.applications
            .iter()
            .filter_map(|a| self.weight(a))
            .sum()
    }
    pub fn score(self, a: &ApplicationSummary, rank: Ranking, total: f64) -> Option<f64> {
        let seconds = match self {
            Self::Cpu => a.cpu_observed_secs,
            Self::Ram | Self::RamPercent(_) => a.ram_observed_secs,
            Self::Gpu => a.gpu_observed_secs,
            Self::Read | Self::Write => a.metrics.get(&self.io())?.observed_secs,
            _ => a.network_observed_secs,
        };
        if seconds <= 0. {
            return None;
        }
        match rank {
            Ranking::Contribution => self
                .weight(a)
                .filter(|_| total > 0.)
                .map(|v| v / total * 100.),
            Ranking::Volume => self.weight(a),
            Ranking::Measured => Some(seconds),
            Ranking::Mean => match self {
                Self::Cpu => a.cpu_avg,
                Self::Ram | Self::RamPercent(_) => a.ram_avg,
                Self::Gpu => a.gpu_avg,
                _ => Some(self.weight(a)? / seconds),
            },
            Ranking::Peak => match self {
                Self::Cpu => a.cpu_peak,
                Self::Ram | Self::RamPercent(_) => a.ram_peak.map(|v| v as f64),
                Self::Read | Self::Write => Some(a.metrics.get(&self.io())?.peak),
                _ => None,
            },
        }
        .filter(|v| v.is_finite())
    }
}

#[test]
fn contribution_uses_the_whole_population_and_metric_specific_time() {
    let a = ApplicationSummary {
        ram_avg: Some(300.),
        ram_observed_secs: 10.,
        network_observed_secs: 5.,
        uploaded_bytes: Some(0.),
        downloaded_bytes: Some(100.),
        ..Default::default()
    };
    let b = ApplicationSummary {
        ram_avg: Some(100.),
        ram_observed_secs: 30.,
        network_observed_secs: 30.,
        uploaded_bytes: Some(200.),
        downloaded_bytes: Some(100.),
        ..Default::default()
    };
    let data = HistoryData {
        applications: vec![a.clone(), b],
        ..Default::default()
    };
    for (m, v) in [
        (Metric::Ram, 50.),
        (Metric::Traffic, 25.),
        (Metric::Download, 50.),
        (Metric::Upload, 0.),
    ] {
        assert_eq!(m.score(&a, Ranking::Contribution, m.total(&data)), Some(v));
    }
    assert_eq!(Metric::Traffic.score(&a, Ranking::Mean, 0.), Some(20.));
    assert_eq!(Metric::Upload.score(&a, Ranking::Contribution, 0.), None);
}
