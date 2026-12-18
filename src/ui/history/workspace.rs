//! Full-page history and comparison charts.
use super::*;
use crate::ui::{self, COLORS, LINE};
use egui::{Align, Button, Layout, RichText, ScrollArea, Ui, vec2};

mod picker;
pub(super) use picker::Picker;
fn pct(value: Option<f64>) -> String {
    ui::format_pct(value.map(|v| v as f32))
}

fn share(app: &ApplicationSummary, total: f64) -> Option<f64> {
    app.cpu_seconds
        .map(|v| if total > 0. { v / total * 100. } else { 0. })
}

impl HistoryUi {
    pub(super) fn toolbar(&mut self, ui: &mut Ui, comparing: bool) {
        const PERIODS: [(i64, &str); 8] = [
            (300, "5 минут"),
            (900, "15 минут"),
            (1800, "30 минут"),
            (3600, "1 час"),
            (21600, "6 часов"),
            (43200, "12 часов"),
            (86400, "Сутки"),
            (604800, "Неделя"),
        ];
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().interact_size.y = 34.;
            let title = match (comparing, self.show_chart[usize::from(comparing)]) {
                (true, true) => "Сравнение приложений",
                (true, false) => "Сравнение",
                (false, false) => "История",
                (false, true) => match self.selected {
                    None => "Весь компьютер",
                    Some(id) => self
                        .displayed
                        .as_ref()
                        .and_then(|v| v.data.applications.iter().find(|a| a.id == id))
                        .map_or("Приложение", |a| &a.name),
                },
            };
            let width = ui.available_width() - 334.;
            ui.allocate_ui_with_layout(
                vec2(width, 42.),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_min_width(width);
                    ui.add(egui::Label::new(RichText::new(title).size(29.).strong()).truncate())
                        .on_hover_text(title);
                },
            );
            if ui.button("‹").on_hover_text("Предыдущий период").clicked() {
                self.end =
                    Some(self.end.unwrap_or_else(|| chrono::Utc::now().timestamp()) - self.seconds);
            }
            egui::ComboBox::from_id_salt("history-period")
                .width(138.)
                .selected_text(
                    PERIODS
                        .iter()
                        .find(|(s, _)| *s == self.seconds)
                        .map_or_else(
                            || duration(self.seconds as f64),
                            |(_, label)| label.to_string(),
                        ),
                )
                .show_ui(ui, |ui| {
                    for (seconds, label) in PERIODS {
                        ui.selectable_value(&mut self.seconds, seconds, label);
                    }
                    ui.separator();
                    if ui.button("Сбросить: последние 15 минут").clicked() {
                        self.end = None;
                        self.seconds = 900;
                        ui.close();
                    }
                });
            if ui
                .add_enabled(self.end.is_some(), Button::new("›"))
                .on_hover_text("Следующий период")
                .clicked()
                && let Some(end) = self.end
            {
                let next = end + self.seconds;
                self.end = (next < chrono::Utc::now().timestamp()).then_some(next);
            }
            if ui.selectable_label(self.end.is_none(), "Сейчас").clicked() {
                self.end = None;
            }
        });
    }

    pub(super) fn series_ready(&self, mode: HistoryMode) -> bool {
        match mode {
            HistoryMode::Applications => {
                self.query.application_ids.iter().copied().eq(self.selected)
            }
            HistoryMode::Compare => self.query.application_ids == self.compare,
        }
    }

    pub(super) fn workspace(&mut self, ui: &mut Ui, data: &HistoryData, mode: HistoryMode) {
        let comparing = mode == HistoryMode::Compare;
        let total = data.applications.iter().filter_map(|a| a.cpu_seconds).sum();
        if comparing {
            let count = self.compare.len();
            self.compare
                .retain(|id| data.applications.iter().any(|app| app.id == *id));
            if count != self.compare.len() {
                self.feedback =
                    Some("Приложения без данных за период исключены из сравнения.".into());
                self.invalidate();
                ui.ctx().request_repaint();
            }
        }
        let index = usize::from(comparing);
        if comparing && self.compare.len() < 2 {
            self.show_chart[index] = false;
        }
        if !self.show_chart[index] {
            self.picker(ui, data, comparing, total);
            return;
        }
        ScrollArea::new([self.details, true])
            .id_salt(("inspector", comparing, self.selected, self.details))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui::card().show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    self.inspector(ui, data, mode, total);
                });
            });
    }

    fn inspector(&mut self, ui: &mut Ui, data: &HistoryData, mode: HistoryMode, total: f64) {
        let comparing = mode == HistoryMode::Compare;
        let ids = if comparing {
            self.compare.as_slice()
        } else {
            self.selected.as_slice()
        };
        let apps: Vec<_> = ids
            .iter()
            .filter_map(|id| data.applications.iter().find(|a| a.id == *id))
            .collect();
        let system = !comparing && self.selected.is_none();
        if !system && apps.is_empty() {
            ui.heading("Нет данных за период");
            ui.weak("Выберите другое приложение или период.");
            return;
        }
        let compact = ui.available_height() < 480.;
        ui.horizontal(|ui| {
            if self.details {
                ui.heading("Подробности");
            } else {
                ui.spacing_mut().item_spacing.x = 24.;
                for (metric, label) in [
                    (Metric::Cpu, if system { "Загрузка" } else { "CPU" }),
                    (Metric::Ram, "Память"),
                    (Metric::Gpu, "GPU"),
                    (Metric::Download, "Приём"),
                    (Metric::Upload, "Отдача"),
                ] {
                    let active = self.metric == metric;
                    let tab = ui.add(
                        Button::new(RichText::new(label).size(16.).color(if active {
                            ACCENT
                        } else {
                            MUTED
                        }))
                        .frame(false),
                    );
                    if active {
                        ui.painter()
                            .hline(tab.rect.x_range(), tab.rect.bottom(), (2., ACCENT));
                    }
                    if tab.clicked() {
                        self.metric = metric;
                    }
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .button(if self.details {
                        "К графику"
                    } else {
                        "Подробности"
                    })
                    .clicked()
                {
                    self.details = !self.details;
                }
                if !self.details && ui.available_width() > 170. {
                    ui.weak("Среднее за 30 секунд");
                }
            });
        });
        if self.details {
            if system {
                ui.weak(format!(
                    "Установлено памяти: {}",
                    format_bytes(data.ram_total_bytes)
                ));
                if data.devices.is_empty() {
                    ui.label("Нет дополнительных измерений устройств.");
                }
                for device in &data.devices {
                    ui.strong(&device.name).on_hover_text(&device.id);
                    extra_metrics(ui, ("device-extra", &device.id), &device.metrics);
                }
            }
            for app in apps {
                if comparing {
                    ui.heading(&app.name);
                }
                app_details(ui, app, total, self.query.to - self.query.from);
            }
            return;
        }
        let mut lines = Vec::new();
        if system {
            lines.push(ChartLine {
                metric: self.metric,
                name: "Компьютер",
                points: &data.systems,
                color: ACCENT,
            });
            if self.metric == Metric::Cpu {
                lines[0].name = "CPU";
                if data.systems.iter().any(|p| p.gpu_avg.is_some()) {
                    lines.push(ChartLine {
                        metric: Metric::Gpu,
                        name: "GPU",
                        points: &data.systems,
                        color: GPU,
                    });
                }
                if data.ram_total_bytes > 0 {
                    lines.push(ChartLine {
                        metric: Metric::RamPercent(data.ram_total_bytes),
                        name: "Память",
                        points: &data.systems,
                        color: COLORS[2],
                    });
                }
            }
        } else {
            for (i, app) in apps.iter().enumerate() {
                let points = data
                    .series
                    .iter()
                    .find(|s| s.application.id == app.id)
                    .map_or(&[][..], |s| s.points.as_slice());
                lines.push(ChartLine {
                    metric: self.metric,
                    name: &app.name,
                    points,
                    color: APP_COLORS[i],
                });
            }
        }
        if !self.series_ready(mode) {
            ui.spinner();
            ui.label("Обновляем график…");
            return;
        }
        comparison_chart(
            ui,
            &lines,
            self.metric,
            &self.query,
            &mut self.pending_zoom,
            compact,
        );
    }
}

