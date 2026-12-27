//! Query orchestration and historical presentation. No database or sampling access.
use super::{ACCENT, AMBER, MUTED};
use crate::history::{HistoryService, types::*};
use crate::history_export::export_history;
use crate::metrics::MetricKind;
use crate::model::{format_bytes, format_rate};
use crate::settings::ChartOptions;
use chrono::{DateTime, Local};
use eframe::egui;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

mod resource;
mod workspace;
use resource::Ranking;

const APP_COLORS: [egui::Color32; MAX_COMPARISON_APPS] = [
    ACCENT,
    super::COLORS[1],
    super::COLORS[2],
    AMBER,
    egui::Color32::from_rgb(252, 139, 160),
    egui::Color32::from_rgb(106, 222, 247),
    egui::Color32::from_rgb(211, 229, 126),
    egui::Color32::from_rgb(239, 146, 241),
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HistoryMode {
    Applications,
    Compare,
}
impl Metric {
    fn value(self, p: &HistoryPoint) -> Option<f64> {
        match self {
            Self::Cpu => p.cpu_avg,
            Self::Ram => p.ram_avg,
            Self::RamPercent(total) => p
                .ram_avg
                .filter(|_| total > 0 && p.ram_observed_secs > 0.)
                .map(|v| 100. * v / total as f64),
            Self::Gpu => p.gpu_avg,
            Self::Download => p.down_bps,
            Self::Upload => p.up_bps,
            Self::Traffic => Some(p.up_bps? + p.down_bps?),
            Self::Read | Self::Write => Some(p.metrics.get(&self.io())?.average),
        }
    }
    fn observed(self, point: &HistoryPoint) -> f64 {
        match self {
            Self::Cpu => point.cpu_observed_secs,
            Self::Ram | Self::RamPercent(_) => point.ram_observed_secs,
            Self::Gpu => point.gpu_observed_secs,
            Self::Download | Self::Upload | Self::Traffic => point.network_observed_secs,
            Self::Read | Self::Write => point
                .metrics
                .get(&self.io())
                .map_or(0., |m| m.observed_secs),
        }
    }
    fn format(self, value: f64) -> String {
        match self {
            Self::Cpu | Self::Gpu | Self::RamPercent(_) => format!("{value:.1}%"),
            Self::Ram => format_bytes(value.max(0.0) as u64),
            _ => format_rate(Some(value)),
        }
    }
}
#[derive(Clone, PartialEq, Eq)]
struct QueryIntent {
    leaders_by: Option<Metric>,
    seconds: i64,
    end: Option<i64>,
    mode: HistoryMode,
    ids: Vec<i64>,
}
pub struct HistoryUi {
    seconds: i64,
    end: Option<i64>,
    // Every rendered value and export uses this exact query/snapshot pair.
    query: HistoryQuery,
    requested_query: HistoryQuery,
    displayed: Option<Arc<HistoryView>>,
    intent: Option<QueryIntent>,
    pending_zoom: Option<(i64, i64)>,
    undo: Vec<(i64, Option<i64>)>,
    pub charts: [ChartOptions; 8],
    pub save_charts: bool,
    draft: Option<(usize, ChartOptions, bool, Vec<i64>)>,
    range_edit: Option<[String; 2]>,
    hidden: Vec<i64>,
    last_request: Option<Instant>,
    completed_request: u64,
    pickers: [workspace::Picker; 2],
    show_chart: [bool; 2],
    manual: [bool; 2],
    detailed_comparison: bool,
    selected: Option<i64>,
    pending_app: Option<String>,
    compare: Vec<i64>,
    // Only identity survives a window change, never a previous measurement.
    compare_labels: Vec<ApplicationSummary>,
    auto_metric: Metric,
    metric: Metric,
    details: bool,
    export: Option<mpsc::Receiver<Result<std::path::PathBuf, String>>>,
    pub feedback: Option<String>,
    pub diagnostics_requested: bool,
    pub application_requested: bool,
    pub diagnostic_error: Option<String>,
}
impl Default for HistoryUi {
    fn default() -> Self {
        Self {
            seconds: 3600,
            end: None,
            query: HistoryQuery::default(),
            requested_query: HistoryQuery::default(),
            displayed: None,
            intent: None,
            pending_zoom: None,
            undo: Vec::new(),
            charts: Default::default(),
            save_charts: false,
            draft: None,
            range_edit: None,
            hidden: Vec::new(),
            last_request: None,
            completed_request: 0,
            pickers: Default::default(),
            show_chart: [false; 2],
            manual: [false; 2],
            detailed_comparison: false,
            selected: None,
            pending_app: None,
            compare: Vec::new(),
            compare_labels: Vec::new(),
            auto_metric: Metric::Cpu,
            metric: Metric::Cpu,
            details: false,
            export: None,
            feedback: None,
            diagnostics_requested: false,
            application_requested: false,
            diagnostic_error: None,
        }
    }
}
impl HistoryUi {
    /// Sidebar navigation always opens a summary. Retain the manual list and
    /// filters for the next drill-down, but do not request their series here.
    pub fn landing(&mut self, mode: HistoryMode) {
        self.pending_app = None;
        let index = usize::from(mode == HistoryMode::Compare);
        self.manual[index] = false;
        self.show_chart[index] = false;
        if mode == HistoryMode::Applications {
            self.selected = None;
        }
        self.detailed_comparison = false;
        self.hidden.clear();
        self.draft = None;
        self.details = false;
        self.range_edit = None;
    }
    pub fn explore(&mut self, resource: Metric, at: Option<i64>) {
        self.pending_app = None;
        self.manual[0] = true;
        self.selected = None;
        self.show_chart[0] = false;
        self.metric = resource;
        self.pickers[0] = workspace::Picker::for_window(resource, at.is_some());
        self.end = at.map(|t| focus_end(t, chrono::Utc::now().timestamp()));
        self.range_edit = None;
        self.pending_zoom = None;
        self.hidden.clear();
        self.draft = None;
        self.details = false;
        self.seconds = if at.is_some() { 120 } else { 900 };
        self.undo.clear();
        self.displayed = None;
        self.invalidate();
    }
    pub fn explore_application(&mut self, metric: Metric, row: &crate::model::ProcessRow) {
        self.explore(metric, None);
        self.pending_app = Some(application_key(&row.name, &row.executable));
    }
    pub fn invalidate(&mut self) {
        self.last_request = None;
    }
    fn remember_window(&mut self) {
        if self.undo.len() == 32 {
            self.undo.remove(0);
        }
        self.undo.push((self.seconds, self.end));
    }
    pub fn cleared(&mut self) {
        self.pending_app = None;
        self.manual = [false; 2];
        self.detailed_comparison = false;
        self.show_chart = [false; 2];
        self.selected = None;
        self.compare.clear();
        self.compare_labels.clear();
        self.hidden.clear();
        self.draft = None;
        self.displayed = None;
        self.invalidate();
    }
    fn request(&mut self, service: &HistoryService, mode: HistoryMode) {
        let ids = match mode {
            HistoryMode::Applications => self.selected.into_iter().collect(),
            HistoryMode::Compare if self.show_chart[1] => self.compare.clone(),
            HistoryMode::Compare => Vec::new(),
        };
        let intent = QueryIntent {
            leaders_by: (mode == HistoryMode::Compare && !self.manual[1])
                .then_some(self.auto_metric),
            seconds: self.seconds,
            end: self.end,
            mode,
            ids,
        };
        self.set_intent(intent.clone());
        if self.last_request.is_some() && self.refresh_delay() != Some(Duration::ZERO) {
            return;
        }
        let (from, to) = bucket_window(
            self.end.unwrap_or_else(|| chrono::Utc::now().timestamp()),
            self.seconds,
        );
        let query = HistoryQuery {
            request_id: self.requested_query.request_id.wrapping_add(1).max(1),
            from,
            to,
            application_ids: intent.ids,
            leaders_by: intent.leaders_by,
        };
        if service.request(query.clone()) {
            self.requested_query = query;
            self.last_request = Some(Instant::now());
        } else {
            self.last_request = None;
        }
    }
    fn refresh_delay(&self) -> Option<Duration> {
        if self.completed_request != self.requested_query.request_id
            || self
                .end
                .is_some_and(|end| end < chrono::Utc::now().timestamp() - BUCKET_SECONDS)
        {
            return None;
        }
        Some(Duration::from_secs(15).saturating_sub(self.last_request?.elapsed()))
    }

    fn set_intent(&mut self, intent: QueryIntent) {
        if self.intent.as_ref() != Some(&intent) {
            if self
                .intent
                .as_ref()
                .is_some_and(|old| old.mode != intent.mode)
            {
                self.details = false;
                self.draft = None;
                self.hidden.clear();
            }
            // The ranking covers all apps, independent of the requested series.
            let reuse_ranking = self.intent.as_ref().is_some_and(|old| {
                old.mode == intent.mode && old.seconds == intent.seconds && old.end == intent.end
            });
            if !reuse_ranking {
                self.displayed = None;
            }
            self.last_request = None;
            self.intent = Some(intent);
        }
    }
    fn accept_view(&mut self, view: Arc<HistoryView>) {
        if self.last_request.is_none()
            || view.request_id != self.requested_query.request_id
            || view.request_id == self.completed_request
            || !view.status.ready
        {
            return;
        }
        // Start the refresh interval on completion. Even a slow query must be
        // displayed before an automatic refresh can supersede its request id.
        self.completed_request = view.request_id;
        self.last_request = Some(Instant::now());
        if view.query_error.is_none() {
            self.query = self.requested_query.clone();
            if let Some(key) = self.pending_app.take() {
                self.selected = view
                    .data
                    .applications
                    .iter()
                    .find(|app| application_key(&app.name, &app.executable) == key)
                    .map(|app| app.id);
                self.show_chart[0] = self.selected.is_some();
                if self.show_chart[0] {
                    // Resolve the stable application id only from this window's ranking.
                    self.invalidate();
                } else {
                    self.feedback = Some("Приложение не найдено за последние 15 минут. История показывает завершённые интервалы по 30 секунд.".into());
                }
            }
            self.displayed = Some(view);
        }
    }
    pub fn exporting(&self) -> bool {
        self.export.is_some()
    }

    pub fn poll_export(&mut self) {
        if let Some(rx) = &self.export {
            match rx.try_recv() {
                Ok(result) => {
                    self.feedback = Some(match result {
                        Ok(path) => format!("История сохранена: {}", path.display()),
                        Err(e) => {
                            self.diagnostic_error = Some(e);
                            "Не удалось экспортировать историю. Подробности доступны в диагностике."
                                .into()
                        }
                    });
                    self.export = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.feedback = Some("Экспорт истории прерван".into());
                    self.export = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
    }
    pub fn show(&mut self, ui: &mut egui::Ui, service: &HistoryService, mode: HistoryMode) {
        let comparing = mode == HistoryMode::Compare;
        let index = usize::from(comparing);
        if self.manual[index]
            && (!comparing || !self.show_chart[1] || self.detailed_comparison)
            && (ui
                .button(if self.show_chart[index] {
                    if comparing {
                        "‹  Свой список"
                    } else {
                        "‹  К разбору"
                    }
                } else {
                    if comparing {
                        "‹  Автоподбор"
                    } else {
                        "‹  К сводке"
                    }
                })
                .clicked()
                || (self.draft.is_none()
                    && self.range_edit.is_none()
                    && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))))
        {
            if comparing && self.detailed_comparison {
                self.detailed_comparison = false;
            } else if self.show_chart[index] {
                self.show_chart[index] = false;
            } else {
                self.manual[index] = false;
            }
            self.draft = None;
            self.details = false;
            self.pending_app = None;
            if !comparing {
                self.selected = None;
            }
        }
        self.toolbar(ui, comparing);
        self.request(service, mode);
        let latest = service.view();
        self.accept_view(Arc::clone(&latest));
        if latest.status.ready || latest.status.error.is_none() {
            if let Some(delay) = self.refresh_delay() {
                ui.ctx().request_repaint_after(delay);
            } else if self.last_request.is_none()
                || self.completed_request != self.requested_query.request_id
            {
                ui.ctx().request_repaint_after(Duration::from_millis(75));
            }
        }
        let displayed = self.displayed.clone();
        let matching = displayed.is_some();
        let series_ready = self.series_ready(mode);
        let view = displayed.as_ref().unwrap_or(&latest);
        let (display_from, display_to) = if matching {
            (self.query.from, self.query.to)
        } else {
            bucket_window(
                self.end.unwrap_or_else(|| chrono::Utc::now().timestamp()),
                self.seconds,
            )
        };
        ui.horizontal_wrapped(|ui| {
            let range = ui.label(
                egui::RichText::new(format!(
                    "{} — {}",
                    time(display_from, "%d.%m %H:%M:%S"),
                    time(display_to, "%d.%m %H:%M:%S %Z")
                ))
                .color(MUTED),
            );
            if let (Some(first), Some(last)) =
                (view.data.earliest_timestamp, view.data.latest_timestamp)
            {
                range.on_hover_text(format!(
                    "Доступная история: {} — {}",
                    time(first, "%d.%m %H:%M"),
                    time(last, "%d.%m %H:%M")
                ));
            }
            if matching {
                ui.label(
                    egui::RichText::new(format!(
                        "Записано {} из {} ({:.0}%)",
                        duration(view.data.recorded_secs),
                        duration((self.query.to - self.query.from) as f64),
                        coverage(view.data.recorded_secs, self.query.to - self.query.from)
                    ))
                    .small()
                    .color(MUTED),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if comparing && self.manual[1] && !self.show_chart[1] {
                    ui.weak("Выберите от 2 до 8 приложений");
                    return;
                }
                if ui
                    .add_enabled(
                        matching
                            && series_ready
                            && !view.data.systems.is_empty()
                            && self.export.is_none(),
                        egui::Button::new(if self.export.is_some() {
                            "Сохранение…"
                        } else {
                            "Экспорт CSV"
                        }),
                    )
                    .clicked()
                {
                    let (tx, rx) = mpsc::sync_channel(1);
                    let query = self.query.clone();
                    let view = Arc::clone(view);
                    let ctx = ui.ctx().clone();
                    std::thread::spawn(move || {
                        let _ = tx.send(export_history(&query, &view));
                        ctx.request_repaint();
                    });
                    self.export = Some(rx);
                }
            });
        });
        ui.add_space(8.0);
        if latest.status.warning() {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(AMBER, "Не все измерения истории доступны");
                if ui.small_button("Подробнее").clicked() {
                    self.diagnostics_requested = true;
                }
            });
        }
        if latest.status.error.is_some() && !latest.status.ready {
            ui.add_space(16.0);
            ui.heading("История недоступна; текущие процессы доступны");
            ui.label("Устраните указанную проблему и перезапустите приложение. Текущие измерения доступны на вкладке «Процессы».");
            return;
        }
        let request_failed =
            latest.request_id == self.requested_query.request_id && latest.query_error.is_some();
        if request_failed {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(AMBER, "Не удалось обновить выбранный период");
                if ui.button("Повторить").clicked() {
                    self.invalidate();
                }
                if ui.small_button("Подробнее").clicked() {
                    self.diagnostics_requested = true;
                }
            });
        }
        let needs_series = self.show_chart[index] || (comparing && !self.manual[1]);
        if request_failed && (!matching || (needs_series && !series_ready)) {
            ui.label(
                "Не удалось загрузить выбранный период. Измените период или повторите запрос.",
            );
            return;
        }
        if !matching || !latest.status.ready {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Загрузка выбранного периода…");
            });
            return;
        }
        if view.data.systems.is_empty() && view.data.applications.is_empty() {
            ui.add_space(28.0);
            ui.heading("В этом периоде нет измерений");
            ui.label(if latest.status.enabled { "История появляется во время работы приложения. Выберите другой период или дождитесь записи первого интервала." } else { "Запись выключена. Сохранённые периоды доступны; включить запись можно в настройках." });
            return;
        }
        if !self.manual[index] || (comparing && self.show_chart[1] && !self.detailed_comparison) {
            if comparing && !series_ready {
                ui.spinner();
            } else {
                self.summary(ui, &view.data, comparing);
            }
        } else {
            self.workspace(ui, &view.data, mode);
        }
        if let Some((from, to)) = self.pending_zoom.take() {
            self.remember_window();
            self.seconds = to - from;
            self.end = Some(to);
            self.invalidate();
            ui.ctx().request_repaint();
        }
    }
}

