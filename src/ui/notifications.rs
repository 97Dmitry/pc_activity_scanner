//! Only committed conditions reach the collector. A draft may span several frames.
use super::{ACCENT, AMBER, link_row, section, setting, toggle};
use crate::alerts::{AlertConfig, AlertMetric, AlertRule, MAX_RULES};
use eframe::egui::{self, Align, Layout, Ui};

#[derive(Default)]
pub struct Editor {
    draft: Option<Draft>,
}

#[derive(Default)]
struct Draft {
    index: Option<usize>,
    rule: AlertRule,
}

fn name(metric: AlertMetric) -> &'static str {
    match metric {
        AlertMetric::SystemCpu => "Загрузка процессора",
        AlertMetric::ProcessCpu => "Загрузка CPU одним процессом",
        AlertMetric::Resident => "Память процесса в RAM",
        AlertMetric::ResidentGrowth => "Рост памяти процесса в RAM",
        AlertMetric::PrivateCommit => "Выделенная память процесса (Private Commit)",
        AlertMetric::Gpu => "Загрузка GPU одним процессом",
        AlertMetric::IoRead => "Скорость чтения процесса",
        AlertMetric::IoWrite => "Скорость записи процесса",
        other => other.label(),
    }
}

fn summary(rule: &AlertRule) -> String {
    let threshold = rule.metric.format(rule.threshold);
    if rule.metric == AlertMetric::ResidentGrowth {
        format!(
            "Рост на {threshold} без снижения за {} с или дольше",
            rule.duration_secs
        )
    } else {
        format!("{threshold} или выше в течение {} с", rule.duration_secs)
    }
}

impl Editor {
    pub fn title(&self) -> &'static str {
        match &self.draft {
            None => "Уведомления",
            Some(d) if d.index.is_none() => "Новое уведомление",
            Some(d) => name(d.rule.metric),
        }
    }

    fn list(&mut self, ui: &mut Ui, config: &mut AlertConfig, journal: &mut bool) {
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 34.),
            Layout::right_to_left(Align::Center),
            |ui| {
                if ui.button("Журнал событий").clicked() {
                    *journal = true;
                }
            },
        );
        section(ui, "Где показывать", |ui| {
            toggle(
                ui,
                &mut config.enabled,
                "В приложении",
                "Показывать предупреждения и вести журнал событий.",
            );
            if config.enabled {
                ui.separator();
                toggle(
                    ui,
                    &mut config.desktop,
                    "На рабочем столе",
                    "Показывать уведомления, даже когда окно скрыто.",
                );
            }
        });
        if !config.enabled {
            return;
        }
        section(ui, "О чём сообщать", |ui| {
            if !config.rules.iter().any(|r| r.enabled) {
                ui.colored_label(AMBER, "Добавьте или включите хотя бы одно уведомление.");
            }
            for (i, r) in config.rules.iter().enumerate() {
                if i > 0 {
                    ui.separator();
                }
                if ui
                    .push_id(i, |ui| {
                        link_row(
                            ui,
                            name(r.metric),
                            &summary(r),
                            if r.enabled {
                                "Включено"
                            } else {
                                "Выключено"
                            },
                        )
                    })
                    .inner
                {
                    self.draft = Some(Draft {
                        index: Some(i),
                        rule: r.clone(),
                    });
                }
            }
            ui.separator();
            if ui
                .add_enabled(
                    config.rules.len() < MAX_RULES,
                    egui::Button::new(egui::RichText::new("+  Добавить уведомление").color(ACCENT))
                        .frame(false),
                )
                .on_disabled_hover_text("Можно задать до 16 уведомлений")
                .clicked()
            {
                self.draft = Some(Draft::default());
            }
        });
    }
    pub fn editing(&self) -> bool {
        self.draft.is_some()
    }

    pub fn show(&mut self, ui: &mut Ui, config: &mut AlertConfig, journal: &mut bool) {
        if let Some(draft) = self.draft.as_mut() {
            let action = edit(ui, draft);
            match action {
                Action::Save => {
                    if let Some(i) = draft.index {
                        config.rules[i] = draft.rule.clone();
                    } else if config.rules.len() < MAX_RULES {
                        config.rules.push(draft.rule.clone());
                    }
                }
                Action::Delete => {
                    if let Some(i) = draft.index {
                        config.rules.remove(i);
                    }
                }
                Action::Cancel => {}
                Action::Editing => return,
            }
            self.draft = None;
            return;
        }
        self.list(ui, config, journal);
    }
}

enum Action {
    Editing,
    Save,
    Cancel,
    Delete,
}

