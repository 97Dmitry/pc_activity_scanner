//! Short-lived observations for the overview. No paths, entire process lists or
//! presentation rows are retained. The recorder receives the original snapshot.
use super::{ProcessIdentity, ProcessRow, Snapshot, SortColumn};
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Instant;

const LEADERS: usize = 4;
const MAX_SAMPLES: usize = 61;
pub const SPAN: f32 = 60.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LiveMetric {
    #[default]
    Cpu,
    Ram,
    Gpu,
    Download,
    Upload,
}

impl LiveMetric {
    const ALL: [Self; 5] = [
        Self::Cpu,
        Self::Ram,
        Self::Gpu,
        Self::Download,
        Self::Upload,
    ];

    pub fn column(self) -> SortColumn {
        match self {
            Self::Cpu => SortColumn::Cpu,
            Self::Ram => SortColumn::Ram,
            Self::Gpu => SortColumn::Gpu,
            Self::Download => SortColumn::Down,
            Self::Upload => SortColumn::Up,
        }
    }

    pub fn network(self) -> bool {
        matches!(self, Self::Download | Self::Upload)
    }

    fn score(self, row: &ProcessRow) -> Option<f64> {
        match self {
            Self::Cpu => row.cpu_pct.map(f64::from),
            Self::Ram => row.ram_bytes.map(|v| v as f64),
            Self::Gpu => row.gpu_pct.map(f64::from),
            Self::Download => row.down_bps,
            Self::Upload => row.up_bps,
        }
        .filter(|v| v.is_finite() && *v >= 0.)
    }
}

#[derive(Debug)]
pub struct Leader {
    pub identity: ProcessIdentity,
    pub name: String,
    pub cpu_pct: Option<f32>,
    pub ram_bytes: Option<u64>,
    pub gpu_pct: Option<f32>,
    pub down_bps: Option<f64>,
    pub up_bps: Option<f64>,
}

fn leaders(rows: &[ProcessRow], metric: LiveMetric) -> Vec<Leader> {
    // Keep references until the final four are known. Ties are stable even
    // when the OS enumerates processes in a different order each tick.
    let mut top: [Option<(f64, &ProcessRow)>; LEADERS] = [None; LEADERS];
    for row in rows {
        let Some(value) = metric.score(row) else {
            continue;
        };
        if let Some(i) = top.iter().position(|old| {
            old.is_none_or(|(score, prev)| value > score || (value == score && row.pid < prev.pid))
        }) {
            top[i..].rotate_right(1);
            top[i] = Some((value, row));
        }
    }
    top.into_iter()
        .flatten()
        .map(|(_, r)| Leader {
            identity: r.identity(),
            name: r.name.chars().take(256).collect(),
            cpu_pct: r.cpu_pct,
            ram_bytes: r.ram_bytes,
            gpu_pct: r.gpu_pct,
            down_bps: r.down_bps,
            up_bps: r.up_bps,
        })
        .collect()
}

#[derive(Debug)]
pub struct Sample {
    pub at: Instant,
    pub sampled_at: i64,
    interval: f64,
    values: [Option<f32>; 5],
    top: [Vec<Leader>; 5],
}

impl Sample {
    pub fn new(at: Instant, s: &Snapshot) -> Self {
        Self {
            at,
            sampled_at: s.sampled_at,
            interval: s.sample_seconds,
            values: LiveMetric::ALL.map(|metric| match metric {
                LiveMetric::Cpu => Some(s.cpu_pct),
                LiveMetric::Ram => {
                    (s.ram_total > 0).then(|| 100. * s.ram_used as f32 / s.ram_total as f32)
                }
                LiveMetric::Gpu => s.thermal.gpu_load(at).map(|v| v as f32),
                LiveMetric::Download => (s.interface_count > 0).then_some(s.down_bps as f32),
                LiveMetric::Upload => (s.interface_count > 0).then_some(s.up_bps as f32),
            }),
            top: LiveMetric::ALL.map(|m| leaders(&s.process_rows, m)),
        }
    }

    pub fn value(&self, metric: LiveMetric) -> Option<f32> {
        self.values[metric as usize].filter(|v| v.is_finite())
    }

    pub fn leaders(&self, metric: LiveMetric) -> &[Leader] {
        &self.top[metric as usize]
    }

    pub fn connects(&self, previous: &Self) -> bool {
        self.interval > 0.
            && self.interval <= 15.
            && self.at.duration_since(previous.at).as_secs_f64() <= self.interval + 0.5
    }
}

