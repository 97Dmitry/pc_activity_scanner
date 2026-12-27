//! Full-page history and comparison charts.
use super::*;
use crate::ui::{self, LINE};
use egui::{Align, Button, Layout, RichText, ScrollArea, Ui, vec2};

mod chart;
mod picker;
mod summary;
pub(super) use picker::Picker;
fn pct(value: Option<f64>) -> String {
    ui::format_pct(value.map(|v| v as f32))
}

fn share(app: &ApplicationSummary, total: f64) -> Option<f64> {
    app.cpu_seconds
        .filter(|_| total > 0.)
        .map(|v| v / total * 100.)
}

fn tab(ui: &mut Ui, label: &str, active: bool) -> bool {
    let response = ui.add(
        Button::new(
            RichText::new(label)
                .size(15.)
                .color(if active { ACCENT } else { MUTED }),
        )
        .frame(false),
    );
    if active {
        ui.painter().hline(
            response.rect.x_range(),
            response.rect.bottom(),
            (2., ACCENT),
        );
    }
    response.clicked()
}

const LOCAL_TIME: &str = "%d.%m.%Y %H:%M:%S";

fn parse_range(fields: &[String; 2], now: i64) -> Result<(i64, i64), &'static str> {
    let parse = |s: &str| {
        chrono::NaiveDateTime::parse_from_str(s.trim(), LOCAL_TIME)
            .or_else(|_| chrono::NaiveDateTime::parse_from_str(s.trim(), "%d.%m.%Y %H:%M"))
            .ok()?
            .and_local_timezone(Local)
            .single()
            .map(|dt| dt.timestamp())
    };
    let (Some(from), Some(to)) = (parse(&fields[0]), parse(&fields[1])) else {
        return Err("Проверьте формат и однозначность местного времени.");
    };
    if from.rem_euclid(30) != 0 || to.rem_euclid(30) != 0 {
        return Err("Секунды должны быть 00 или 30.");
    }
    if !(60..=604800).contains(&(to - from)) {
        return Err("Выберите от одной минуты до семи суток.");
    }
    if to > now {
        return Err("Конец периода не может быть в будущем.");
    }
    Ok((from, to))
}