fn edit(ui: &mut Ui, draft: &mut Draft) -> Action {
    let rule = &mut draft.rule;
    let old = rule.metric;
    section(ui, "Состояние", |ui| {
        ui.horizontal(|ui| {
            ui.label("Показатель");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                egui::ComboBox::from_id_salt("alert-metric")
                    .width(405.)
                    .selected_text(name(rule.metric))
                    .show_ui(ui, |ui| {
                        for metric in AlertMetric::ALL {
                            ui.selectable_value(&mut rule.metric, metric, name(metric));
                        }
                    });
            });
        });
        if old != rule.metric {
            rule.threshold = rule.metric.default_threshold();
        }
        let hint = match rule.metric {
            AlertMetric::ResidentGrowth => {
                "Снижение объёма памяти начинает отсчёт заново. После события нужен новый рост."
            }
            AlertMetric::SystemCpu => "100% означает загрузку всех ядер компьютера.",
            AlertMetric::ProcessCpu => {
                "Каждый процесс проверяется отдельно. 100% — мощность всех ядер."
            }
            AlertMetric::Gpu => "Проверяется наиболее загруженный движок GPU каждого процесса.",
            AlertMetric::IoRead | AlertMetric::IoWrite => {
                "В Windows учитываются файлы, сеть и устройства, а не только диски."
            }
            _ if rule.metric.group().is_some() => {
                "Учитывается самый горячий доступный датчик этой группы."
            }
            _ => "Каждый процесс проверяется отдельно, независимо от поиска и группировки.",
        };
        toggle(ui, &mut rule.enabled, "Предупреждать о нагрузке", hint);
    });
    fields(ui, rule);
    let mut action = Action::Editing;
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), 34.),
        Layout::right_to_left(Align::Center),
        |ui| {
            if super::choice(ui, true, "Сохранить").clicked() {
                action = Action::Save;
            }
            if ui.button("Отмена").clicked() {
                action = Action::Cancel;
            }
            if draft.index.is_some() {
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    if ui
                        .button(egui::RichText::new("Удалить уведомление").color(AMBER))
                        .clicked()
                    {
                        action = Action::Delete;
                    }
                });
            }
        },
    );
    action
}

fn fields(ui: &mut Ui, rule: &mut AlertRule) {
    section(ui, "Когда сообщать", |ui| {
        let (scale, suffix, max) = match rule.metric.unit() {
            "%" => (1., " %", 100.),
            "°C" => (1., " °C", 200.),
            "bytes/s" => (1048576., " МиБ/с", 1e9),
            _ => (1048576., " МиБ", 1e9),
        };
        let mut value = rule.threshold / scale;
        if setting(
            ui,
            "Порог",
            "Начать отсчёт при достижении порога.",
            160.,
            |ui| {
                ui.add(
                    egui::DragValue::new(&mut value)
                        .range(0.1..=max)
                        .speed(0.5)
                        .suffix(suffix),
                )
            },
        )
        .changed()
        {
            rule.threshold = value * scale;
        }
        ui.separator();
        setting(
            ui,
            "Длительность",
            "Пауза или пропуск измерения прерывает отсчёт.",
            160.,
            |ui| {
                ui.add(
                    egui::DragValue::new(&mut rule.duration_secs)
                        .range(1..=3600)
                        .suffix(" с"),
                )
            },
        );
        ui.separator();
        setting(
            ui,
            "Повторное уведомление",
            "Минимальная пауза между сообщениями.",
            160.,
            |ui| {
                ui.add(
                    egui::DragValue::new(&mut rule.cooldown_secs)
                        .range(1..=86400)
                        .suffix(" с"),
                )
            },
        );
    });
    ui.add_space(12.);
    ui.horizontal(|ui| {
        ui.add_space(ui.available_width() * 0.24);
        egui::Frame::new()
            .fill(ui.visuals().selection.bg_fill)
            .corner_radius(10)
            .inner_margin(14)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.colored_label(ACCENT, "Условие уведомления");
                ui.label(format!("{}: {}", name(rule.metric), summary(rule)));
            });
    });
    ui.add_space(16.);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_threshold_changes_active_condition_only_on_save() {
        let ctx = egui::Context::default();
        let mut config = AlertConfig {
            enabled: true,
            ..Default::default()
        };
        let original = config.clone();
        for label in ["Отмена", "Сохранить"] {
            let mut editor = Editor {
                draft: Some(Draft {
                    index: Some(0),
                    rule: AlertRule {
                        threshold: 72.,
                        ..config.rules[0].clone()
                    },
                }),
            };
            let mut frame = |events| {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(820., 740.),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ui| editor.show(ui, &mut config, &mut false),
                );
                output.textures_delta.clear();
                output
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        egui::Shape::Text(t) if t.galley.text() == label => {
                            Some(t.pos + t.galley.size() * 0.5)
                        }
                        _ => None,
                    })
                    .unwrap()
            };
            let pos = frame(vec![]);
            for pressed in [true, false] {
                frame(vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        pressed,
                        button: egui::PointerButton::Primary,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]);
            }
            assert!(!editor.editing());
            if label == "Отмена" {
                assert_eq!(config, original);
            } else {
                assert_eq!(config.rules[0].threshold, 72.);
            }
        }
    }
}