#[derive(Clone, Default)]
pub struct Minute(VecDeque<Arc<Sample>>);

impl Minute {
    pub fn push(&mut self, sample: Sample) {
        while self.0.len() >= MAX_SAMPLES
            || self
                .0
                .front()
                .is_some_and(|p| sample.at.duration_since(p.at).as_secs_f32() > SPAN)
        {
            self.0.pop_front();
        }
        self.0.push_back(Arc::new(sample));
    }

    pub fn points(&self) -> impl DoubleEndedIterator<Item = &Sample> {
        self.0.iter().map(Arc::as_ref)
    }

    pub fn latest(&self) -> Option<&Sample> {
        self.0.back().map(Arc::as_ref)
    }

    pub fn age(&self, point: &Sample) -> f32 {
        self.latest()
            .map_or(0., |p| p.at.duration_since(point.at).as_secs_f32())
    }

    /// Snap only to measured points or connected segments; a pause or the
    /// empty area before startup must never be attributed to a nearby PID.
    pub fn at_age(&self, age: f32) -> Option<&Sample> {
        let mut newer = None;
        for sample in self.points().rev() {
            let t = self.age(sample);
            if (t - age).abs() <= 0.25 {
                return Some(sample);
            }
            if t > age {
                let prev: &Sample = newer?;
                if (self.age(prev) - age).abs() <= 0.25 {
                    return Some(prev);
                }
                return prev.connects(sample).then(|| {
                    if age - self.age(prev) < t - age {
                        prev
                    } else {
                        sample
                    }
                });
            }
            newer = Some(sample);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn chart_and_cursor_break_after_pause_and_missed_snapshots() {
        let start = Instant::now();
        let mut minute = Minute::default();
        let mut s = Snapshot::default();
        minute.push(Sample::new(start, &s));
        let next = start + Duration::from_secs(5);
        let first = minute.latest().unwrap();
        assert!(!Sample::new(next, &s).connects(first));
        s.sample_seconds = 1.;
        assert!(!Sample::new(next, &s).connects(first));
        s.sample_seconds = 5.;
        let sample = Sample::new(next, &s);
        assert!(sample.connects(first));
        assert_eq!(sample.value(LiveMetric::Gpu), None);
        minute.push(sample);
        assert_eq!(minute.at_age(4.).unwrap().at, start);
        assert_eq!(minute.at_age(1.).unwrap().at, next);
        s.sample_seconds = 0.;
        minute.push(Sample::new(next + Duration::from_secs(8), &s));
        assert!(minute.at_age(4.).is_none());
        assert!(minute.at_age(30.).is_none());
    }

    #[test]
    fn leaders_follow_the_exact_observation_and_direction_with_bounded_retention() {
        let mut minute = Minute::default();
        let start = Instant::now();
        let mut s = Snapshot {
            interface_count: 1,
            up_bps: 101.,
            down_bps: 5.,
            sample_seconds: 1.,
            process_rows: (1..=7)
                .rev()
                .map(|pid| ProcessRow {
                    pid,
                    lifetime: Some(1),
                    started_at: 20,
                    up_bps: Some(pid as f64),
                    down_bps: Some(8. - pid as f64),
                    cpu_pct: (pid < 6).then_some(0.),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        for i in 0..90 {
            s.sampled_at = i + 1000;
            minute.push(Sample::new(start + Duration::from_secs(i as u64), &s));
        }
        assert_eq!(minute.points().count(), 61);
        let point = minute.at_age(40.).unwrap();
        assert_eq!(point.sampled_at, 1049);
        assert_eq!(point.value(LiveMetric::Upload), Some(101.));
        assert_eq!(point.leaders(LiveMetric::Download)[0].identity.pid, 1);
        assert_eq!(point.leaders(LiveMetric::Upload)[0].identity.pid, 7);
        assert_eq!(point.leaders(LiveMetric::Cpu).len(), 4);
        assert_eq!(point.leaders(LiveMetric::Cpu)[0].identity.pid, 1);
        assert!(point.leaders(LiveMetric::Ram).is_empty());
        let identity = point.leaders(LiveMetric::Upload)[0].identity;
        assert!(s.process(identity).is_some());
        s.process_rows[0].lifetime = Some(2);
        assert!(s.process(identity).is_none());
        assert!(
            s.process(ProcessIdentity {
                lifetime: None,
                ..identity
            })
            .is_none()
        );
        minute.push(Sample::new(start + Duration::from_secs(160), &s));
        assert_eq!(minute.points().count(), 1);
    }
}