impl HistoryUi {
    fn edit_range(&mut self, ctx: &egui::Context) {
        let Some(mut fields) = self.range_edit.take() else {
            return;
        };
        let dialog = egui::Modal::new(egui::Id::unique("local-history-range"))
            .frame(ui::card())
            .show(ctx, |ui| {
                ui.set_width(370.);
                ui.heading("Свой период");
                ui.weak("Местное время · ДД.ММ.ГГГГ ЧЧ:ММ:СС");
                for (name, field) in ["Начало", "Конец"].into_iter().zip(&mut fields) {
                    ui.horizontal(|ui| {
                        ui.add_sized([85., 30.], egui::Label::new(name).halign(Align::Min));
                        ui.text_edit_singleline(field);
                    });
                }
                let result = parse_range(&fields, chrono::Utc::now().timestamp());
                if let Err(reason) = result {
                    ui.colored_label(AMBER, reason);
                }
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(result.is_ok(), Button::new("Применить"))
                        .clicked()
                        && let Ok((from, to)) = result
                    {
                        self.remember_window();
                        self.end = Some(to);
                        self.seconds = to - from;
                        ui.close();
                    }
                    if ui.button("Отмена").clicked() {
                        ui.close();
                    }
                });
            });
        if !dialog.should_close() {
            self.range_edit = Some(fields);
        }
    }

    pub(super) fn toolbar(&mut self, ui: &mut Ui, comparing: bool) {
        let index = usize::from(comparing);
        if !self.manual[index] || (comparing && self.show_chart[1] && !self.detailed_comparison) {
            let custom = self.manual[index];
            ui.horizontal(|ui| {
                ui.spacing_mut().interact_size.y = 35.;
                ui.label(
                    RichText::new(if comparing {
                        "Сравнение"
                    } else {
                        "История"
                    })
                    .strong()
                    .size(if ui.available_width() < 940. {
                        24.
                    } else {
                        29.
                    }),
                );
                self.period_menu(ui);
                if comparing && !custom {
                    resource_menu(ui, &mut self.auto_metric);
                }
                if self.end.is_some() && ui.button("Сейчас").clicked() {
                    self.end = None;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if custom {
                        if ui.button("Автоподбор").clicked() {
                            self.manual[1] = false;
                            self.show_chart[1] = false;
                        }
                        if ui.button("Изменить список").clicked() {
                            self.show_chart[1] = false;
                        }
                        if ui.button("Графики").clicked() {
                            self.detailed_comparison = true;
                        }
                    } else {
                        if !comparing {
                            if !self.undo.is_empty() && ui.button("Вернуть период").clicked()
                            {
                                (self.seconds, self.end) = self.undo.pop().unwrap();
                            }
                            if ui.button("Выбрать интервал").clicked() {
                                self.open_range();
                            }
                        }
                        if ui
                            .button(if comparing {
                                "Выбрать приложения"
                            } else {
                                "Разбор по ресурсам"
                            })
                            .clicked()
                        {
                            self.manual[index] = true;
                        }
                    }
                });
            });
            self.edit_range(ui.ctx());
            return;
        }
        self.analysis_toolbar(ui, comparing);
    }

    fn open_range(&mut self) {
        let (from, to) = bucket_window(
            self.end.unwrap_or_else(|| chrono::Utc::now().timestamp()),
            self.seconds,
        );
        self.range_edit = Some([time(from, LOCAL_TIME), time(to, LOCAL_TIME)]);
    }

    fn analysis_toolbar(&mut self, ui: &mut Ui, comparing: bool) {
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
            let width = ui.available_width() - 345. - if self.undo.is_empty() { 0. } else { 100. };
            ui.allocate_ui_with_layout(
                vec2(width, 42.),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_min_width(width);
                    ui.add(egui::Label::new(RichText::new(title).size(29.).strong()).truncate())
                        .on_hover_text(title);
                },
            );
            if !self.undo.is_empty()
                && ui
                    .button("Отменить")
                    .on_hover_text("Вернуть предыдущий интервал")
                    .clicked()
                && let Some((seconds, end)) = self.undo.pop()
            {
                self.seconds = seconds;
                self.end = end;
            }
            if ui.button("‹").on_hover_text("Предыдущий период").clicked() {
                self.end =
                    Some(self.end.unwrap_or_else(|| chrono::Utc::now().timestamp()) - self.seconds);
            }
            self.period_menu(ui);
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
        self.edit_range(ui.ctx());
    }

    fn period_menu(&mut self, ui: &mut Ui) {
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
        egui::ComboBox::from_id_salt("history-period")
            .width(138.)
            .height(410.)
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
                if !self.undo.is_empty()
                    && ui.button("Вернуть период").clicked()
                    && let Some(previous) = self.undo.pop()
                {
                    (self.seconds, self.end) = previous;
                    ui.close();
                }
                if ui.button("Свой период…").clicked() {
                    self.open_range();
                    ui.close();
                }
                if ui.button("Сбросить: последний час").clicked() {
                    self.end = None;
                    self.seconds = 3600;
                    self.undo.clear();
                    ui.close();
                }
            });
    }

    pub(super) fn series_ready(&self, mode: HistoryMode) -> bool {
        match mode {
            HistoryMode::Applications => {
                self.query.leaders_by.is_none()
                    && self.query.application_ids.iter().copied().eq(self.selected)
            }
            HistoryMode::Compare if !self.manual[1] => {
                self.query.leaders_by == Some(self.auto_metric)
            }
            HistoryMode::Compare => {
                self.query.leaders_by.is_none() && self.query.application_ids == self.compare
            }
        }
    }

    pub(super) fn workspace(&mut self, ui: &mut Ui, data: &HistoryData, mode: HistoryMode) {
        let comparing = mode == HistoryMode::Compare;
        let index = usize::from(comparing);
        if comparing && self.compare.len() < 2 {
            self.show_chart[index] = false;
        }
        if !self.show_chart[index] {
            self.picker(ui, data, comparing);
            if comparing {
                self.compare_labels.retain(|a| self.compare.contains(&a.id));
                for &id in &self.compare {
                    if !self.compare_labels.iter().any(|a| a.id == id)
                        && let Some(a) = data.applications.iter().find(|a| a.id == id)
                    {
                        self.compare_labels.push(ApplicationSummary {
                            id,
                            name: a.name.clone(),
                            executable: a.executable.clone(),
                            ..Default::default()
                        });
                    }
                }
            }
            return;
        }
        ScrollArea::new([self.details, true])
            .id_salt(("inspector", comparing, self.selected, self.details))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui::card().show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    self.inspector(ui, data, mode);
                });
            });
    }

    fn inspector(&mut self, ui: &mut Ui, data: &HistoryData, mode: HistoryMode) {
        let comparing = mode == HistoryMode::Compare;
        let ids = if comparing {
            self.compare.as_slice()
        } else {
            self.selected.as_slice()
        };
        let missing: Vec<_> = self
            .compare_labels
            .iter()
            .filter(|label| comparing && !data.applications.iter().any(|a| a.id == label.id))
            .cloned()
            .collect();
        let apps: Vec<_> = ids
            .iter()
            .filter_map(|id| {
                data.applications
                    .iter()
                    .chain(&missing)
                    .find(|a| a.id == *id)
            })
            .collect();
        let system = !comparing && self.selected.is_none();
        if !system && apps.is_empty() {
            ui.heading("Нет данных за период");
            ui.weak("Выберите другое приложение или период.");
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = if ui.available_width() > 960. {
                18.
            } else {
                10.
            };
            if self.details {
                ui.heading("Подробности");
            } else {
                for metric in Metric::ALL {
                    if tab(ui, metric.label(), self.metric == metric) {
                        self.metric = metric;
                    }
                }
                if ui.button("Настроить график").clicked() {
                    self.draft = Some((
                        0,
                        self.charts[self.metric.index()],
                        self.end.is_none(),
                        self.hidden.clone(),
                    ));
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
            let total = Metric::Cpu.total(data);
            for app in apps {
                if comparing {
                    ui.heading(&app.name);
                }
                app_details(ui, app, total, self.query.to - self.query.from);
            }
            return;
        }
        if !self.series_ready(mode) {
            ui.spinner();
            ui.label("Обновляем график…");
            return;
        }
        self.chart(ui, data, &apps);
    }
}

fn resource_menu(ui: &mut Ui, metric: &mut Metric) {
    egui::ComboBox::from_id_salt("comparison-resource")
        .width(112.)
        .height(340.)
        .selected_text(metric.label())
        .show_ui(ui, |ui| {
            for choice in Metric::ALL {
                ui.selectable_value(metric, choice, choice.label())
                    .on_hover_text(choice.help());
            }
        });
}

// The database stores the bucket containing the peak, never its exact second.
fn peak_window<'a>(
    query: &HistoryQuery,
    metric: Metric,
    points: impl Iterator<Item = &'a HistoryPoint>,
) -> Option<(i64, i64)> {
    let span = query.to - query.from;
    if span <= 60 {
        return None;
    }
    let (at, _) = points
        .filter(|p| (query.from..query.to).contains(&p.timestamp) && metric.observed(p) > 0.)
        .filter_map(|p| Some((p.timestamp, metric.peak(p).filter(|v| v.is_finite())?)))
        .max_by(|(a, x), (b, y)| x.total_cmp(y).then_with(|| b.cmp(a)))?;
    let length = if span > 120 { 120 } else { 60 };
    let from = (at - length / 2).clamp(query.from, query.to - length);
    Some((from, from + length))
}