struct ChartLine<'a> {
    metric: Metric,
    name: &'a str,
    points: &'a [HistoryPoint],
    color: egui::Color32,
}
pub(crate) fn time(timestamp: i64, pattern: &str) -> String {
    DateTime::from_timestamp(timestamp, 0)
        .map(|dt| dt.with_timezone(&Local).format(pattern).to_string())
        .unwrap_or_else(|| "—".into())
}
fn duration(seconds: f64) -> String {
    if seconds > 0. && seconds < 1. {
        return "< 1 с".into();
    }
    let seconds = seconds.max(0.0) as u64;
    if seconds >= 3600 {
        format!("{} ч {:02} м", seconds / 3600, seconds % 3600 / 60)
    } else {
        format!("{} м {:02} с", seconds / 60, seconds % 60)
    }
}
fn bucket_window(end: i64, seconds: i64) -> (i64, i64) {
    let to = end.div_euclid(BUCKET_SECONDS) * BUCKET_SECONDS;
    (to - seconds, to)
}
// Include the selected sample's bucket even if still being recorded. Do not
// append a completely future bucket at the right edge of the live plot.
fn focus_end(sample: i64, now: i64) -> i64 {
    let end_of_bucket = |t: i64| (t.div_euclid(BUCKET_SECONDS) + 1) * BUCKET_SECONDS;
    (end_of_bucket(sample) + BUCKET_SECONDS).min(end_of_bucket(now.max(sample)))
}
fn zoom_window(start: i64, end: i64) -> (i64, i64) {
    let from = start.min(end).div_euclid(BUCKET_SECONDS) * BUCKET_SECONDS;
    let to = start.max(end).div_euclid(BUCKET_SECONDS) * BUCKET_SECONDS
        + i64::from(start.max(end).rem_euclid(BUCKET_SECONDS) != 0) * BUCKET_SECONDS;
    (from, (from + 60).max(to).min(from + 7 * 86400))
}
fn coverage(observed: f64, seconds: i64) -> f64 {
    (observed / seconds.max(1) as f64 * 100.0).clamp(0.0, 100.0)
}
fn optional_bytes(bytes: Option<f64>) -> String {
    bytes.map_or_else(|| "—".into(), |n| format_bytes(n.max(0.0) as u64))
}

