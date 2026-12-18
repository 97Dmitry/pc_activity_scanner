use super::*;
use crate::ui::TEXT;
use egui::{Align2, Color32, FontId, Rect, Sense};

#[derive(Default)]
pub(in crate::ui::history) struct Picker {
    search: String,
    ranking: Ranking,
    ascending: bool,
}

impl Ranking {
    fn score(self, a: &ApplicationSummary) -> Option<f64> {
        match self {
            Self::Cpu => a.cpu_avg,
            Self::Contribution => a.cpu_seconds,
            Self::Ram => a.ram_peak.map(|v| v as f64),
            Self::Traffic => a.downloaded_bytes.zip(a.uploaded_bytes).map(|(d, u)| d + u),
            Self::Activity => Some(a.observed_secs),
        }
    }
}

impl HistoryUi {
    pub(super) fn picker(&mut self, ui: &mut Ui, data: &HistoryData, comparing: bool, total: f64) {
        let index = usize::from(comparing);
        let picker = &mut self.pickers[index];
        let compact = ui.available_height() < 510.;
        let mut open = false;
        let changed = ui
            .horizontal(|ui| {
                let width = ui.available_width() - if comparing { 0. } else { 210. };
                let search = ui.add(
                    egui::TextEdit::singleline(&mut picker.search)
                        .hint_text("Поиск по имени или пути")
                        .desired_width(width)
                        .margin(egui::Margin::symmetric(12, if compact { 7 } else { 11 })),
                );
                if picker.search.is_empty() && !search.has_focus() {
                    ui.painter().text(
                        search.rect.right_center() - vec2(13., 0.),
                        Align2::RIGHT_CENTER,
                        "Ctrl + F",
                        FontId::proportional(13.),
                        MUTED,
                    );
                }
                if ui.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::F)) {
                    search.request_focus();
                }
                if !comparing
                    && ui
                        .add(
                            Button::new("Весь компьютер  ›")
                                .min_size(vec2(193., search.rect.height())),
                        )
                        .clicked()
                {
                    self.selected = None;
                    open = true;
                }
                search.changed()
            })
            .inner;
        if !compact {
            ui.add_space(7.);
        }
        let footer = if comparing {
            if compact { 50. } else { 72. }
        } else {
            0.
        };
        let height = (ui.available_height() - footer).max(100.);
        ui::card().inner_margin(0).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
            ui.spacing_mut().scroll.bar_width = 8.;
            ui.spacing_mut().scroll.foreground_color = true;
            let w = ui.available_width();
            let header_h = if compact { 34. } else { 46. };
            let (header, _) = ui.allocate_exact_size(vec2(w, header_h), Sense::hover());
            let start = if comparing { 56. } else { 20. };
            let cols = [0.39, 0.645, 0.795, 0.95].map(|f| header.left() + w * f);
            let old = (picker.ranking, picker.ascending);
            let contribution = picker.ranking == Ranking::Contribution;
            let cpu = if contribution {
                Ranking::Contribution
            } else {
                Ranking::Cpu
            };
            text(
                ui,
                header.left_center() + vec2(start, 0.),
                "Приложение",
                MUTED,
                14.,
                w * 0.23,
            );
            for (i, (label, rank)) in [
                ("Активность", Ranking::Activity),
                (
                    if contribution {
                        "Вклад в CPU"
                    } else {
                        "CPU в среднем"
                    },
                    cpu,
                ),
                ("Пик памяти", Ranking::Ram),
                ("Трафик", Ranking::Traffic),
            ]
            .into_iter()
            .enumerate()
            {
                let active = rank == picker.ranking;
                let end = egui::pos2(cols[i], header.center().y);
                let r = Rect::from_center_size(end - vec2(53., 0.), vec2(111., header_h));
                let response = ui
                    .interact(r, ui.scope_id().with(("sort", i)), Sense::click())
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
                    label,
                    FontId::proportional(14.),
                    if active || response.hovered() {
                        TEXT
                    } else {
                        MUTED
                    },
                );
                if response.clicked() {
                    picker.ascending = active && !picker.ascending;
                    picker.ranking = rank;
                }
            }
            let toggle = if contribution {
                "Среднее"
            } else {
                "Вклад"
            };
            let r = Rect::from_center_size(
                header.left_center() + vec2(w * 0.46, 0.),
                vec2(74., header_h - 6.),
            );
            if ui
                .put(
                    r,
                    Button::new(RichText::new(toggle).small().color(ACCENT)).frame(false),
                )
                .on_hover_text(
                    "Переключить среднюю загрузку CPU и долю в суммарном времени CPU приложений",
                )
                .clicked()
            {
                picker.ranking = if contribution {
                    Ranking::Cpu
                } else {
                    Ranking::Contribution
                };
                picker.ascending = false;
            }
            let query = picker.search.trim().to_lowercase();
            let mut apps: Vec<_> = data
                .applications
                .iter()
                .filter(|a| {
                    query.is_empty()
                        || a.name.to_lowercase().contains(&query)
                        || a.executable.to_lowercase().contains(&query)
                })
                .collect();
            let rank = picker.ranking;
            apps.sort_unstable_by(|a, b| {
                let key = |app: &ApplicationSummary| {
                    rank.score(app)
                        .map(|v| if picker.ascending { -v } else { v })
                        .unwrap_or(f64::NEG_INFINITY)
                };
                key(b).total_cmp(&key(a)).then_with(|| a.id.cmp(&b.id))
            });
            let mut scroll = ScrollArea::vertical()
                .id_salt(("choices", index))
                .max_height(height - header_h)
                .auto_shrink([false, false])
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible);
            if changed || old != (rank, picker.ascending) {
                scroll = scroll.vertical_scroll_offset(0.);
            }
            let row_h = if compact { 44. } else { 57. };
            if apps.is_empty() {
                ui.allocate_ui(vec2(w, height - header_h), |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space(28.);
                        ui.heading(if query.is_empty() {
                            "Нет приложений за период"
                        } else {
                            "Совпадений нет"
                        });
                        if !query.is_empty() && ui.button("Очистить поиск").clicked() {
                            picker.search.clear();
                        }
                    });
                });
            } else {
                scroll.show_rows(ui, row_h, apps.len(), |ui, range| {
                    for i in range {
                        let a = apps[i];
                        let selected = comparing && self.compare.contains(&a.id);
                        let enabled =
                            !comparing || selected || self.compare.len() < MAX_COMPARISON_APPS;
                        let (r, response) = ui.allocate_exact_size(
                            vec2(ui.available_width(), row_h),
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
                            let box_rect =
                                Rect::from_center_size(center + vec2(29., 0.), vec2(19., 19.));
                            p.rect_stroke(
                                box_rect,
                                4,
                                (1., if enabled { MUTED } else { LINE }),
                                egui::StrokeKind::Inside,
                            );
                            if selected {
                                p.rect_filled(box_rect, 4, ACCENT);
                                p.add(egui::Shape::line(
                                    vec![
                                        box_rect.min + vec2(4., 9.),
                                        box_rect.min + vec2(8., 13.),
                                        box_rect.min + vec2(15., 5.),
                                    ],
                                    (2., ui::PANEL),
                                ));
                            }
                        } else {
                            let point = r.right_center() - vec2(13., 0.);
                            p.add(egui::Shape::line(
                                vec![point - vec2(4., 5.), point, point + vec2(-4., 5.)],
                                (1.5, MUTED),
                            ));
                        }
                        let name_w = w * 0.39 - start - 90.;
                        text(
                            ui,
                            center + vec2(start, if a.executable.is_empty() { 0. } else { -9. }),
                            &a.name,
                            if enabled { TEXT } else { MUTED },
                            16.,
                            name_w,
                        );
                        if !a.executable.is_empty() {
                            text(
                                ui,
                                center + vec2(start, 10.),
                                &a.executable,
                                MUTED,
                                13.,
                                name_w,
                            );
                        }
                        let percent = if contribution {
                            share(a, total)
                        } else {
                            a.cpu_avg
                        };
                        if let Some(v) = percent {
                            let bar = Rect::from_min_size(
                                egui::pos2(cols[0] + 22., center.y - 3.),
                                vec2(cols[1] - cols[0] - 108., 6.),
                            );
                            p.rect_filled(bar, 3, Color32::from_rgb(45, 59, 76));
                            let mut fill = bar;
                            fill.set_width(bar.width() * (v as f32 / 100.).clamp(0., 1.));
                            p.rect_filled(fill, 3, if selected { ACCENT } else { COLORS[1] });
                        }
                        for (x, value) in cols.into_iter().zip([
                            duration(a.observed_secs),
                            pct(percent),
                            ui::format_optional_bytes(a.ram_peak),
                            optional_bytes(Ranking::Traffic.score(a)),
                        ]) {
                            p.text(
                                egui::pos2(x, center.y),
                                Align2::RIGHT_CENTER,
                                value,
                                FontId::proportional(15.),
                                if enabled { TEXT } else { MUTED },
                            );
                        }
                        let response = response.on_hover_ui(|ui| {
                            ui.strong(&a.name);
                            if !a.executable.is_empty() {
                                ui.label(&a.executable);
                            }
                            if !enabled {
                                ui.weak("Снимите одну из четырёх отметок");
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
            if !compact {
                ui.add_space(12.);
            }
            open = self.selection_bar(ui, data);
        }
        if open {
            self.show_chart[index] = true;
            self.details = false;
            self.invalidate();
            ui.ctx().request_repaint();
        }
    }

    fn selection_bar(&mut self, ui: &mut Ui, data: &HistoryData) -> bool {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 7.;
            let count = self.compare.len();
            let width = ((ui.available_width() - 282.) / 4.).min(186.);
            ui.label(format!("Выбрано {count} из 4"));
            let mut remove = None;
            for (i, id) in self.compare.iter().enumerate() {
                if let Some(app) = data.applications.iter().find(|a| a.id == *id) {
                    let (r, response) = ui.allocate_exact_size(vec2(width, 36.), Sense::click());
                    ui.painter()
                        .rect_filled(r, 8, ui.visuals().extreme_bg_color);
                    ui.painter()
                        .circle_filled(r.left_center() + vec2(12., 0.), 4., APP_COLORS[i]);
                    text(
                        ui,
                        r.left_center() + vec2(23., 0.),
                        &app.name,
                        TEXT,
                        14.,
                        width - 49.,
                    );
                    ui.painter().text(
                        r.right_center() - vec2(14., 0.),
                        Align2::CENTER_CENTER,
                        "×",
                        FontId::proportional(18.),
                        MUTED,
                    );
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::Button,
                            true,
                            format!("Убрать {}", app.name),
                        )
                    });
                    if response
                        .on_hover_text(format!("Убрать {}\n{}", app.name, app.executable))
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
