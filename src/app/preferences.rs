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
                if editing
                    && (ui
                        .button("‹  Уведомления")
                        .clicked()
                        || ui
                            .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)))
                {
                    self.confirm_clear_history = false;
                    self.notification_editor = Default::default();
                    return;
                }
                ui.horizontal(|ui| {
                    let title = if editing{self.notification_editor.title()}else{"Настройки"};
                    ui.label(RichText::new(title).size(30.).strong());
                    if !editing {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("Диагностика").clicked() {
                                self.diagnostics_open = true;
                            }
                            ui.weak(format!("v{}", env!("CARGO_PKG_VERSION")));
                        });
                    }
                });
                if !editing{
                    ui.add_space(12.);
                    ui.horizontal_wrapped(|ui|{
                        for (page,title) in [
                            (SettingsPage::General,"Основные"),
                            #[cfg(target_os="windows")]
                            (SettingsPage::Startup,"Автозапуск"),
                            (SettingsPage::Storage,"История"),
                            (SettingsPage::Traffic,"Трафик"),
                            (SettingsPage::Notifications,"Уведомления"),
                        ]{
                            if ui.selectable_value(&mut self.settings_page,page,title).changed(){self.confirm_clear_history=false;}
                        }
                    });
                    ui.separator();
                }
                match self.settings_page {
                    #[cfg(target_os="windows")]
                    SettingsPage::Startup=>ui::section(ui,"Автозапуск",|ui|self.startup_settings(ui)),
                    SettingsPage::Traffic=>ui::section(ui,"Трафик по приложениям",|ui|{
                        ui.weak("Сетевые адаптеры измеряются отдельно от приложений. Сбор по процессам требует подтверждения прав.");
                        self.network_controls(ui,false);
                        if self.settings.network_enabled()&&ui.button("Выключить сбор по приложениям").clicked(){self.set_network(false);}
                    }),
                    SettingsPage::General => self.general_settings(ui),
                    SettingsPage::Notifications => self.notification_settings(ui),
                    SettingsPage::Storage => self.storage_settings(ui),
                }
            });
    }

    fn general_settings(&mut self, ui: &mut Ui) {
        ui.weak(if self.settings_recovery.is_some() {
            "До восстановления настроек изменения действуют только в этом сеансе."
        } else {
            "Изменения сохраняются автоматически."
        });
        ui::section(ui, "Окно", |ui| {
            let tray = self.tray.is_some();
            if ui
                .add_enabled_ui(tray, |ui| {
                    ui::toggle(
                        ui,
                        &mut self.settings.start_hidden,
                        "Запускать свёрнутым",
                        "Если трей недоступен, окно откроется как обычно.",
                    )
                })
                .inner
                .changed()
            {
                self.save_settings();
            }
            ui.separator();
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
            if ui::link_row(
                ui,
                "Как настроить графики",
                "Откройте график и нажмите «Настроить график».",
                "К истории",
            ) {
                self.screen = Screen::History;
            }
        });
    }

    fn storage_settings(&mut self, ui: &mut Ui) {
        let history = self.history_service.view();
        if self.settings_recovery.is_some() {
            ui::section(ui, "Восстановление настроек", |ui| {
                ui.label(
                    "Настройки недоступны. Запись и автоматическое удаление истории остановлены.",
                );
                if let Some(path) = Settings::file_path() {
                    ui.label(format!(
                        "Восстановите файл и перезапустите программу: {}",
                        path.display()
                    ));
                }
                ui.label("Можно сохранить текущие настройки заново. Прежний файл будет скопирован. Запись останется выключенной, история старше 7 дней будет удалена.");
                if ui
                    .add_enabled(
                        !self.settings_writer.busy(),
                        egui::Button::new("Сохранить настройки и применить срок 7 дней"),
                    )
                    .clicked()
                {
                    self.settings_writer
                        .submit(&self.settings, SaveKind::Recover);
                }
            });
            return;
        }
        let mut config = match self.history_change {
            Some(HistoryChange::Configure(config)) => config,
            _ => HistoryConfig {
                enabled: self.settings.history_enabled,
                retention_days: self.settings.history_retention_days,
                protected: false,
            },
        };
        if self.history_change.is_some() {
            ui.weak("Применение изменений…");
        }
        let editable =
            history.status.ready && !history.status.protected && self.history_change.is_none();
        ui::section(ui, "Запись", |ui| {
            ui.add_enabled_ui(editable, |ui| {
                let changed = ui::toggle(
                    ui,
                    &mut config.enabled,
                    "Сохранять историю на этом компьютере",
                    "После отключения прошлые измерения останутся доступны.",
                )
                .changed();
                ui.separator();
                let mut days = u64::from(config.retention_days);
                if ui::setting(
                    ui,
                    "Срок хранения",
                    "Старые записи удаляются автоматически.",
                    245.,
                    |ui| options(ui, &mut days, [(1, "1 день"), (3, "3 дня"), (7, "7 дней")]),
                ) || changed
                {
                    config.retention_days = days as _;
                    self.apply_history(config);
                }
            });
            if history.status.warning() {
                ui.colored_label(ui::AMBER, "Ошибка записи истории");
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
            if let Some(path) = &history.status.database_path {
                ui.weak(path.display().to_string());
            }
            ui.separator();
            if !editable {
                ui.disable();
            }
            if self.confirm_clear_history {
                ui.colored_label(ui::AMBER, "Удалить всю историю? Восстановить её нельзя.");
                ui.horizontal(|ui| {
                    if ui.button("Удалить").clicked() {
                        if self.history_service.clear() {
                            self.history_change =
                                Some(HistoryChange::Clear(history.status.clear_result));
                        } else {
                            self.feedback = "Не удалось удалить историю. Повторите попытку.".into();
                        }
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
                    ui.button(RichText::new("Удалить…").color(ui::AMBER))
                        .clicked()
                },
            ) {
                self.confirm_clear_history = true;
            }
        });
    }
}
