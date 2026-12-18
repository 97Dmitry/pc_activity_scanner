use super::*;
use egui::{Align, Layout, RichText, Ui};

fn options(ui: &mut Ui, value: &mut u64, options: [(u64, &str); 3]) -> bool {
    let old = *value;
    egui::Frame::new()
        .fill(ui.visuals().panel_fill)
        .corner_radius(8)
        .inner_margin(3)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            for (v, label) in options.into_iter().rev() {
                if ui
                    .selectable_label(
                        *value == v,
                        RichText::new(label).color(if *value == v { ACCENT } else { ui::MUTED }),
                    )
                    .clicked()
                {
                    *value = v;
                }
            }
        });
    *value != old
}

impl ActivityApp {
    pub(super) fn settings_screen(&mut self, ui: &mut Ui) {
        let editing = self.notification_editor.editing();
        egui::ScrollArea::vertical()
            .id_salt(("settings", self.settings_page, editing))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let home = self.settings_page == SettingsPage::General;
                if !home
                    && (ui
                        .button(if editing {
                            "‹  Уведомления"
                        } else {
                            "‹  Настройки"
                        })
                        .clicked()
                        || ui
                            .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)))
                {
                    self.confirm_clear_history = false;
                    if editing {
                        self.notification_editor = Default::default();
                    } else {
                        self.settings_page = SettingsPage::General;
                    }
                    return;
                }
                ui.horizontal(|ui| {
                    let title = match self.settings_page {
                        SettingsPage::General => "Настройки",
                        SettingsPage::Notifications => self.notification_editor.title(),
                        SettingsPage::Storage => "Хранение истории",
                    };
                    ui.label(RichText::new(title).size(30.).strong());
                    if home {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("Диагностика").clicked() {
                                self.diagnostics_open = true;
                            }
                            ui.weak(format!("v{}", env!("CARGO_PKG_VERSION")));
                        });
                    }
                });
                match self.settings_page {
                    SettingsPage::General => self.general_settings(ui),
                    SettingsPage::Notifications => self.notification_settings(ui),
                    SettingsPage::Storage => self.storage_settings(ui),
                }
            });
    }

    fn general_settings(&mut self, ui: &mut Ui) {
        ui.weak("Изменения сохраняются автоматически.");
        ui::section(ui, "Окно и запуск", |ui| {
            #[cfg(target_os = "windows")]
            {
                self.startup_settings(ui);
                ui.separator();
            }
            let tray = self.tray.is_some();
            if ui
                .add_enabled_ui(tray, |ui| {
                    ui::toggle(
                        ui,
                        &mut self.settings.close_to_tray,
                        "Сворачивать в трей при закрытии",
                        if tray {
                            "Двойной щелчок по значку покажет или скроет окно."
                        } else {
                            "Трей недоступен. Закрытие окна завершит программу."
                        },
                    )
                })
                .inner
                .changed()
            {
                self.save_settings();
            }
        });
        ui::section(ui, "Сбор данных", |ui| {
            if ui::setting(
                ui,
                "Обновлять данные",
                "Как часто измерять нагрузку процессов.",
                190.,
                |ui| {
                    options(
                        ui,
                        &mut self.settings.poll_interval_ms,
                        [(1000, "1 с"), (2000, "2 с"), (5000, "5 с")],
                    )
                },
            ) {
                self.save_settings();
            }
            ui.separator();
            let mut enabled = self.settings.network_enabled();
            let hint = if enabled {
                "Сколько данных передаёт каждый процесс."
            } else {
                "Для сбора по процессам нужно подтвердить права."
            };
            if ui::toggle(ui, &mut enabled, "Трафик по приложениям", hint).changed()
            {
                self.set_network(enabled);
            }
        });
        ui::section(ui, "История и события", |ui| {
            let history = if self.settings.history_enabled {
                format!("{} дн.", self.settings.history_retention_days)
            } else {
                "Запись выкл.".into()
            };
            if ui::link_row(
                ui,
                "Хранение истории",
                "Запись, срок хранения и удаление данных.",
                &history,
            ) {
                self.settings_page = SettingsPage::Storage;
            }
            ui.separator();
            let alerts = &self.settings.alerts;
            let status = if alerts.enabled {
                format!(
                    "Активно: {}",
                    alerts.rules.iter().filter(|r| r.enabled).count()
                )
            } else {
                "Выключены".into()
            };
            if ui::link_row(
                ui,
                "Уведомления",
                "Когда и где предупреждать о нагрузке.",
                &status,
            ) {
                self.settings_page = SettingsPage::Notifications;
            }
        });
    }

    fn storage_settings(&mut self, ui: &mut Ui) {
        let history = self.history_service.view();
        ui::section(ui, "Запись", |ui| {
            let changed = ui::toggle(
                ui,
                &mut self.settings.history_enabled,
                "Сохранять историю на этом компьютере",
                "После отключения прошлые измерения останутся доступны.",
            )
            .changed();
            ui.separator();
            let mut days = u64::from(self.settings.history_retention_days);
            if ui::setting(
                ui,
                "Срок хранения",
                "Старые записи удаляются автоматически.",
                245.,
                |ui| options(ui, &mut days, [(1, "1 день"), (3, "3 дня"), (7, "7 дней")]),
            ) || changed
            {
                self.settings.history_retention_days = days as _;
                self.save_settings();
                self.history_ui.invalidate();
            }
            if history.status.error.is_some() {
                ui.colored_label(ui::RAM, "Ошибка записи истории");
                if ui.button("Диагностика").clicked() {
                    self.diagnostics_open = true;
                }
            }
        });
        ui::section(ui, "Данные", |ui| {
            ui::setting(
                ui,
                "Место на диске",
                "История приложений и системных ресурсов.",
                140.,
                |ui| {
                    ui.label(if history.status.ready {
                        crate::model::format_bytes(history.status.database_bytes)
                    } else {
                        "—".into()
                    });
                },
            );
            ui.separator();
            if self.confirm_clear_history {
                ui.colored_label(ui::RAM, "Удалить всю историю? Восстановить её нельзя.");
                ui.horizontal(|ui| {
                    if ui.button("Удалить").clicked() {
                        self.feedback = if self.history_service.clear() {
                            self.history_ui.cleared();
                            "Запрошено удаление истории".into()
                        } else {
                            "Не удалось удалить историю. Повторите попытку.".into()
                        };
                        self.confirm_clear_history = false;
                    }
                    if ui.button("Отмена").clicked() {
                        self.confirm_clear_history = false;
                    }
                });
            } else if ui::setting(
                ui,
                "Очистить историю",
                "Все сохранённые измерения будут удалены.",
                140.,
                |ui| {
                    ui.button(RichText::new("Удалить…").color(ui::RAM))
                        .clicked()
                },
            ) {
                self.confirm_clear_history = true;
            }
        });
    }
}