// A missing metric or a missing 30-second bucket breaks the line. No interpolation
// across application shutdown, recording pause, or disabled metric collection.
fn segments(points: &[HistoryPoint], metric: Metric) -> Vec<Vec<(i64, f64)>> {
    traces(points, metric, false)
}
fn traces(points: &[HistoryPoint], metric: Metric, peak: bool) -> Vec<Vec<(i64, f64)>> {
    graph_runs(points, metric, peak, false)
}
fn graph_runs(
    points: &[HistoryPoint],
    metric: Metric,
    peak: bool,
    volume: bool,
) -> Vec<Vec<(i64, f64)>> {
    measured_runs(points, |point| {
        let value = (if peak {
            metric.peak(point)
        } else if volume {
            metric
                .value(point)
                .filter(|_| metric.observed(point) > 0.)
                .map(|rate| rate * metric.observed(point))
        } else {
            metric.value(point)
        })
        .filter(|v| v.is_finite());
        (value, metric.observed(point))
    })
}

fn measured_runs(
    points: &[HistoryPoint],
    sample: impl Fn(&HistoryPoint) -> (Option<f64>, f64),
) -> Vec<Vec<(i64, f64)>> {
    let mut result = Vec::new();
    let mut current = Vec::new();
    let mut previous = None;
    let mut previous_complete = false;
    for point in points {
        let (value, seconds) = sample(point);
        let complete = seconds >= BUCKET_SECONDS as f64 - 0.01;
        if (value.is_none()
            || (previous.is_some() && (!previous_complete || !complete))
            || previous
                .is_some_and(|t| point.timestamp - t > BUCKET_SECONDS || point.timestamp <= t))
            && !current.is_empty()
        {
            result.push(std::mem::take(&mut current));
        }
        if let Some(value) = value {
            current.push((point.timestamp, value));
        }
        previous = Some(point.timestamp);
        previous_complete = complete;
    }
    if !current.is_empty() {
        result.push(current);
    }
    result
}
fn axis_max(metric: Metric, values: impl Iterator<Item = f64>) -> f64 {
    if matches!(metric, Metric::Cpu | Metric::Gpu | Metric::RamPercent(_)) {
        100.0
    } else {
        values
            .filter(|value| value.is_finite())
            .fold(1.0_f64, f64::max)
            * 1.05
    }
}
fn hovered_point(points: &[HistoryPoint], cursor_time: i64) -> Option<&HistoryPoint> {
    let bucket = cursor_time.div_euclid(BUCKET_SECONDS) * BUCKET_SECONDS;
    points
        .binary_search_by_key(&bucket, |point| point.timestamp)
        .ok()
        .map(|i| &points[i])
}
fn axis_time_format(span: i64) -> &'static str {
    if span > 86400 {
        "%d.%m %H:%M"
    } else if span < 5 * 60 {
        "%H:%M:%S"
    } else {
        "%H:%M"
    }
}
impl ChartOptions {
    fn axis_label(self, m: Metric, value: f64) -> String {
        if self.volume {
            self.bytes(value, "")
        } else {
            self.format(m, value)
        }
    }
    fn step_size(self) -> i64 {
        [30, 60, 300, 900][self.step as usize]
    }
    fn format(self, m: Metric, value: f64) -> String {
        if self.unit == 0 || matches!(m, Metric::Cpu | Metric::Gpu | Metric::RamPercent(_)) {
            return m.format(value);
        }
        let suffix = if m == Metric::Ram { "" } else { "/с" };
        self.bytes(value, suffix)
    }
    fn bytes(self, value: f64, suffix: &str) -> String {
        if self.unit == 0 {
            return format_bytes(value.max(0.) as u64);
        }
        let unit = ["", "КиБ", "МиБ", "ГиБ"][self.unit as usize];
        format!(
            "{:.2} {unit}{suffix}",
            value / 1024f64.powi(self.unit as i32)
        )
    }
}

// Each run contains only complete contiguous samples, or one partial observation.
// Reduce within a run so a coarse step never joins two sides of a gap.
fn reduce_run(
    run: &[(i64, f64)],
    opts: ChartOptions,
    peak: bool,
    from: i64,
) -> Vec<(i64, i64, f64)> {
    let mut out = Vec::new();
    let step = opts.step_size();
    let mut rest = run;
    while let Some(&(start, _)) = rest.first() {
        let boundary = from + ((start - from).div_euclid(step) + 1) * step;
        let n = rest.partition_point(|(t, _)| *t < boundary);
        let (slice, next) = rest.split_at(n);
        let v = if peak {
            slice.iter().map(|x| x.1).fold(0., f64::max)
        } else if opts.volume {
            slice.iter().map(|x| x.1).sum()
        } else {
            slice.iter().map(|x| x.1).sum::<f64>() / n as f64
        };
        out.push((start, slice[n - 1].0 + BUCKET_SECONDS, v));
        rest = next;
    }
    if !peak && !opts.volume && opts.smoothing > 1 {
        for i in (1..out.len()).rev() {
            let window = &out[(i + 1).saturating_sub(opts.smoothing as usize)..=i];
            out[i].2 = window
                .iter()
                .map(|&(a, b, v)| v * (b - a) as f64)
                .sum::<f64>()
                / (window.last().unwrap().1 - window[0].0) as f64;
        }
    }
    out
}