fn comparison_chart(
    ui: &mut Ui,
    lines: &[ChartLine<'_>],
    metric: Metric,
    query: &HistoryQuery,
    zoom: &mut Option<(i64, i64)>,
    compact: bool,
) {
    ui.separator();
    let row = if compact { 27. } else { 42. };
    let h = (ui.available_height() - row * (lines.len() + 1) as f32 - 85.).clamp(105., 510.);
    let cursor = plot(ui, "", lines, metric, query, zoom, h);
    ui.separator();
    ui.spacing_mut().item_spacing.y = 0.;
    let mut legend = |name: &str, color, values: [String; 4]| {
        ui.horizontal(|ui| {
            let width = ui.available_width();
            ui.spacing_mut().item_spacing.x = 0.;
            ui.add_sized(
                [width * 0.32, row],
                egui::Label::new(RichText::new(name).color(color))
                    .truncate()
                    .halign(Align::Min),
            )
            .on_hover_text(name);
            for value in values {
                ui.add_sized(
                    [width * 0.17, row],
                    egui::Label::new(RichText::new(value).color(color))
                        .halign(Align::Max)
                        .truncate(),
                );
            }
        });
    };
    legend(
        "Источник",
        MUTED,
        [
            cursor.map_or_else(|| "Под курсором".into(), |t| time(t, "%H:%M:%S")),
            "В среднем".into(),
            "Пик".into(),
            "Покрытие".into(),
        ],
    );
    for line in lines {
        let m = line.metric;
        let (avg, peak, secs) = statistics(line);
        let current = cursor
            .and_then(|t| hovered_point(line.points, t))
            .and_then(|p| m.value(p));
        let format = |val: Option<f64>| val.map_or_else(|| "—".into(), |v| m.format(v));
        legend(
            line.name,
            line.color,
            [
                format(current),
                format(avg),
                format(peak),
                format!("{:.1}%", coverage(secs, query.to - query.from)),
            ],
        );
    }
    ui.add_space(8.);
    ui.weak("Выделите участок графика, чтобы приблизить период. Пропуски означают отсутствие измерений.");
}

// A peak is never inferred from bucket averages. GPU and network have no peak channel.
fn statistics(line: &ChartLine<'_>) -> (Option<f64>, Option<f64>, f64) {
    let m = line.metric;
    let (mut sum, mut secs) = (0., 0.);
    let mut peak: Option<f64> = None;
    for p in line.points {
        let observed = m.observed(p);
        let Some(value) = m.value(p).filter(|v| v.is_finite() && observed > 0.) else {
            continue;
        };
        sum += observed * value;
        secs += observed;
        let sample = match m {
            Metric::Cpu => p.cpu_peak,
            Metric::Ram => p.ram_peak.map(|v| v as f64),
            Metric::RamPercent(total) => p.ram_peak.map(|v| v as f64 * 100. / total as f64),
            _ => None,
        };
        if let Some(v) = sample {
            peak = Some(peak.map_or(v, |old| old.max(v)));
        }
    }
    ((secs > 0.).then(|| sum / secs), peak, secs)
}

#[test]
fn chart_statistics_use_only_observed_seconds_and_true_peaks() {
    let points = [
        HistoryPoint {
            cpu_avg: Some(20.),
            cpu_peak: Some(80.),
            cpu_observed_secs: 30.,
            ..Default::default()
        },
        HistoryPoint {
            cpu_avg: Some(60.),
            cpu_peak: Some(65.),
            cpu_observed_secs: 10.,
            ..Default::default()
        },
        HistoryPoint {
            cpu_avg: Some(100.),
            ..Default::default()
        },
    ];
    let mut line = ChartLine {
        metric: Metric::Cpu,
        name: "example",
        points: &points,
        color: ACCENT,
    };
    assert_eq!(statistics(&line), (Some(30.), Some(80.), 40.));
    line.metric = Metric::Gpu;
    assert_eq!(statistics(&line), (None, None, 0.));
}

fn app_details(ui: &mut Ui, app: &ApplicationSummary, total: f64, seconds: i64) {
    if app.executable.is_empty() {
        ui.weak("Путь недоступен; приложение определено по имени.");
    } else {
        ui.horizontal(|ui| {
            ui.add_sized(
                [ui.available_width() - 155., 28.],
                egui::Label::new(&app.executable).truncate(),
            )
            .on_hover_text(&app.executable);
            if ui.button("Копировать путь").clicked() {
                ui.ctx().copy_text(app.executable.clone());
            }
        });
    }
    ui.weak(format!(
        "Активность: {} ({:.1}%)   ·   Последний замер: {}",
        duration(app.observed_secs),
        coverage(app.observed_secs, seconds),
        time(app.last_seen, "%d.%m %H:%M:%S")
    ));
    ui.separator();
    for (label, value) in [
        (
            "CPU · среднее / пик",
            format!("{} / {}", pct(app.cpu_avg), pct(app.cpu_peak)),
        ),
        ("Доля CPU всех приложений", pct(share(app, total))),
        (
            "Память · среднее / пик",
            format!(
                "{} / {}",
                optional_bytes(app.ram_avg),
                ui::format_optional_bytes(app.ram_peak)
            ),
        ),
        ("GPU · среднее", pct(app.gpu_avg)),
        (
            "Получено / отправлено",
            format!(
                "{} / {}",
                optional_bytes(app.downloaded_bytes),
                optional_bytes(app.uploaded_bytes)
            ),
        ),
    ] {
        ui.horizontal(|ui| {
            ui.weak(label);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(value);
            });
        });
    }
    ui.small(format!(
        "Время измерений: CPU {} · RAM {} · GPU {} · Сеть {}",
        duration(app.cpu_observed_secs),
        duration(app.ram_observed_secs),
        duration(app.gpu_observed_secs),
        duration(app.network_observed_secs)
    ));
    if !app.metrics.is_empty() {
        extra_metrics(ui, ("app-extra", app.id), &app.metrics);
    }
    ui.separator();
}
