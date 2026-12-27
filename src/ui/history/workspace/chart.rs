use super::*;
use egui::{Color32, Label};

fn scale_controls(ui: &mut Ui, m: Metric, draft: &mut ChartOptions) {
    let percent = matches!(m, Metric::Cpu | Metric::Gpu);
    if !percent {
        ui.strong("Единицы");
        ui.horizontal(|ui| {
            for (i, label) in ["Авто", "КиБ", "МиБ", "ГиБ"].iter().enumerate() {
                ui.selectable_value(&mut draft.unit, i as u8, *label);
            }
        });
    }
    ui.strong("Верхняя граница");
    ui.horizontal(|ui| {
        let fixed = draft.ceiling.is_some();
        if ui
            .selectable_label(!fixed && (draft.auto_scale || !percent), "Авто")
            .clicked()
        {
            draft.ceiling = None;
            draft.auto_scale = true;
        }
        if percent
            && ui
                .selectable_label(!fixed && !draft.auto_scale, "100 %")
                .clicked()
        {
            draft.ceiling = None;
            draft.auto_scale = false;
        }
        if ui.selectable_label(fixed, "Задать").clicked() && !fixed {
            draft.ceiling = Some(if percent { 100. } else { 1_073_741_824. });
        }
    });
    if let Some(limit) = &mut draft.ceiling {
        let (factor, suffix) = if percent {
            (1., " %".to_owned())
        } else {
            let unit = draft.unit as usize;
            let rate = if m == Metric::Ram || draft.volume {
                ""
            } else {
                "/с"
            };
            (
                1024f64.powi(unit as i32),
                format!(" {}{rate}", ["Б", "КиБ", "МиБ", "ГиБ"][unit]),
            )
        };
        let mut value = *limit / factor;
        let input = egui::DragValue::new(&mut value)
            .range(1. / factor..=1e18 / factor)
            .suffix(suffix);
        if ui.add(input).changed() {
            *limit = value * factor;
        }
        ui.weak("Значения выше границы обрезаются только на графике.");
    }
}

fn time_controls(ui: &mut Ui, draft: &mut ChartOptions, follow: &mut bool) {
    ui.strong("Шаг графика");
    ui.horizontal(|ui| {
        for (i, label) in ["30 с", "1 мин", "5 мин", "15 мин"].iter().enumerate() {
            ui.selectable_value(&mut draft.step, i as u8, *label);
        }
    });
    if draft.volume {
        ui.weak("Объём за шаг не сглаживается. При разрыве показаны отдельные измеренные части.");
    } else {
        ui.add(egui::Slider::new(&mut draft.smoothing, 1..=10).text("Точек в среднем"));
        ui.weak("1 — без сглаживания. Пики, таблица и CSV сохраняют исходные значения.");
    }
    ui.checkbox(follow, "Следовать за текущим временем");
}

