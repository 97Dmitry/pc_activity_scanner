//! Query orchestration and historical presentation. No database or sampling access.
use super::{ACCENT, MUTED, RAM};
use crate::history::{HistoryService, types::*};
use crate::history_export::export_history;
use crate::model::{format_bytes, format_rate};
use chrono::{DateTime, Local};
use eframe::egui;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

mod workspace;

pub const GPU: egui::Color32 = super::COLORS[1];
pub const NETWORK: egui::Color32 = egui::Color32::from_rgb(95, 211, 163);
const APP_COLORS: [egui::Color32; 4] = [GPU, super::COLORS[2], ACCENT, RAM];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HistoryMode {
    Applications,
    Compare,
}
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Ranking {
    #[default]
    Cpu,
    Activity,
    Contribution,
    Ram,
    Traffic,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Metric {
    Cpu,
    Ram,
    RamPercent(u64),
    Gpu,
    Download,
    Upload,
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
        }
    }
    fn observed(self, point: &HistoryPoint) -> f64 {
        match self {
            Self::Cpu => point.cpu_observed_secs,
            Self::Ram | Self::RamPercent(_) => point.ram_observed_secs,
            Self::Gpu => point.gpu_observed_secs,
            Self::Download | Self::Upload => point.network_observed_secs,
        }
    }
    fn format(self, value: f64) -> String {
        match self {
            Self::Cpu | Self::Gpu | Self::RamPercent(_) => format!("{value:.1}%"),
            Self::Ram => format_bytes(value.max(0.0) as u64),
            Self::Download | Self::Upload => format_rate(Some(value)),
        }
    }
}
#[derive(Clone, PartialEq, Eq)]
struct QueryIntent {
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
    last_request: Option<Instant>,
    pickers: [workspace::Picker; 2],
    show_chart: [bool; 2],
    selected: Option<i64>,
    compare: Vec<i64>,
    metric: Metric,
    details: bool,
    export: Option<mpsc::Receiver<Result<std::path::PathBuf, String>>>,
    pub feedback: Option<String>,
    pub diagnostics_requested: bool,
    pub diagnostic_error: Option<String>,
}
impl Default for HistoryUi {
    fn default() -> Self {
        Self {
            seconds: 15 * 60,
            end: None,
            query: HistoryQuery::default(),
            requested_query: HistoryQuery::default(),
            displayed: None,
            intent: None,
            pending_zoom: None,
            last_request: None,
            pickers: Default::default(),
            show_chart: [false; 2],
            selected: None,
            compare: Vec::new(),
            metric: Metric::Cpu,
            details: false,
            export: None,
            feedback: None,
            diagnostics_requested: false,
            diagnostic_error: None,
        }
    }
}
impl HistoryUi {
    pub fn invalidate(&mut self) {
        self.last_request = None;
    }
    pub fn cleared(&mut self) {
        self.show_chart = [false; 2];
        self.selected = None;
        self.compare.clear();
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
            seconds: self.seconds,
            end: self.end,
            mode,
            ids,
        };
        self.set_intent(intent.clone());
        let refresh = self.last_request.is_none()
            || (self.end.is_none()
                && self
                    .last_request
                    .is_some_and(|t| t.elapsed() >= Duration::from_secs(15)));
        if !refresh {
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
        };
        if service.request(query.clone()) {
            self.requested_query = query;
            self.last_request = Some(Instant::now());
        } else {
            self.last_request = None;
        }
    }
    fn set_intent(&mut self, intent: QueryIntent) {
        if self.intent.as_ref() != Some(&intent) {
            if self
                .intent
                .as_ref()
                .is_some_and(|old| old.mode != intent.mode)
            {
                self.details = false;
                self.metric = Metric::Cpu;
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
        if self.last_request.is_some()
            && view.request_id == self.requested_query.request_id
            && view.status.ready
            && view.query_error.is_none()
        {
            self.query = self.requested_query.clone();
            self.displayed = Some(view);
        }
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
        self.poll_export();
        let comparing = mode == HistoryMode::Compare;
        let index = usize::from(comparing);
        if self.show_chart[index]
            && (ui
                .button(if comparing {
                    "‹  Изменить выбор"
                } else {
                    "‹  История"
                })
                .clicked()
                || ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)))
        {
            self.show_chart[index] = false;
            self.details = false;
            if !comparing {
                self.selected = None;
            }
        }
        self.toolbar(ui, comparing);
        self.request(service, mode);
        let latest = service.view();
        self.accept_view(Arc::clone(&latest));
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
                    time(display_from, "%d.%m %H:%M"),
                    time(display_to, "%d.%m %H:%M %Z")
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
                if comparing && !self.show_chart[1] {
                    ui.weak("Выберите от 2 до 4 приложений");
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
                    std::thread::spawn(move || {
                        let _ = tx.send(export_history(&query, &view));
                    });
                    self.export = Some(rx);
                }
            });
        });
        ui.add_space(8.0);
        if latest.status.error.is_some() {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(RAM, "Не все измерения истории доступны");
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
        if latest.request_id == self.requested_query.request_id && latest.query_error.is_some() {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(RAM, "Не удалось обновить выбранный период");
                if matching && !series_ready && ui.button("Повторить").clicked() {
                    self.invalidate();
                }
                if ui.small_button("Подробнее").clicked() {
                    self.diagnostics_requested = true;
                }
            });
        }
        if !matching
            && latest.request_id == self.requested_query.request_id
            && latest.query_error.is_some()
            && latest.status.ready
        {
            ui.label(
                "Не удалось загрузить выбранный период. Измените период или повторите запрос.",
            );
            if ui.button("Повторить").clicked() {
                self.invalidate();
            }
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
            ui.label(if view.status.enabled { "История появляется во время работы приложения. Выберите другой период или дождитесь записи первого интервала." } else { "Запись выключена. Сохранённые периоды доступны; включить запись можно в настройках." });
            return;
        }
        self.workspace(ui, &view.data, mode);
        if let Some((from, to)) = self.pending_zoom.take() {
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
fn time(timestamp: i64, pattern: &str) -> String {
    DateTime::from_timestamp(timestamp, 0)
        .map(|dt| dt.with_timezone(&Local).format(pattern).to_string())
        .unwrap_or_else(|| "—".into())
}
fn duration(seconds: f64) -> String {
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
fn zoom_window(start: i64, end: i64) -> (i64, i64) {
    let from = start.min(end).div_euclid(BUCKET_SECONDS) * BUCKET_SECONDS;
    let to = start.max(end).div_euclid(BUCKET_SECONDS) * BUCKET_SECONDS
        + i64::from(start.max(end).rem_euclid(BUCKET_SECONDS) != 0) * BUCKET_SECONDS;
    (from, (from + 60).max(to).min(from + 86400))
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
    let mut result = Vec::new();
    let mut current = Vec::new();
    let mut previous = None;
    let mut previous_complete = false;
    for point in points {
        let value = metric.value(point).filter(|v| v.is_finite());
        let complete = metric.observed(point) >= BUCKET_SECONDS as f64 - 0.01;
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
    points.iter().find(|point| point.timestamp == bucket)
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
fn plot(
    ui: &mut egui::Ui,
    title: &str,
    lines: &[ChartLine<'_>],
    metric: Metric,
    query: &HistoryQuery,
    zoom: &mut Option<(i64, i64)>,
    height: f32,
) -> Option<i64> {
    if !title.is_empty() {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.strong(title);
            if lines.len() == 1
                && let Some(last) = lines
                    .first()
                    .and_then(|l| l.points.iter().rev().find_map(|p| metric.value(p)))
            {
                ui.label(egui::RichText::new(metric.format(last)).color(lines[0].color));
            }
        });
    }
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
    let max = axis_max(
        metric,
        lines
            .iter()
            .flat_map(|line| line.points)
            .filter_map(|point| metric.value(point)),
    );
    let span = (query.to - query.from).max(1) as f64;
    let position = |t: i64, v: f64| {
        egui::pos2(
            area.left() + ((t - query.from) as f64 / span) as f32 * area.width(),
            area.bottom() - (v / max).clamp(0.0, 1.0) as f32 * area.height(),
        )
    };
    for fraction in [0.0, 0.25, 0.5, 0.75, 1.0] {
        let y = area.bottom() - fraction * area.height();
        painter.line_segment(
            [egui::pos2(area.left(), y), egui::pos2(area.right(), y)],
            egui::Stroke::new(0.5, egui::Color32::from_rgb(47, 61, 79)),
        );
        painter.text(
            egui::pos2(area.left() - 8.0, y),
            egui::Align2::RIGHT_CENTER,
            metric.format(fraction as f64 * max),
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
                query.from + (span * fraction as f64) as i64,
                axis_time_format(query.to - query.from),
            ),
            egui::FontId::proportional(14.0),
            MUTED,
        );
    }
    let mut has_values = false;
    for line in lines {
        for segment in segments(line.points, line.metric) {
            has_values = true;
            if segment.len() == 1 {
                graph_painter.circle_filled(position(segment[0].0, segment[0].1), 2.0, line.color);
            } else {
                graph_painter.add(egui::Shape::line(
                    segment.into_iter().map(|(t, v)| position(t, v)).collect(),
                    egui::Stroke::new(2.0, line.color),
                ));
            }
        }
    }
    if !has_values {
        painter.text(
            area.center(),
            egui::Align2::CENTER_CENTER,
            "Нет доступных измерений",
            egui::FontId::proportional(14.0),
            MUTED,
        );
    }
    let timestamp_at = |x: f32| {
        query.from + (((x - area.left()) / area.width()).clamp(0.0, 1.0) as f64 * span) as i64
    };
    let drag_id = response.id.with("time-selection");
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
                position(start.min(end), 0.0).x..=position(start.max(end), 0.0).x,
                area.y_range(),
            ),
            0.0,
            ACCENT.linear_multiply(0.2),
        );
        if response.drag_stopped_by(egui::PointerButton::Primary)
            && (position(start, 0.0).x - pointer.x).abs() >= 5.0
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
        let bucket = timestamp.div_euclid(BUCKET_SECONDS) * BUCKET_SECONDS;
        let crosshair_x = position(bucket, 0.0).x;
        painter.line_segment(
            [
                egui::pos2(crosshair_x, area.top()),
                egui::pos2(crosshair_x, area.bottom()),
            ],
            egui::Stroke::new(0.8, MUTED),
        );
        response.on_hover_ui(|ui| {
            ui.strong(format!(
                "Интервал {} — {}",
                time(bucket, "%d.%m.%Y %H:%M:%S"),
                time(bucket + BUCKET_SECONDS, "%H:%M:%S %Z")
            ));
            for line in lines {
                let metric = line.metric;
                let point = hovered_point(line.points, timestamp);
                ui.colored_label(
                    line.color,
                    format!(
                        "{}: {}",
                        line.name,
                        point
                            .and_then(|p| metric.value(p))
                            .map_or_else(|| "— нет измерения".into(), |v| metric.format(v))
                    ),
                );
                if let Some(p) = point {
                    ui.label(
                        egui::RichText::new(format!(
                            "Наблюдалось {:.1} с из 30 с",
                            metric.observed(p)
                        ))
                        .small()
                        .color(MUTED),
                    );
                }
            }
        });
        return Some(bucket);
    }
    None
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
    fn compact_comparison_keeps_all_four_remove_controls_in_view() {
        let ctx = egui::Context::default();
        super::super::configure(&ctx);
        let data = HistoryData {
            applications: (1..=4)
                .map(|id| ApplicationSummary {
                    id,
                    name: format!("very-long-application-name-number-{id}.exe"),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let mut history = HistoryUi {
            compare: vec![1, 2, 3, 4],
            query: HistoryQuery {
                from: 0,
                to: 900,
                application_ids: vec![1, 2, 3, 4],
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
        assert_eq!(visible, 4);
        assert!(output.shapes.iter().any(|s| matches!(&s.shape,
            egui::Shape::Text(t) if t.galley.text() == "Сравнить" && s.clip_rect.contains(t.pos + t.galley.size())
        )));
    }
    #[test]
    fn comparison_checkboxes_stay_in_place_and_allow_replacement_at_limit() {
        let ctx = egui::Context::default();
        let data = HistoryData {
            applications: (1..=5)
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
                .take(5)
                .collect();
            (positions, history.compare.clone())
        };
        frame(vec![]);
        let (positions, _) = frame(vec![]);
        assert_eq!(positions.len(), 5);
        for (index, expected) in [
            (0, vec![1]),
            (1, vec![1, 2]),
            (2, vec![1, 2, 3]),
            (3, vec![1, 2, 3, 4]),
            (4, vec![1, 2, 3, 4]),
            (1, vec![1, 3, 4]),
            (4, vec![1, 3, 4, 5]),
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
                    plot(ui, "CPU", &[], Metric::Cpu, &query, &mut zoom, 150.0);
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
        let (from, to) = zoom_window(0, 100_000);
        assert_eq!(to - from, 24 * 3600);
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