// The full-resolution run remains available for hover and statistics. Keep
// endpoints and both extrema in time order within each screen pixel.
fn screen_points(points: &mut Vec<egui::Pos2>) {
    let mut start = 0;
    let mut written = 0;
    while start < points.len() {
        let mut low = start;
        let mut high = start;
        let mut end = start + 1;
        while end < points.len() && points[end].x.floor() == points[start].x.floor() {
            if points[end].y < points[low].y {
                low = end;
            }
            if points[end].y > points[high].y {
                high = end;
            }
            end += 1;
        }
        let mut last = None;
        for i in [start, low.min(high), low.max(high), end - 1] {
            if last != Some(i) {
                points[written] = points[i];
                written += 1;
                last = Some(i);
            }
        }
        start = end;
    }
    points.truncate(written);
}

fn plot(
    ui: &mut egui::Ui,
    opts: &ChartOptions,
    lines: &[ChartLine<'_>],
    metric: Metric,
    query: &HistoryQuery,
    zoom: &mut Option<(i64, i64)>,
    height: f32,
) -> Option<i64> {
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width().max(160.0), height + 39.0),
        egui::Sense::click_and_drag(),
    );
    let area = egui::Rect::from_min_max(
        rect.min + egui::vec2(94.0, 9.0),
        rect.max - egui::vec2(12.0, 30.0),
    );
    let painter = ui.painter_at(rect);
    let graph_painter = painter.with_clip_rect(area);
    painter.rect_filled(area, 4.0, super::PANEL);
    let mut runs = Vec::new();
    for line in lines {
        for peak in [false, true] {
            if (peak && opts.peaks == 0) || (!peak && opts.peaks == 1) {
                continue;
            }
            let raw = if opts.volume {
                graph_runs(line.points, line.metric, false, true)
            } else if peak {
                traces(line.points, line.metric, true)
            } else {
                segments(line.points, line.metric)
            };
            for run in raw {
                runs.push((line, peak, reduce_run(&run, *opts, peak, query.from)));
            }
        }
    }
    let values = runs.iter().flat_map(|(_, _, r)| r.iter().map(|p| p.2));
    let max = opts.ceiling.unwrap_or_else(|| {
        if opts.auto_scale {
            values.fold(1., f64::max) * 1.05
        } else {
            axis_max(metric, values)
        }
    });
    let span = (query.to - query.from).max(1) as f64;
    let position = |t: i64, v: f64| {
        egui::pos2(
            area.left() + ((t - query.from) as f64 / span) as f32 * area.width(),
            area.bottom() - (v / max).clamp(0.0, 1.0) as f32 * area.height(),
        )
    };
    for fraction in [0.0, 0.25, 0.5, 0.75, 1.0] {
        if height < 95. && fraction != 0. && fraction != 1. {
            continue;
        }
        let y = area.bottom() - fraction * area.height();
        painter.line_segment(
            [egui::pos2(area.left(), y), egui::pos2(area.right(), y)],
            egui::Stroke::new(0.5, egui::Color32::from_rgb(47, 61, 79)),
        );
        painter.text(
            egui::pos2(area.left() - 8.0, y),
            egui::Align2::RIGHT_CENTER,
            opts.axis_label(metric, fraction as f64 * max),
            egui::FontId::proportional(14.0),
            MUTED,
        );
    }
    let tick_count = ((area.width() / 116.0).floor() as usize).clamp(1, 8);
    for tick in 0..=tick_count {
        let fraction = tick as f32 / tick_count as f32;
        let x = area.left() + fraction * area.width();
        painter.text(
            egui::pos2(x, area.bottom() + 8.0),
            if fraction == 0.0 {
                egui::Align2::LEFT_TOP
            } else if fraction == 1.0 {
                egui::Align2::RIGHT_TOP
            } else {
                egui::Align2::CENTER_TOP
            },
            time(
                query.from + (span * tick as f64 / tick_count as f64).round() as i64,
                axis_time_format(query.to - query.from),
            ),
            egui::FontId::proportional(14.0),
            MUTED,
        );
    }
    for (line, peak, run) in &runs {
        let mut points: Vec<_> = run.iter().map(|&(t, _, v)| position(t, v)).collect();
        if points.len() > area.width() as usize * 4 {
            screen_points(&mut points);
        }
        if points.len() == 1 {
            graph_painter.circle_filled(points[0], 2., line.color);
            continue;
        }
        if opts.fill && (!peak || opts.peaks == 1) {
            let mut mesh = egui::Mesh::default();
            for p in &points {
                let i = mesh.vertices.len() as u32;
                mesh.colored_vertex(*p, line.color.linear_multiply(0.22));
                mesh.colored_vertex(
                    egui::pos2(p.x, area.bottom()),
                    line.color.linear_multiply(0.025),
                );
                if i >= 2 {
                    mesh.add_triangle(i - 2, i - 1, i);
                    mesh.add_triangle(i, i - 1, i + 1);
                }
            }
            graph_painter.add(egui::Shape::mesh(mesh));
        }
        if *peak && opts.peaks == 2 {
            // Bound dash geometry even for a week of alternating peaks.
            let length: f32 = points.windows(2).map(|p| p[0].distance(p[1])).sum();
            let scale = (length / (area.width() * 9.)).max(1.);
            graph_painter.extend(egui::Shape::dashed_line(
                &points,
                (1.5, line.color),
                5. * scale,
                4. * scale,
            ));
        } else {
            graph_painter.add(egui::Shape::line(points, (2., line.color)));
        }
    }
    if runs.is_empty() {
        painter.text(
            area.center(),
            egui::Align2::CENTER_CENTER,
            "Нет доступных измерений",
            egui::FontId::proportional(14.0),
            MUTED,
        );
    }
    let timestamp = navigate_plot(ui, &response, area, query, zoom)?;
    if let Some(pointer) = response.hover_pos() {
        let bucket = timestamp.div_euclid(BUCKET_SECONDS) * BUCKET_SECONDS;
        let crosshair_x = position(bucket, 0.0).x;
        if !opts.hide_cursor {
            painter.vline(crosshair_x, area.y_range(), (0.8, MUTED));
        }
        return plot_hint(response, pointer, &runs, opts, position, timestamp);
    }
    None
}

