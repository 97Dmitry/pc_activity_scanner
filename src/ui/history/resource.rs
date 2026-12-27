use super::*;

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
    pub(super) fn ranks(self) -> &'static [Ranking] {
        use Ranking::*;
        match self {
            Self::Cpu | Self::Ram | Self::RamPercent(_) => &[Contribution, Mean, Peak],
            Self::Gpu => &[Mean],
            Self::Read | Self::Write => &[Volume, Mean, Peak],
            _ => &[Contribution, Mean, Volume],
        }
    }
    pub fn color(self) -> egui::Color32 {
        use crate::ui::COLORS;
        match self {
            Self::Cpu => COLORS[0],
            Self::Gpu => COLORS[1],
            Self::Ram | Self::RamPercent(_) => COLORS[2],
            Self::Traffic | Self::Download | Self::Upload => COLORS[3],
            Self::Read | Self::Write => egui::Color32::from_rgb(252, 139, 160),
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
    pub fn total(self, data: &HistoryData) -> f64 {
        data.applications
            .iter()
            .filter_map(|a| self.weight(a))
            .sum()
    }
    pub(super) fn score(self, a: &ApplicationSummary, rank: Ranking, total: f64) -> Option<f64> {
        let seconds = self.measured(a);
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
