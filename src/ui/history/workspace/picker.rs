use super::*;
use crate::ui::TEXT;
use egui::{Align2, Color32, FontId, Rect, Sense};

#[derive(Default)]
pub(in crate::ui::history) struct Picker {
    search: String,
    metric: Metric,
    ranking: Ranking,
    ascending: bool,
}

impl Picker {
    pub(in crate::ui::history) fn new(metric: Metric) -> Self {
        Self {
            metric,
            ranking: metric.ranks()[0],
            ..Default::default()
        }
    }
    fn controls(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = if ui.available_width() > 960. {
                20.
            } else {
                12.
            };
            for (m, label) in [
                (Metric::Cpu, "CPU"),
                (Metric::Ram, "Память"),
                (Metric::Traffic, "Трафик"),
                (Metric::Gpu, "GPU"),
                (Metric::Read, "I/O"),
            ] {
                let active = match m {
                    Metric::Traffic => matches!(
                        self.metric,
                        Metric::Traffic | Metric::Download | Metric::Upload
                    ),
                    Metric::Read => matches!(self.metric, Metric::Read | Metric::Write),
                    _ => self.metric == m,
                };
                if tab(ui, label, active) && !active {
                    self.metric = m;
                    if !m.ranks().contains(&self.ranking) {
                        self.ranking = m.ranks()[0];
                    }
                    self.ascending = false;
                }
            }
            let directions: &[_] = match self.metric {
                Metric::Traffic | Metric::Download | Metric::Upload => &[
                    (Metric::Traffic, "Сумма"),
                    (Metric::Download, "Приём"),
                    (Metric::Upload, "Отдача"),
                ],
                Metric::Read | Metric::Write => {
                    &[(Metric::Read, "Чтение"), (Metric::Write, "Запись")]
                }
                _ => &[],
            };
            if !directions.is_empty() {
                egui::ComboBox::from_id_salt("direction")
                    .width(104.)
                    .selected_text(if self.metric == Metric::Traffic {
                        "Сумма"
                    } else {
                        self.metric.label()
                    })
                    .show_ui(ui, |ui| {
                        for &(m, label) in directions {
                            ui.selectable_value(&mut self.metric, m, label);
                        }
                    });
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                for &rank in self.metric.ranks().iter().rev() {
                    if ui
                        .selectable_label(self.ranking == rank, rank.label())
                        .clicked()
                    {
                        self.ranking = rank;
                        self.ascending = false;
                    }
                }
            });
        });
    }
}