impl HistoryUi {
    pub(super) fn chart(&mut self, ui: &mut Ui, data: &HistoryData, apps: &[&ApplicationSummary]) {
        let m = self.metric;
        let index = m.index();
        let system = apps.is_empty();
        self.hidden.retain(|id| apps.iter().any(|a| a.id == *id));
        if self.hidden.len() >= apps.len() {
            self.hidden.clear();
        }
        let options = &mut self.charts[index];
        let compact = ui.available_height() < 470.;
        ui.horizontal_wrapped(|ui| {
            ui.strong(m.label()).on_hover_text(m.help());
            ui.weak(format!("Шаг {} с", options.step_size()));
            if m.ranks().contains(&Ranking::Volume) {
                for (volume, label) in [(false, "Скорость"), (true, "Объём за шаг")]
                {
                    if ui
                        .selectable_value(&mut options.volume, volume, label)
                        .changed()
                    {
                        options.ceiling = None;
                        self.save_charts = true;
                    }
                }
            }
            if options.smoothing > 1 && !options.volume && options.peaks != 1 {
                ui.weak(format!("Сглаживание ×{}", options.smoothing));
            }
            if m.ranks().contains(&Ranking::Peak) && !options.volume {
                for (i, label) in ["Среднее", "Пик", "Оба"].iter().enumerate() {
                    if ui
                        .selectable_value(&mut options.peaks, i as u8, *label)
                        .changed()
                    {
                        self.save_charts = true;
                    }
                }
                if options.peaks == 2 {
                    ui.weak("Пунктир — пик");
                }
                let points = if system { data.systems.as_slice() } else { &[] };
                let visible = data
                    .series
                    .iter()
                    .filter(|s| !system && !self.hidden.contains(&s.application.id))
                    .flat_map(|s| &s.points);
                peak_button(
                    ui,
                    &self.query,
                    m,
                    points.iter().chain(visible),
                    &mut self.pending_zoom,
                    &mut self.feedback,
                );
            }
            if apps.len() > 1
                && ui
                    .button(if options.split {
                        "Объединить"
                    } else {
                        "Разделить"
                    })
                    .clicked()
            {
                options.split = !options.split;
                self.save_charts = true;
            }
        });
        let opts = *options;
        let mut sources = Vec::new();
        if system {
            sources.push((
                0,
                match m {
                    Metric::Read | Metric::Write => "Сумма измеренных приложений",
                    Metric::Gpu => "Максимум по GPU",
                    _ => "Весь компьютер",
                },
                &data.systems[..],
            ));
        } else {
            for a in apps {
                sources.push((
                    a.id,
                    a.name.as_str(),
                    data.series
                        .iter()
                        .find(|s| s.application.id == a.id)
                        .map_or(&[][..], |s| s.points.as_slice()),
                ));
            }
        }
        let mut cursor = None;
        let row = if compact { 28. } else { 40. };
        let height = (ui.available_height()
            - if opts.hide_legend {
                90.
            } else {
                row * (sources.len() + 1) as f32 + 105.
            })
        .clamp(131., 450.);
        let mut main = Vec::new();
        for metric in std::iter::once(m).chain(opts.extra.map(|i| Metric::ALL[i])) {
            let mut config = self.charts[metric.index()];
            if config.volume || !metric.ranks().contains(&Ranking::Peak) {
                config.peaks = 0;
            }
            if metric != m {
                ui.separator();
                ui.heading(if config.volume {
                    format!("{} · объём за {} с", metric.label(), config.step_size())
                } else {
                    metric.label().into()
                });
                if system {
                    match metric {
                        Metric::Read | Metric::Write => {
                            ui.weak("Сумма измеренных приложений");
                        }
                        Metric::Gpu => {
                            ui.weak("Максимум по GPU");
                        }
                        _ => {}
                    }
                }
            }
            let mut visible = Vec::new();
            for (i, &(id, name, points)) in sources.iter().enumerate() {
                let default = if sources.len() == 1 {
                    metric.color()
                } else {
                    APP_COLORS[i]
                };
                let color = opts.colors[i].map_or(default, |[r, g, b]| Color32::from_rgb(r, g, b));
                let line = ChartLine {
                    metric,
                    name,
                    points,
                    color,
                };
                if !self.hidden.contains(&id) {
                    visible.push(ChartLine {
                        metric,
                        name,
                        points,
                        color,
                    });
                }
                if metric == m {
                    main.push(line);
                }
            }
            if system && opts.overlay && metric == Metric::Cpu {
                if data.ram_total_bytes > 0 {
                    visible.push(ChartLine {
                        metric: Metric::RamPercent(data.ram_total_bytes),
                        name: "Память",
                        points: &data.systems,
                        color: Metric::Ram.color(),
                    });
                    ui.colored_label(Metric::Ram.color(), "Память, %");
                }
                if config.peaks == 0 && data.systems.iter().any(|p| p.gpu_avg.is_some()) {
                    visible.push(ChartLine {
                        metric: Metric::Gpu,
                        name: "GPU",
                        points: &data.systems,
                        color: Metric::Gpu.color(),
                    });
                    ui.colored_label(Metric::Gpu.color(), "GPU, %");
                }
            }
            if opts.split && apps.len() > 1 {
                for line in &visible {
                    ui.colored_label(line.color, line.name);
                    cursor = plot(
                        ui,
                        &config,
                        std::slice::from_ref(line),
                        metric,
                        &self.query,
                        &mut self.pending_zoom,
                        if compact { 121. } else { 175. },
                    )
                    .or(cursor);
                }
            } else {
                let h = if opts.extra.is_some() {
                    (height * 0.48).max(115.)
                } else {
                    height
                };
                cursor = plot(
                    ui,
                    &config,
                    &visible,
                    metric,
                    &self.query,
                    &mut self.pending_zoom,
                    h,
                )
                .or(cursor);
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.small(
                "Выделение или колесо — масштаб · Правая кнопка — сдвиг · Разрыв — нет измерений",
            );
            if !self.hidden.is_empty() && ui.button("Показать все").clicked() {
                self.hidden.clear();
            }
        });
        if !opts.hide_legend {
            ui.separator();
            let total = m.total(data);
            let show_volume = m.ranks().contains(&Ranking::Volume);
            let visible_before = self.hidden.clone();
            let mut legend =
                |name: &str, color, values: [String; 5], id: Option<i64>, path: &str| {
                    ui.horizontal(|ui| {
                        let w = ui.available_width();
                        ui.spacing_mut().item_spacing.x = 0.;
                        let can_hide = id.is_some() && apps.len() > 1;
                        let response = ui
                            .add_sized(
                                [w * 0.30 - if can_hide { 76. } else { 0. }, row],
                                Label::new(RichText::new(name).color(color))
                                    .truncate()
                                    .halign(Align::Min)
                                    .sense(if can_hide {
                                        egui::Sense::click()
                                    } else {
                                        egui::Sense::hover()
                                    }),
                            )
                            .on_hover_text(format!("{name}\n{path}"));
                        if let Some(id) = id.filter(|_| can_hide) {
                            if response
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                if self.hidden.contains(&id) {
                                    self.hidden.retain(|x| *x != id);
                                } else if self.hidden.len() + 1 < apps.len() {
                                    self.hidden.push(id);
                                } else {
                                    self.hidden.clear();
                                }
                            }
                            if ui
                                .add_sized([76., row], Button::new("Только").frame(false))
                                .clicked()
                            {
                                self.hidden =
                                    apps.iter().map(|a| a.id).filter(|x| *x != id).collect();
                            }
                        }
                        for v in values {
                            ui.add_sized(
                                [w * 0.14, row],
                                Label::new(RichText::new(&v).color(color))
                                    .truncate()
                                    .halign(Align::Max),
                            )
                            .on_hover_text(v);
                        }
                    });
                };
            legend(
                "Источник",
                MUTED,
                [
                    cursor.map_or_else(|| "Курсор · 30 с".into(), |t| time(t, "%H:%M:%S")),
                    "Среднее".into(),
                    "Пик".into(),
                    if show_volume {
                        "Объём"
                    } else if system || m == Metric::Gpu {
                        "Покрытие"
                    } else {
                        "Вклад"
                    }
                    .into(),
                    "Измерено".into(),
                ],
                None,
                "",
            );
            for (i, line) in main.iter().enumerate() {
                let (avg, peak, secs) = statistics(line);
                let current = cursor
                    .and_then(|t| hovered_point(line.points, t))
                    .and_then(|p| {
                        if opts.volume {
                            m.value(p)
                                .filter(|_| m.observed(p) > 0.)
                                .map(|v| v * m.observed(p))
                        } else if opts.peaks == 1 {
                            m.peak(p)
                        } else {
                            m.value(p)
                        }
                    });
                let format = |v: Option<f64>| v.map_or_else(|| "—".into(), |x| opts.format(m, x));
                let app = apps.get(i);
                let summary = if show_volume {
                    optional_bytes(avg.map(|v| v * secs))
                } else if system || m == Metric::Gpu {
                    format!("{:.1}%", coverage(secs, self.query.to - self.query.from))
                } else {
                    pct(app.and_then(|a| m.score(a, Ranking::Contribution, total)))
                };
                let hidden = visible_before.contains(&sources[i].0);
                legend(
                    line.name,
                    if hidden { MUTED } else { line.color },
                    [
                        current.map_or_else(|| "—".into(), |v| opts.axis_label(m, v)),
                        format(avg),
                        format(peak),
                        summary,
                        if secs > 0. {
                            duration(secs)
                        } else {
                            "—".into()
                        },
                    ],
                    app.map(|a| a.id),
                    app.map_or(m.help(), |a| &a.executable),
                );
            }
        }
        if let Some((mut page, mut draft, mut follow, mut hidden)) = self.draft.take() {
            let mut save = false;
            let id = egui::Id::unique("chart-options");
            let area =
                egui::Modal::default_area(id).anchor(egui::Align2::RIGHT_CENTER, vec2(-6., 0.));
            let modal = egui::Modal::new(id).frame(ui::card()).area(area);
            let dialog = modal.show(ui.ctx(), |ui| {
                ui.set_width(435.);
                ui.horizontal(|ui| {
                    ui.heading("Настроить график");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("×").clicked() {
                            ui.close();
                        }
                    });
                });
                ui.horizontal(|ui| {
                    for (i, label) in ["Ряды", "Шкала", "Время", "Вид"].iter().enumerate()
                    {
                        ui.selectable_value(&mut page, i, *label);
                    }
                });
                ui.separator();
                let height = (ui.ctx().content_rect().height() - 195.).max(160.);
                let scroll = ScrollArea::vertical()
                    .id_salt(page)
                    .max_height(height)
                    .auto_shrink([false, false]);
                scroll.show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 14.;
                    match page {
                        0 => {
                            if system && m == Metric::Cpu {
                                ui.checkbox(
                                    &mut draft.overlay,
                                    "Поверх CPU: память и GPU (если доступны)",
                                );
                            }
                            if apps.len() > 1 {
                                ui.checkbox(
                                    &mut draft.split,
                                    "Отдельный график для каждого приложения",
                                );
                                for a in apps {
                                    let mut visible = !hidden.contains(&a.id);
                                    let enabled = !visible || hidden.len() + 1 < apps.len();
                                    let check = egui::Checkbox::new(&mut visible, &a.name);
                                    if ui
                                        .add_enabled(enabled, check)
                                        .on_hover_text(&a.executable)
                                        .changed()
                                    {
                                        if visible {
                                            hidden.retain(|id| *id != a.id);
                                        } else {
                                            hidden.push(a.id);
                                        }
                                    }
                                }
                            }
                            ui.strong("Дополнительная панель");
                            ui.horizontal_wrapped(|ui| {
                                ui.selectable_value(&mut draft.extra, None, "Нет");
                                for other in Metric::ALL {
                                    if other != m {
                                        ui.selectable_value(
                                            &mut draft.extra,
                                            Some(other.index()),
                                            other.label(),
                                        );
                                    }
                                }
                            });
                            ui.checkbox(&mut draft.nearest, "Подсказка только для ближайшего ряда");
                        }
                        1 => scale_controls(ui, m, &mut draft),
                        2 => time_controls(ui, &mut draft, &mut follow),
                        _ => {
                            ui.checkbox(&mut draft.fill, "Заливка под линией");
                            ui.checkbox(&mut draft.hide_cursor, "Скрыть перекрестие");
                            ui.checkbox(&mut draft.hide_legend, "Скрыть легенду");
                            for (i, line) in main.iter().enumerate() {
                                ui.horizontal(|ui| {
                                    let mut rgb = draft.colors[i].unwrap_or_else(|| {
                                        let default = if main.len() == 1 {
                                            m.color()
                                        } else {
                                            APP_COLORS[i]
                                        };
                                        default.to_array()[..3].try_into().unwrap()
                                    });
                                    if ui.color_edit_button_srgb(&mut rgb).changed() {
                                        draft.colors[i] = Some(rgb);
                                    }
                                    ui.label(line.name);
                                });
                            }
                        }
                    }
                });
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("Сбросить").clicked() {
                        draft = ChartOptions::default();
                        hidden.clear();
                    }
                    if ui::choice(ui, true, "Сохранить для этого вида").clicked()
                    {
                        save = true;
                    }
                });
            });
            self.draft = if save {
                self.charts[index] = draft;
                self.hidden = hidden;
                self.end = (!follow).then_some(self.query.to);
                self.save_charts = true;
                None
            } else if dialog.should_close() {
                None
            } else {
                Some((page, draft, follow, hidden))
            };
        }
    }
}