fn peak_button<'a>(
    ui: &mut Ui,
    query: &HistoryQuery,
    metric: Metric,
    points: impl Iterator<Item = &'a HistoryPoint>,
    zoom: &mut Option<(i64, i64)>,
    feedback: &mut Option<String>,
) {
    if query.to - query.from > 60 && metric.ranks().contains(&Ranking::Peak)
        && ui.button("К пику")
            .on_hover_text("Приблизить 30-секундный интервал с наибольшим измеренным пиком видимых рядов. При равенстве — первый.")
            .clicked()
    {
        // Only scan the raw, unrounded series on a click, independently of plot reduction.
        if let Some(range) = peak_window(query, metric, points) {
            *zoom = Some(range);
        } else {
            *feedback = Some(format!("{}: за этот период нет измерений пика.", metric.label()));
        }
    }
}

#[test]
fn peak_zoom_uses_measured_peaks_and_stays_inside_the_displayed_window() {
    let mut query = HistoryQuery {
        from: 30,
        to: 330,
        ..Default::default()
    };
    let cpu = |timestamp, peak, seconds| HistoryPoint {
        timestamp,
        cpu_peak: Some(peak),
        cpu_observed_secs: seconds,
        gpu_avg: Some(92.),
        gpu_observed_secs: 30.,
        ..Default::default()
    };
    let points = [
        cpu(0, 100., 30.),
        cpu(30, 5., 30.),
        cpu(60, 92., 0.),
        cpu(150, 33., 1.),
        cpu(180, f64::NAN, 30.),
        cpu(240, 33., 30.),
        cpu(300, 2., 30.),
    ];
    assert_eq!(
        peak_window(&query, Metric::Cpu, points.iter().rev()),
        Some((90, 210))
    );
    assert_eq!(
        peak_window(&query, Metric::Cpu, points[..3].iter()),
        Some((30, 150))
    );
    assert_eq!(
        peak_window(&query, Metric::Cpu, points[6..].iter()),
        Some((210, 330))
    );
    assert_eq!(peak_window(&query, Metric::Gpu, points.iter()), None);
    assert_eq!(peak_window(&query, Metric::Download, points.iter()), None);
    query.to = 120;
    assert_eq!(
        peak_window(&query, Metric::Cpu, points.iter()),
        Some((30, 90))
    );
    query.to = 90;
    assert_eq!(peak_window(&query, Metric::Cpu, points.iter()), None);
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
        let sample = m.peak(p).filter(|v| v.is_finite());
        if let Some(v) = sample {
            peak = Some(peak.map_or(v, |old| old.max(v)));
        }
    }
    ((secs > 0.).then(|| sum / secs), peak, secs)
}

#[test]
fn local_range_requires_completed_aligned_intervals() {
    let now = 1_750_000_020;
    let range = |start, end| parse_range(&[time(start, LOCAL_TIME), time(end, LOCAL_TIME)], now);
    assert_eq!(range(now - 90, now), Ok((now - 90, now)));
    assert!(range(now - 30, now).is_err());
    assert!(range(now - 91, now).is_err());
    assert!(range(now - 90, now + 30).is_err());
    assert!(range(now - 604830, now).is_err());
}
#[test]
fn zero_measured_cpu_has_no_share() {
    assert_eq!(
        share(
            &ApplicationSummary {
                cpu_seconds: Some(0.),
                ..Default::default()
            },
            0.
        ),
        None
    );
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
    if app.observed_secs <= 0. {
        ui.weak("Нет измерений за выбранный период");
        return;
    }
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