fn navigate_plot(
    ui: &egui::Ui,
    response: &egui::Response,
    area: egui::Rect,
    query: &HistoryQuery,
    zoom: &mut Option<(i64, i64)>,
) -> Option<i64> {
    let span = (query.to - query.from).max(1) as f64;
    let graph_painter = ui.painter_at(area);
    let position = |t: i64| area.left() + ((t - query.from) as f64 / span) as f32 * area.width();
    let timestamp_at = |x: f32| {
        query.from + (((x - area.left()) / area.width()).clamp(0.0, 1.0) as f64 * span) as i64
    };
    let drag_id = response.id.with("time-selection");
    let pan_id = response.id.with("time-pan");
    if response.drag_started_by(egui::PointerButton::Secondary)
        && let Some(origin) = ui.input(|i| i.pointer.press_origin())
    {
        ui.data_mut(|data| data.insert_temp(pan_id, origin.x));
    }
    if response.drag_stopped_by(egui::PointerButton::Secondary)
        && let Some(start) = ui.data_mut(|data| data.remove_temp::<f32>(pan_id))
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let dx = pointer.x - start;
        let shift = (dx / area.width() * span as f32 / 30.).round() as i64 * 30;
        let now = chrono::Utc::now().timestamp().div_euclid(30) * 30;
        let end = (query.to - shift).min(now);
        if end != query.to {
            *zoom = Some((end - span as i64, end));
        }
    }
    if response.drag_started_by(egui::PointerButton::Primary)
        && let Some(pointer) = ui
            .input(|input| input.pointer.press_origin())
            .filter(|p| area.contains(*p))
    {
        ui.ctx()
            .data_mut(|data| data.insert_temp(drag_id, timestamp_at(pointer.x)));
    }
    let drag_start = ui.ctx().data(|data| data.get_temp::<i64>(drag_id));
    if let Some(start) = drag_start
        && (response.dragged_by(egui::PointerButton::Primary)
            || response.drag_stopped_by(egui::PointerButton::Primary))
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let end = timestamp_at(pointer.x);
        graph_painter.rect_filled(
            egui::Rect::from_x_y_ranges(
                position(start.min(end))..=position(start.max(end)),
                area.y_range(),
            ),
            0.0,
            ACCENT.linear_multiply(0.2),
        );
        if response.drag_stopped_by(egui::PointerButton::Primary)
            && (position(start) - pointer.x).abs() >= 5.0
        {
            let (from, to) = zoom_window(start, end);
            let to = to.min(query.to);
            *zoom = Some((from.min(to - 60).max(query.from), to));
        }
    }
    if response.drag_stopped_by(egui::PointerButton::Primary) {
        ui.ctx().data_mut(|data| data.remove::<i64>(drag_id));
    }
    if let Some(pointer) = response.hover_pos().filter(|p| area.contains(*p)) {
        let timestamp = timestamp_at(pointer.x).min(query.to - 1);
        let wheel = ui.input_mut(|i| {
            let delta = i
                .events
                .iter()
                .filter_map(|e| {
                    if let egui::Event::MouseWheel { delta, .. } = e {
                        Some(delta.y)
                    } else {
                        None
                    }
                })
                .sum::<f32>();
            if delta != 0. {
                i.smooth_scroll_delta.y = 0.;
            }
            delta
        });
        if wheel != 0. {
            let size = ((span / 30. * if wheel > 0. { 0.5 } else { 2. }).round() as i64 * 30)
                .clamp(60, 604800);
            let now = chrono::Utc::now().timestamp().div_euclid(30) * 30;
            let end = (timestamp
                + ((query.to - timestamp) as f64 * size as f64 / span).round() as i64
                + 15)
                .div_euclid(30)
                * 30;
            if size != span as i64 {
                *zoom = Some((end.min(now) - size, end.min(now)));
            }
        }
        return Some(timestamp);
    }
    None
}