impl HistoryUi {
    pub(super) fn picker(&mut self, ui: &mut Ui, data: &HistoryData, comparing: bool) {
        let index = usize::from(comparing);
        let picker = &mut self.pickers[index];
        let compact = ui.available_height() < 510.;
        let before = (picker.metric, picker.ranking, picker.ascending);
        picker.controls(ui);
        let m = picker.metric;
        let total = m.total(data);
        let mut open = false;
        if !comparing {
            ui::card()
                .inner_margin(egui::Margin::symmetric(15, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.strong(match m {
                            Metric::Write | Metric::Read => "Измеренные приложения",
                            Metric::Gpu => "Самый загруженный GPU",
                            _ => "Весь компьютер",
                        });
                        ui.weak(format!("/   {}", m.label()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("Развернуть график").clicked() {
                                self.selected = None;
                                open = true;
                            }
                            if !compact {
                                ui.weak("Выделите интервал, чтобы пересчитать вклад");
                            }
                        });
                    });
                    let line = ChartLine {
                        metric: m,
                        name: m.label(),
                        points: &data.systems,
                        color: ACCENT,
                    };
                    let preview = ChartOptions {
                        peaks: u8::from(picker.ranking == Ranking::Peak),
                        volume: picker.ranking == Ranking::Volume,
                        ..Default::default()
                    };
                    if preview.volume {
                        ui.weak("Объём за каждый 30-секундный интервал");
                    }
                    plot(
                        ui,
                        &preview,
                        &[line],
                        m,
                        &self.query,
                        &mut self.pending_zoom,
                        if compact {
                            55.
                        } else {
                            (ui.available_height() * 0.16).clamp(75., 135.)
                        },
                    );
                });
        }
        let changed = ui
            .horizontal(|ui| {
                ui.heading(if comparing {
                    "Приложения"
                } else {
                    "Лидеры за период"
                });
                if !compact && ui.available_width() > 700. {
                    ui.weak(match picker.ranking {
                        Ranking::Contribution => "Доля нагрузки всех приложений",
                        Ranking::Mean => "За время измерений",
                        Ranking::Measured => "Время наблюдения ресурса",
                        Ranking::Volume => "Сумма за период",
                        Ranking::Peak => "Максимум за период",
                    });
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.menu_button("?", |ui| {
                        ui.set_width(340.);
                        ui.label(m.help());
                        ui.label(
                            "Поиск не меняет доли. Прочерк — нет измерений или сумма равна нулю.",
                        );
                    });
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add_space((ui.available_width() - 323.).max(0.));
                        let search = ui.add(
                            egui::TextEdit::singleline(&mut picker.search)
                                .hint_text("Имя или путь                 Ctrl + F")
                                .desired_width(290.)
                                .margin(egui::Margin::symmetric(10, 6)),
                        );
                        if ui.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::F)) {
                            search.request_focus();
                        }
                        search.changed()
                    })
                    .inner
                })
                .inner
            })
            .inner;
        let footer = if comparing {
            if compact { 51. } else { 70. }
        } else {
            0.
        };
        let height = (ui.available_height() - footer).max(79.);
        ui::card().inner_margin(0).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
            ui.spacing_mut().scroll.bar_width = 8.;
            let w = ui.available_width();
            let header_h = if compact { 30. } else { 42. };
            let (head, _) = ui.allocate_exact_size(vec2(w, header_h), Sense::hover());
            let start = if comparing { 52. } else { 18. };
            text(
                ui,
                head.left_center() + vec2(start, 0.),
                "Приложение",
                MUTED,
                14.,
                w * 0.25,
            );
            let columns: Vec<_> = m
                .ranks()
                .iter()
                .copied()
                .chain([Ranking::Measured])
                .enumerate()
                .map(|(i, rank)| {
                    (
                        rank,
                        head.right() - 32. - w * 0.15 * (m.ranks().len() - i) as f32,
                    )
                })
                .collect();
            for &(rank, x) in &columns {
                let end = egui::pos2(x, head.center().y);
                let active = rank == picker.ranking;
                let response = ui
                    .interact(
                        Rect::from_center_size(end - vec2(38., 0.), vec2(108., header_h)),
                        ui.scope_id().with(("rank", rank as u8)),
                        Sense::click(),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if active {
                    let y = if picker.ascending { 3. } else { -3. };
                    ui.painter().add(egui::Shape::line(
                        vec![end + vec2(5., y), end + vec2(10., -y), end + vec2(15., y)],
                        (1.5, ACCENT),
                    ));
                }
                ui.painter().text(
                    end,
                    Align2::RIGHT_CENTER,
                    rank.label(),
                    FontId::proportional(14.),
                    if active || response.hovered() {
                        ACCENT
                    } else {
                        MUTED
                    },
                );
                if response.clicked() {
                    picker.ascending = active && !picker.ascending;
                    picker.ranking = rank;
                }
            }
            let query = picker.search.trim().to_lowercase();
            let rank = picker.ranking;
            let mut apps: Vec<_> = data
                .applications
                .iter()
                .filter(|a| {
                    query.is_empty()
                        || a.name.to_lowercase().contains(&query)
                        || a.executable.to_lowercase().contains(&query)
                })
                .map(|a| (a, m.score(a, rank, total)))
                .collect();
            let max = if rank == Ranking::Contribution {
                100.
            } else {
                apps.iter().filter_map(|(_, s)| *s).fold(0., f64::max)
            };
            apps.sort_unstable_by(|(a, v), (b, u)| {
                let key = |v: Option<f64>| {
                    v.map(|x| if picker.ascending { -x } else { x })
                        .unwrap_or(f64::NEG_INFINITY)
                };
                key(*u).total_cmp(&key(*v)).then_with(|| a.id.cmp(&b.id))
            });
            let mut scroll = ScrollArea::vertical()
                .id_salt(("choices", index))
                .max_height(height - header_h)
                .auto_shrink([false, false])
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible);
            if changed || before != (m, rank, picker.ascending) {
                scroll = scroll.vertical_scroll_offset(0.);
            }
            if apps.is_empty() {
                ui.allocate_ui(vec2(w, height - header_h), |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space(16.);
                        ui.heading(if query.is_empty() {
                            "Нет приложений за период"
                        } else {
                            "Совпадений нет"
                        });
                        if !query.is_empty() && ui.button("Очистить поиск").clicked() {
                            picker.search.clear();
                        }
                    })
                });
            } else {
                let row = if compact { 35. } else { 51. };
                scroll.show_rows(ui, row, apps.len(), |ui, range| {
                    for i in range {
                        let (a, value) = apps[i];
                        let selected = comparing && self.compare.contains(&a.id);
                        let enabled =
                            !comparing || selected || self.compare.len() < MAX_COMPARISON_APPS;
                        let (r, response) = ui.allocate_exact_size(
                            vec2(ui.available_width(), row),
                            if enabled {
                                Sense::click()
                            } else {
                                Sense::hover()
                            },
                        );
                        response.widget_info(|| {
                            egui::WidgetInfo::selected(
                                if comparing {
                                    egui::Role::CheckBox
                                } else {
                                    egui::Role::Button
                                },
                                enabled,
                                selected,
                                &a.name,
                            )
                        });
                        let p = ui.painter();
                        if selected || response.has_focus() || (response.hovered() && enabled) {
                            p.rect_filled(
                                r,
                                4,
                                if selected {
                                    ui.visuals().selection.bg_fill
                                } else {
                                    ui.visuals().faint_bg_color
                                },
                            );
                        }
                        p.hline(r.x_range(), r.top(), (1., LINE));
                        let center = r.left_center();
                        if comparing {
                            let b = Rect::from_center_size(center + vec2(26., 0.), vec2(18., 18.));
                            p.rect_stroke(
                                b,
                                4,
                                (1., if enabled { MUTED } else { LINE }),
                                egui::StrokeKind::Inside,
                            );
                            if selected {
                                p.rect_filled(b, 4, ACCENT);
                                p.add(egui::Shape::line(
                                    vec![
                                        b.min + vec2(4., 9.),
                                        b.min + vec2(8., 13.),
                                        b.min + vec2(15., 5.),
                                    ],
                                    (2., ui::PANEL),
                                ));
                            }
                        }
                        let bar_end = columns[0].1 - 119.;
                        let bar_start = bar_end - w * 0.115;
                        let fg = if enabled { TEXT } else { MUTED };
                        text(
                            ui,
                            center + vec2(start, 0.),
                            &a.name,
                            fg,
                            15.,
                            bar_start - center.x - start - 8.,
                        );
                        if let Some(v) = value.filter(|_| max > 0.) {
                            let mut bar = Rect::from_min_size(
                                egui::pos2(bar_start, center.y - 3.),
                                vec2(bar_end - bar_start, 6.),
                            );
                            p.rect_filled(bar, 3, LINE);
                            bar.set_width(bar.width() * (v / max).clamp(0., 1.) as f32);
                            p.rect_filled(bar, 3, ACCENT);
                        }
                        for &(col, x) in &columns {
                            p.text(
                                egui::pos2(x, center.y),
                                Align2::RIGHT_CENTER,
                                col.format(m, m.score(a, col, total)),
                                FontId::proportional(if w < 950. { 13. } else { 15. }),
                                if enabled && col == rank { ACCENT } else { fg },
                            );
                        }
                        let response = response.on_hover_ui(|ui| {
                            ui.strong(&a.name);
                            if !a.executable.is_empty() {
                                ui.label(&a.executable);
                            }
                            ui.label(format!("Активность: {}", duration(a.observed_secs)));
                            if !enabled {
                                ui.weak("Снимите одну из восьми отметок");
                            }
                        });
                        if enabled
                            && response
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                        {
                            if !comparing {
                                self.selected = Some(a.id);
                                open = true;
                            } else if selected {
                                self.compare.retain(|id| *id != a.id);
                            } else {
                                self.compare.push(a.id);
                            }
                        }
                    }
                });
            }
        });
        if comparing {
            open = self.selection_bar(ui, data);
        }
        if open {
            self.metric = m;
            self.hidden.clear();
            self.show_chart[index] = true;
            self.details = false;
            self.invalidate();
            ui.ctx().request_repaint();
        }
    }

    fn selection_bar(&mut self, ui: &mut Ui, data: &HistoryData) -> bool {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            let count = self.compare.len();
            let width = ((ui.available_width() - 210.) / count.max(1) as f32 - 5.).min(185.);
            ui.colored_label(ACCENT, format!("{count} из 8"));
            let mut remove = None;
            for (i, id) in self.compare.iter().enumerate() {
                if let Some(a) = data
                    .applications
                    .iter()
                    .chain(&self.compare_labels)
                    .find(|a| a.id == *id)
                {
                    let (r, response) = ui.allocate_exact_size(vec2(width, 34.), Sense::click());
                    ui.painter().rect_filled(r, 8, ui::PANEL);
                    text(
                        ui,
                        r.left_center() + vec2(6., 0.),
                        &a.name,
                        APP_COLORS[i],
                        13.,
                        width - 26.,
                    );
                    ui.painter().text(
                        r.right_center() - vec2(11., 0.),
                        Align2::CENTER_CENTER,
                        "×",
                        FontId::proportional(16.),
                        MUTED,
                    );
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::Button,
                            true,
                            format!("Убрать {}", a.name),
                        )
                    });
                    if response
                        .on_hover_text(format!("Убрать {}\n{}", a.name, a.executable))
                        .clicked()
                    {
                        remove = Some(i);
                    }
                }
            }
            if let Some(i) = remove {
                self.compare.remove(i);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_enabled_ui(self.compare.len() >= 2, |ui| {
                    ui::choice(ui, true, "Сравнить")
                })
                .inner
                .clicked()
            })
            .inner
        })
        .inner
    }
}

fn text(ui: &Ui, pos: egui::Pos2, value: &str, color: Color32, size: f32, width: f32) {
    let mut job =
        egui::text::LayoutJob::simple_singleline(value.into(), FontId::proportional(size), color);
    job.wrap.max_width = width.max(1.);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.painter().layout_job(job);
    ui.painter()
        .galley(pos - vec2(0., galley.size().y / 2.), galley, color);
}