type PlotRun<'a> = (&'a ChartLine<'a>, bool, Vec<(i64, i64, f64)>);
fn plot_hint(
    response: egui::Response,
    pointer: egui::Pos2,
    runs: &[PlotRun<'_>],
    opts: &ChartOptions,
    position: impl Fn(i64, f64) -> egui::Pos2,
    timestamp: i64,
) -> Option<i64> {
    let bucket = timestamp.div_euclid(BUCKET_SECONDS) * BUCKET_SECONDS;
    response.on_hover_ui(|ui| {
        ui.strong(format!(
            "Интервал {} — {}",
            time(bucket, "%d.%m.%Y %H:%M:%S"),
            time(bucket + BUCKET_SECONDS, "%H:%M:%S %Z")
        ));
        let mut hits = Vec::new();
        for (line, peak, run) in runs {
            let i = run.partition_point(|v| v.1 <= timestamp);
            if let Some(&(t, end, v)) = run.get(i).filter(|v| v.0 <= timestamp) {
                hits.push(((position(t, v).y - pointer.y).abs(), line, peak, t, end, v));
            }
        }
        if opts.nearest {
            hits.sort_by(|a, b| a.0.total_cmp(&b.0));
            hits.truncate(1);
        }
        if hits.is_empty() {
            ui.weak("Нет измерений");
        }
        for (_, line, peak, t, end, v) in hits {
            let metric = line.metric;
            let point = hovered_point(line.points, timestamp);
            ui.colored_label(
                line.color,
                format!(
                    "{} · {}–{} · {}: {}",
                    line.name,
                    time(t, "%H:%M:%S"),
                    time(end, "%H:%M:%S"),
                    if opts.volume {
                        "объём"
                    } else if *peak {
                        "пик"
                    } else if opts.smoothing > 1 {
                        "сглажено"
                    } else {
                        "среднее"
                    },
                    opts.axis_label(metric, v)
                ),
            );
            if let Some(p) = point
                && metric.observed(p) < 29.99
            {
                ui.label(
                    egui::RichText::new(format!("Наблюдалось {:.1} с из 30 с", metric.observed(p)))
                        .small()
                        .color(MUTED),
                );
            }
        }
    });
    Some(bucket)
}

fn extra_metrics(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    values: &std::collections::BTreeMap<crate::metrics::MetricKind, HistoricalMetric>,
) {
    egui::Grid::new(id).striped(true).show(ui, |ui| {
        ui.label("Показатель");
        ui.label("Среднее");
        ui.label("Пик");
        ui.label("Покрытие");
        ui.end_row();
        for (&kind, value) in values {
            ui.label(kind.label()).on_hover_text(kind.description());
            ui.label(kind.format(Some(value.average)));
            ui.label(kind.format(Some(value.peak)));
            ui.label(format!("{:.1} с", value.observed_secs));
            ui.end_row();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "manual timing, run with --ignored --nocapture"]
    fn benchmark_unchanged_comparison_picker() {
        let ctx = egui::Context::default();
        super::super::configure(&ctx);
        let data = HistoryData {
            applications: (1..=4_000)
                .map(|id| ApplicationSummary {
                    id,
                    name: format!("app-{id}"),
                    executable: format!("/path/to/app-{id}"),
                    cpu_observed_secs: 30.,
                    cpu_seconds: Some((id * 673 % 997) as f64 / 100.),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let mut history = HistoryUi::default();
        let mut elapsed = Vec::new();
        for _ in 0..15 {
            let start = Instant::now();
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1190., 680.),
                )),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                history.workspace(ui, &data, HistoryMode::Compare)
            });
            elapsed.push(start.elapsed());
            output.textures_delta.clear();
        }
        elapsed.sort();
        eprintln!(
            "4,000 unchanged choices, median picker frame: {:?}",
            elapsed[7]
        );
    }

    #[test]
    fn slow_refresh_waits_for_completion_and_never_relabels_automatic_leaders() {
        let mut history = HistoryUi {
            last_request: Some(Instant::now() - Duration::from_secs(20)),
            requested_query: HistoryQuery {
                request_id: 7,
                leaders_by: Some(Metric::Ram),
                ..Default::default()
            },
            auto_metric: Metric::Ram,
            ..Default::default()
        };
        assert_eq!(history.refresh_delay(), None);
        assert!(!history.series_ready(HistoryMode::Compare));
        history.accept_view(Arc::new(HistoryView {
            request_id: 7,
            status: HistoryStatus {
                ready: true,
                ..Default::default()
            },
            ..Default::default()
        }));
        assert!(history.series_ready(HistoryMode::Compare));
        assert!(history.refresh_delay().unwrap() > Duration::ZERO);
        history.auto_metric = Metric::Gpu;
        assert!(!history.series_ready(HistoryMode::Compare));
        assert!(!history.series_ready(HistoryMode::Applications));
        history.last_request = Some(Instant::now() - Duration::from_secs(20));
        assert_eq!(history.refresh_delay(), Some(Duration::ZERO));
        history.end = Some(100);
        assert_eq!(history.refresh_delay(), None);
    }

    #[test]
    fn opening_process_history_only_matches_the_requested_application_in_a_new_result() {
        let process = crate::model::ProcessRow {
            name: "same".into(),
            executable: "/bin/right".into(),
            ..Default::default()
        };
        let view = |request_id, path: &str| {
            Arc::new(HistoryView {
                request_id,
                status: HistoryStatus {
                    ready: true,
                    ..Default::default()
                },
                data: Arc::new(HistoryData {
                    applications: vec![
                        ApplicationSummary {
                            id: 1,
                            name: "same".into(),
                            ..Default::default()
                        },
                        ApplicationSummary {
                            id: 2,
                            name: "same".into(),
                            executable: path.into(),
                            ..Default::default()
                        },
                    ],
                    ..Default::default()
                }),
                ..Default::default()
            })
        };
        let mut history = HistoryUi::default();
        history.explore_application(Metric::Read, &process);
        history.requested_query.request_id = 2;
        history.last_request = Some(Instant::now());
        history.accept_view(view(1, "/bin/right"));
        assert!(history.pending_app.is_some());
        assert!(history.selected.is_none());
        history.accept_view(view(2, "/bin/wrong"));
        assert!(history.selected.is_none());
        assert!(history.feedback.is_some());
        history.explore_application(Metric::Read, &process);
        history.requested_query.request_id = 3;
        history.last_request = Some(Instant::now());
        history.accept_view(view(3, "/bin/right"));
        assert_eq!(history.selected, Some(2));
        assert_eq!(history.metric, Metric::Read);
        assert!(history.show_chart[0]);
        assert!(history.last_request.is_none());
        assert!(!history.series_ready(HistoryMode::Applications));
    }

    #[test]
    fn refresh_keeps_displayed_query_and_snapshot_until_matching_result_arrives() {
        let mut history = HistoryUi {
            last_request: Some(Instant::now()),
            ..Default::default()
        };
        history.requested_query = HistoryQuery {
            request_id: 1,
            from: 0,
            to: 900,
            application_ids: vec![],
            leaders_by: None,
        };
        history.accept_view(Arc::new(HistoryView {
            request_id: 1,
            status: HistoryStatus {
                ready: true,
                ..Default::default()
            },
            ..Default::default()
        }));
        history.requested_query = HistoryQuery {
            request_id: 2,
            from: 30,
            to: 930,
            application_ids: vec![],
            leaders_by: None,
        };
        history.accept_view(Arc::new(HistoryView {
            request_id: 1,
            ..Default::default()
        }));
        assert_eq!(history.query.to, 900);
        assert_eq!(history.displayed.as_ref().unwrap().request_id, 1);
        history.accept_view(Arc::new(HistoryView {
            request_id: 2,
            status: HistoryStatus {
                ready: true,
                ..Default::default()
            },
            ..Default::default()
        }));
        assert_eq!(history.query.to, 930);
        assert_eq!(history.displayed.as_ref().unwrap().request_id, 2);
    }
    #[test]
    fn comparison_uses_desktop_height_for_visible_choices() {
        let ctx = egui::Context::default();
        super::super::configure(&ctx);
        let data = HistoryData {
            applications: (1..=60)
                .map(|id| ApplicationSummary {
                    id,
                    name: format!("choice-{id}"),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let mut history = HistoryUi::default();
        for height in [380., 680.] {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(820., height),
                    )),
                    ..Default::default()
                },
                |ui| history.workspace(ui, &data, HistoryMode::Compare),
            );
            output.textures_delta.clear();
            let visible = output.shapes.iter().filter(|s| matches!(&s.shape,
                egui::Shape::Text(t) if t.galley.text().starts_with("choice-") && s.clip_rect.contains(t.pos)
            )).count();
            assert!(
                visible >= if height > 600. { 8 } else { 5 },
                "visible: {visible}"
            );
        }
    }
    #[test]
    fn zooming_past_an_app_lifetime_preserves_removable_choices() {
        let ctx = egui::Context::default();
        let mut history = HistoryUi {
            compare: vec![1, 2],
            ..Default::default()
        };
        let mut data = HistoryData {
            applications: (1..=2)
                .map(|id| ApplicationSummary {
                    id,
                    name: format!("app{id}"),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        for count in [2, 1] {
            data.applications.truncate(count);
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                history.workspace(ui, &data, HistoryMode::Compare)
            });
            output.textures_delta.clear();
            assert_eq!(history.compare, [1, 2]);
            assert_eq!(
                output
                    .shapes
                    .iter()
                    .filter(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()=="×"))
                    .count(),
                2
            );
        }
    }
    #[test]
    fn compact_comparison_keeps_all_eight_remove_controls_in_view() {
        let ctx = egui::Context::default();
        super::super::configure(&ctx);
        let data = HistoryData {
            applications: (1..=8)
                .map(|id| ApplicationSummary {
                    id,
                    name: format!("very-long-application-name-number-{id}.exe"),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let mut history = HistoryUi {
            compare: (1..=8).collect(),
            query: HistoryQuery {
                from: 0,
                to: 900,
                application_ids: (1..=8).collect(),
                ..Default::default()
            },
            ..Default::default()
        };
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(830., 398.),
                )),
                ..Default::default()
            },
            |ui| history.workspace(ui, &data, HistoryMode::Compare),
        );
        output.textures_delta.clear();
        let visible = output.shapes.iter().filter(|s| matches!(&s.shape,
            egui::Shape::Text(t) if t.galley.text() == "×" && s.clip_rect.contains(t.pos + t.galley.size())
        )).count();
        assert_eq!(visible, 8);
        assert!(output.shapes.iter().any(|s| matches!(&s.shape,
            egui::Shape::Text(t) if t.galley.text() == "Сравнить" && s.clip_rect.contains(t.pos + t.galley.size())
        )));
    }
    #[test]
    fn comparison_checkboxes_stay_in_place_and_allow_replacement_at_limit() {
        let ctx = egui::Context::default();
        let data = HistoryData {
            applications: (1..=9)
                .map(|id| ApplicationSummary {
                    id,
                    name: format!("test-app-{id}"),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let mut history = HistoryUi::default();
        let mut frame = |events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1440., 900.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    history.workspace(ui, &data, HistoryMode::Compare);
                },
            );
            output.textures_delta.clear();
            let positions: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text().starts_with("test-app-") => {
                        Some(t.pos + egui::vec2(3., 6.))
                    }
                    _ => None,
                })
                .take(9)
                .collect();
            (positions, history.compare.clone())
        };
        frame(vec![]);
        let (positions, _) = frame(vec![]);
        assert_eq!(positions.len(), 9);
        for (index, expected) in [
            (0, vec![1]),
            (1, vec![1, 2]),
            (2, vec![1, 2, 3]),
            (3, vec![1, 2, 3, 4]),
            (4, vec![1, 2, 3, 4, 5]),
            (5, vec![1, 2, 3, 4, 5, 6]),
            (6, vec![1, 2, 3, 4, 5, 6, 7]),
            (7, vec![1, 2, 3, 4, 5, 6, 7, 8]),
            (8, vec![1, 2, 3, 4, 5, 6, 7, 8]),
            (1, vec![1, 3, 4, 5, 6, 7, 8]),
            (8, vec![1, 3, 4, 5, 6, 7, 8, 9]),
        ] {
            let pos = positions[index];
            let button = |pressed| egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            };
            frame(vec![egui::Event::PointerMoved(pos), button(true)]);
            frame(vec![button(false)]);
            let (actual, ids) = frame(vec![]);
            assert_eq!(ids, expected);
            assert_eq!(actual, positions);
        }
    }
    #[test]
    fn history_selection_reuses_list_but_blocks_previous_series_and_csv() {
        let mut intent = QueryIntent {
            leaders_by: None,
            seconds: 900,
            end: None,
            mode: HistoryMode::Applications,
            ids: vec![1],
        };
        let mut history = HistoryUi {
            selected: Some(1),
            intent: Some(intent.clone()),
            query: HistoryQuery {
                application_ids: vec![1],
                ..Default::default()
            },
            displayed: Some(Arc::new(HistoryView::default())),
            ..Default::default()
        };
        assert!(history.series_ready(HistoryMode::Applications));
        history.selected = Some(2);
        intent.ids = vec![2];
        history.set_intent(intent);
        assert!(history.displayed.is_some());
        assert!(!history.series_ready(HistoryMode::Applications));
        history.selected = None;
        assert!(!history.series_ready(HistoryMode::Applications));
        history.query.application_ids.clear();
        assert!(history.series_ready(HistoryMode::Applications));
    }

    #[test]
    fn comparison_picker_stays_available_during_consecutive_selections() {
        let mut intent = QueryIntent {
            leaders_by: None,
            seconds: 900,
            end: None,
            mode: HistoryMode::Compare,
            ids: vec![],
        };
        let snapshot = Arc::new(HistoryView::default());
        let mut history = HistoryUi {
            intent: Some(intent.clone()),
            displayed: Some(snapshot.clone()),
            ..Default::default()
        };
        for id in 1..=4 {
            intent.ids.push(id);
            history.set_intent(intent.clone());
            assert!(
                history
                    .displayed
                    .as_ref()
                    .is_some_and(|v| Arc::ptr_eq(v, &snapshot))
            );
            assert!(history.last_request.is_none());
        }
    }
    #[test]
    fn changed_window_or_mode_discards_cached_data_and_rejects_old_results() {
        let initial = QueryIntent {
            leaders_by: None,
            seconds: 900,
            end: None,
            mode: HistoryMode::Applications,
            ids: vec![],
        };
        for changed in [
            QueryIntent {
                seconds: 300,
                ..initial.clone()
            },
            QueryIntent {
                end: Some(900),
                ..initial.clone()
            },
            QueryIntent {
                mode: HistoryMode::Compare,
                ..initial.clone()
            },
        ] {
            let mut history = HistoryUi {
                intent: Some(initial.clone()),
                last_request: Some(Instant::now()),
                requested_query: HistoryQuery {
                    request_id: 1,
                    ..Default::default()
                },
                displayed: Some(Arc::new(HistoryView::default())),
                ..Default::default()
            };
            history.set_intent(initial.clone());
            assert!(history.displayed.is_some());
            history.set_intent(changed);
            assert!(history.displayed.is_none());
            history.accept_view(Arc::new(HistoryView {
                request_id: 1,
                status: HistoryStatus {
                    ready: true,
                    ..Default::default()
                },
                ..Default::default()
            }));
            assert!(history.displayed.is_none());
        }
    }
    #[test]
    fn successful_empty_query_is_accepted_despite_an_independent_recording_warning() {
        let mut history = HistoryUi {
            last_request: Some(Instant::now()),
            requested_query: HistoryQuery {
                request_id: 3,
                from: 0,
                to: 900,
                ..Default::default()
            },
            ..Default::default()
        };
        history.accept_view(Arc::new(HistoryView {
            request_id: 3,
            status: HistoryStatus {
                ready: true,
                error: Some("recording warning".into()),
                ..Default::default()
            },
            ..Default::default()
        }));
        assert_eq!(history.query.request_id, 3);
        assert!(history.displayed.is_some());
    }
    #[test]
    fn failed_refresh_preserves_displayed_data_without_accepting_failed_query() {
        let displayed = Arc::new(HistoryView {
            request_id: 1,
            ..Default::default()
        });
        let mut history = HistoryUi {
            last_request: Some(Instant::now()),
            query: HistoryQuery {
                request_id: 1,
                ..Default::default()
            },
            requested_query: HistoryQuery {
                request_id: 2,
                ..Default::default()
            },
            displayed: Some(displayed.clone()),
            ..Default::default()
        };
        history.accept_view(Arc::new(HistoryView {
            request_id: 2,
            query_error: Some("query failed".into()),
            status: HistoryStatus {
                ready: true,
                ..Default::default()
            },
            ..Default::default()
        }));
        assert!(Arc::ptr_eq(history.displayed.as_ref().unwrap(), &displayed));
        assert_eq!(history.query.request_id, 1);
    }
    #[test]
    fn dense_plot_preserves_extrema_order_and_pixel_boundaries() {
        let mut points: Vec<_> = [5., 8., 6., 3., 4., 4., 1., 9., 7., 2.]
            .into_iter()
            .enumerate()
            .map(|(x, y)| egui::pos2(x as f32 / 5., y))
            .collect();
        screen_points(&mut points);
        assert_eq!(
            points.iter().map(|p| p.y).collect::<Vec<_>>(),
            [5., 8., 3., 4., 4., 1., 9., 2.]
        );
    }
    #[test]
    fn graph_drag_selects_time_from_press_origin_and_waits_for_release() {
        let context = egui::Context::default();
        let mut zoom = None;
        let query = HistoryQuery {
            from: 0,
            to: 900,
            ..Default::default()
        };
        let mut frame = |events| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(960.0, 600.0),
                )),
                events,
                ..Default::default()
            };
            let mut output = context.run_ui(input, |root_ui| {
                egui::CentralPanel::default().show(root_ui, |ui| {
                    plot(
                        ui,
                        &ChartOptions::default(),
                        &[],
                        Metric::Cpu,
                        &query,
                        &mut zoom,
                        150.0,
                    );
                });
            });
            output.textures_delta.clear();
            zoom
        };
        frame(vec![]);
        let press = egui::pos2(200.0, 90.0);
        let release = egui::pos2(500.0, 90.0);
        frame(vec![
            egui::Event::PointerMoved(press),
            egui::Event::PointerButton {
                pos: press,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        assert!(frame(vec![egui::Event::PointerMoved(release)]).is_none());
        let (from, to) = frame(vec![egui::Event::PointerButton {
            pos: release,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }])
        .expect("drag must zoom on release");
        assert!(
            from < 200,
            "selection starts at the press, rather than the first drag frame"
        );
        assert!(to - from > 250 && to - from < 400);
        assert_eq!(from % BUCKET_SECONDS, 0);
        assert_eq!(to % BUCKET_SECONDS, 0);
        let previous = Some((from, to));
        frame(vec![
            egui::Event::PointerMoved(press),
            egui::Event::PointerButton {
                pos: press,
                button: egui::PointerButton::Secondary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        assert_eq!(frame(vec![egui::Event::PointerMoved(release)]), previous);
        let (from, to) = frame(vec![egui::Event::PointerButton {
            pos: release,
            button: egui::PointerButton::Secondary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }])
        .expect("secondary drag must pan on release");
        assert_eq!(to - from, 900);
        assert!((-360..=-300).contains(&from));
    }
    #[test]
    fn short_zoom_axis_labels_include_seconds() {
        assert_eq!(axis_time_format(604800), "%d.%m %H:%M");
        assert_eq!(axis_time_format(60), "%H:%M:%S");
        assert_eq!(axis_time_format(299), "%H:%M:%S");
        assert_eq!(axis_time_format(300), "%H:%M");
    }
    #[test]
    fn memory_overlay_uses_its_own_coverage_and_requires_capacity() {
        let mut point = HistoryPoint {
            ram_avg: Some(1024.),
            ram_observed_secs: 30.,
            duration_secs: 30.,
            ..Default::default()
        };
        let metric = Metric::RamPercent(4096);
        assert_eq!(metric.value(&point), Some(25.));
        assert_eq!(Metric::RamPercent(0).value(&point), None);
        point.ram_observed_secs = 0.;
        assert!(segments(&[point], metric).is_empty());
    }
    #[test]
    fn zoom_is_bucket_aligned_bounded_and_direction_independent() {
        assert_eq!(zoom_window(185, 65), zoom_window(65, 185));
        assert_eq!(zoom_window(65, 185), (60, 210));
        assert_eq!(zoom_window(95, 96), (90, 150));
        assert_eq!(zoom_window(0, 100_000), (0, 100_020));
        assert_eq!(zoom_window(0, 800_000), (0, 604_800));
    }
    #[test]
    fn step_volume_counts_only_measured_seconds_and_never_smooths() {
        let points: Vec<_> = [(0, 30.), (30, 30.), (60, 4.)]
            .into_iter()
            .map(|(timestamp, network_observed_secs)| HistoryPoint {
                timestamp,
                network_observed_secs,
                down_bps: Some(5.),
                up_bps: Some(2.),
                ..Default::default()
            })
            .collect();
        let opts = ChartOptions {
            step: 2,
            volume: true,
            smoothing: 3,
            ..Default::default()
        };
        let volumes: Vec<_> = graph_runs(&points, Metric::Traffic, false, true)
            .iter()
            .flat_map(|run| reduce_run(run, opts, false, 0))
            .collect();
        assert_eq!(volumes, [(0, 60, 420.), (60, 90, 28.)]);
    }
    #[test]
    fn step_and_smoothing_preserve_peaks_and_stop_at_gaps() {
        let points: Vec<_> = [(0, 10.), (30, 20.), (60, 30.), (150, 5.)]
            .into_iter()
            .map(|(timestamp, value)| HistoryPoint {
                timestamp,
                cpu_avg: Some(value),
                cpu_peak: Some(value + 2.),
                cpu_observed_secs: 30.,
                ..Default::default()
            })
            .collect();
        let opts = ChartOptions {
            step: 1,
            smoothing: 2,
            ..Default::default()
        };
        let reduced = |peak| {
            traces(&points, Metric::Cpu, peak)
                .iter()
                .flat_map(|run| reduce_run(run, opts, peak, 0))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            reduced(false),
            [(0, 60, 15.), (60, 90, 20.), (150, 180, 5.)]
        );
        assert_eq!(reduced(true), [(0, 60, 22.), (60, 90, 32.), (150, 180, 7.)]);
    }
    #[test]
    fn percent_axes_remain_zero_to_full_machine_capacity() {
        assert_eq!(axis_max(Metric::Cpu, [23.0, 99.9].into_iter()), 100.0);
        assert_eq!(axis_max(Metric::Gpu, [0.0, 85.0].into_iter()), 100.0);
        assert_eq!(axis_max(Metric::Cpu, std::iter::empty()), 100.0);
        assert_eq!(axis_max(Metric::Ram, [200.0].into_iter()), 210.0);
    }
    #[test]
    fn hover_uses_real_bucket_timestamp_and_never_a_nearest_point_across_a_gap() {
        let points = vec![
            HistoryPoint {
                timestamp: 30,
                cpu_avg: Some(12.0),
                ..Default::default()
            },
            HistoryPoint {
                timestamp: 90,
                cpu_avg: Some(20.0),
                ..Default::default()
            },
        ];
        let point = hovered_point(&points, 45).unwrap();
        assert_eq!(point.timestamp, 30);
        assert_eq!(point.cpu_avg, Some(12.0));
        assert!(hovered_point(&points, 60).is_none());
        assert_eq!(hovered_point(&points, 90).unwrap().timestamp, 90);
    }
    #[test]
    fn focused_window_includes_the_sample_but_no_wholly_future_bucket() {
        for (sample, now, expected) in [(0, 100, 60), (30, 59, 60), (29, 30, 60), (60, 59, 90)] {
            let end = focus_end(sample, now);
            assert_eq!(end, expected);
            let (from, to) = bucket_window(end, 120);
            assert!((from..to).contains(&sample));
        }
    }

    #[test]
    fn query_windows_cover_exact_ranges_with_no_partial_right_bucket() {
        for seconds in [300, 900, 1800, 3600, 21600, 43200, 86400] {
            let (from, to) = bucket_window(1_700_000_023, seconds);
            assert_eq!(to % BUCKET_SECONDS, 0);
            assert!(to <= 1_700_000_023);
            assert!(1_700_000_023 - to < BUCKET_SECONDS);
            assert_eq!(to - from, seconds);
        }
    }
    #[test]
    fn offline_and_unknown_intervals_never_join_chart_segments() {
        let points = vec![
            HistoryPoint {
                timestamp: 0,
                duration_secs: 30.0,
                cpu_observed_secs: 30.0,
                gpu_observed_secs: 30.0,
                cpu_avg: Some(1.0),
                gpu_avg: Some(1.0),
                ..Default::default()
            },
            HistoryPoint {
                timestamp: 30,
                duration_secs: 30.0,
                cpu_observed_secs: 30.0,
                cpu_avg: Some(2.0),
                ..Default::default()
            },
            HistoryPoint {
                timestamp: 90,
                duration_secs: 30.0,
                cpu_observed_secs: 30.0,
                gpu_observed_secs: 30.0,
                cpu_avg: Some(3.0),
                gpu_avg: Some(3.0),
                ..Default::default()
            },
        ];
        assert_eq!(
            segments(&points, Metric::Cpu),
            vec![vec![(0, 1.0), (30, 2.0)], vec![(90, 3.0)]]
        );
        assert_eq!(
            segments(&points, Metric::Gpu),
            vec![vec![(0, 1.0)], vec![(90, 3.0)]]
        );
    }
    #[test]
    fn partially_observed_buckets_are_isolated_instead_of_bridging_unknown_time() {
        let points = vec![
            HistoryPoint {
                cpu_avg: Some(0.0),
                timestamp: 0,
                duration_secs: 30.0,
                cpu_observed_secs: 30.0,
                ..Default::default()
            },
            HistoryPoint {
                cpu_avg: Some(0.0),
                timestamp: 30,
                duration_secs: 12.0,
                cpu_observed_secs: 12.0,
                ..Default::default()
            },
            HistoryPoint {
                cpu_avg: Some(0.0),
                timestamp: 60,
                duration_secs: 30.0,
                cpu_observed_secs: 30.0,
                ..Default::default()
            },
        ];
        assert_eq!(
            segments(&points, Metric::Cpu)
                .iter()
                .map(Vec::len)
                .collect::<Vec<_>>(),
            vec![1, 1, 1]
        );
    }
    #[test]
    fn unavailable_cpu_breaks_cpu_chart_without_hiding_known_ram() {
        let points = [
            HistoryPoint {
                timestamp: 0,
                duration_secs: 30.0,
                cpu_avg: Some(10.0),
                cpu_observed_secs: 30.0,
                ram_avg: Some(100.0),
                ram_observed_secs: 30.0,
                ..Default::default()
            },
            HistoryPoint {
                timestamp: 30,
                duration_secs: 30.0,
                cpu_avg: None,
                cpu_observed_secs: 0.0,
                ram_avg: Some(200.0),
                ram_observed_secs: 30.0,
                ..Default::default()
            },
            HistoryPoint {
                timestamp: 60,
                duration_secs: 30.0,
                cpu_avg: Some(30.0),
                cpu_observed_secs: 30.0,
                ram_avg: Some(300.0),
                ram_observed_secs: 30.0,
                ..Default::default()
            },
        ];
        assert_eq!(
            segments(&points, Metric::Cpu),
            vec![vec![(0, 10.0)], vec![(60, 30.0)]]
        );
        assert_eq!(
            segments(&points, Metric::Ram),
            vec![vec![(0, 100.0), (30, 200.0), (60, 300.0)]]
        );
    }

    #[test]
    fn nonfinite_values_break_charts_and_coverage_is_bounded() {
        let points = vec![HistoryPoint {
            timestamp: 0,
            cpu_avg: Some(f64::NAN),
            ..Default::default()
        }];
        assert!(segments(&points, Metric::Cpu).is_empty());
        assert_eq!(coverage(60.0, 30), 100.0);
        assert_eq!(coverage(15.0, 30), 50.0);
        assert_eq!(time(0, "%Y"), "1970");
    }
}
