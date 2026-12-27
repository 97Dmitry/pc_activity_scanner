use super::*;
use crate::metrics::MetricKind;
use crate::model::ProcessRow;

impl ActivityApp {
    pub(super) fn process_actions(
        &mut self,
        ui: &mut egui::Ui,
        rows: &Arc<[ProcessRow]>,
        total: usize,
    ) {
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(
                MUTED,
                format!("Показано строк: {} / {total} процессов", rows.len()),
            );
            let busy = self.process_export.is_some();
            let export = egui::Button::new(if busy {
                "Сохранение…"
            } else {
                "Экспорт CSV"
            });
            if ui
                .add_enabled(!rows.is_empty() && !busy, export)
                .on_hover_text(
                    "Видимые строки: row_kind=group — сводка, row_kind=process — участник. \
                     Не складывайте сводку с участниками.",
                )
                .clicked()
            {
                let (tx, rx) = std::sync::mpsc::sync_channel(1);
                let export_rows = Arc::clone(rows);
                let notify = repaint_on_update(ui.ctx());
                std::thread::spawn(move || {
                    let _ = tx.send(export_csv(&export_rows));
                    notify();
                });
                self.process_export = Some(rx);
            }
            if ui.small_button("Диагностика").clicked() {
                self.diagnostics_open = true;
            }
        });
    }

    pub(super) fn column_menu(&mut self, ui: &mut egui::Ui) {
        let columns = &mut self.settings.process_columns;
        let mut changed = false;
        ui.horizontal(|ui| {
            if ui.button("Основные").clicked() {
                *columns = SortColumn::BASIC.to_vec();
                changed = true;
            }
            if ui.button("Все").clicked() {
                *columns = SortColumn::ALL.map(|(column, _)| column).to_vec();
                changed = true;
            }
        });
        if !columns.contains(&self.sort.column) {
            ui.small("Столбец сортировки показан временно.");
        }
        egui::ScrollArea::vertical()
            .max_height(280.)
            .show(ui, |ui| {
                for (column, label) in SortColumn::ALL.into_iter().skip(1) {
                    let mut visible = columns.contains(&column);
                    if ui.checkbox(&mut visible, label).changed() {
                        if visible {
                            columns.push(column);
                        } else {
                            columns.retain(|c| *c != column);
                        }
                        changed = true;
                    }
                }
            });
        if changed {
            if !columns.contains(&self.sort.column) {
                self.sort = SortOrder {
                    column: SortColumn::Name,
                    descending: false,
                };
            }
            self.process_table.reveal = true;
            self.persist_settings();
        }
    }

    pub(super) fn active_filters(&mut self, ui: &mut egui::Ui) {
        let f = &mut self.filters;
        if !f.only_active && !f.only_network && f.minimum_cpu == 0. && f.minimum_ram_mb == 0 {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.weak("Фильтры:");
            if f.only_active && ui.small_button("Только активные  ×").clicked() {
                f.only_active = false;
            }
            if f.only_network && ui.small_button("С трафиком  ×").clicked() {
                f.only_network = false;
            }
            if f.minimum_cpu > 0.
                && ui
                    .small_button(format!("CPU от {}%  ×", f.minimum_cpu))
                    .clicked()
            {
                f.minimum_cpu = 0.;
            }
            if f.minimum_ram_mb > 0
                && ui
                    .small_button(format!("RAM от {} МиБ  ×", f.minimum_ram_mb))
                    .clicked()
            {
                f.minimum_ram_mb = 0;
            }
        });
    }

    pub(super) fn reveal_process(&mut self, snapshot: &Snapshot, target: Option<ProcessIdentity>) {
        self.process_table.reveal = true;
        self.selected_process = None;
        let Some(id) = target else { return };
        let Some(row) = snapshot.process(id) else {
            self.feedback = format!(
                "PID {} завершён или его время запуска не подтверждено.",
                id.pid
            );
            return;
        };
        self.selected_process = Some(id);
        if !self.filters.tree
            && self.filters.group_by_name
            && !self.process_view.is_group_expanded(&row.name)
        {
            self.process_view.toggle_group(&row.name);
        }
    }

    pub(super) fn process_details(
        &mut self,
        ui: &mut egui::Ui,
        snapshot: &Snapshot,
        rows: &[ProcessRow],
    ) {
        let Some(id) = self.selected_process else {
            return;
        };
        let Some(row) = snapshot.process(id) else {
            self.selected_process = None;
            self.feedback = format!("PID {} завершён или недоступен.", id.pid);
            return;
        };
        let width = (ui.available_width() * 0.30).clamp(280., 344.);
        let frame = ui::card().inner_margin(12).outer_margin(egui::Margin {
            left: 10,
            ..Default::default()
        });
        egui::Panel::right("process-details")
            .exact_size(width)
            .resizable(false)
            .frame(frame)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.strong(format!("PID {}", id.pid));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Закрыть").clicked() {
                            self.selected_process = None;
                            self.connections_open = false;
                        }
                    });
                });
                egui::ScrollArea::vertical()
                    .id_salt(("details", id))
                    .show(ui, |ui| {
                        self.process_links(ui, snapshot, row, rows);
                        process_values(ui, row);
                    });
            });
    }

    fn process_links(
        &mut self,
        ui: &mut egui::Ui,
        snapshot: &Snapshot,
        row: &ProcessRow,
        rows: &[ProcessRow],
    ) {
        let id = row.identity();
        ui.add(egui::Label::new(egui::RichText::new(&row.name).size(18.).strong()).wrap());
        let start = ui::history::time(id.started_at as i64, "%d.%m.%Y %H:%M:%S");
        ui.small(format!("Запуск: {start}"));
        if !rows.iter().any(|r| !r.is_group && r.identity() == id) {
            ui.colored_label(ui::AMBER, "Процесс скрыт в таблице.");
            if ui.small_button("Раскрыть и сбросить отбор").clicked() {
                self.filters.query.clear();
                self.filters.clear_thresholds();
                self.reveal_process(snapshot, Some(id));
            }
        }
        if let Some(parent) = row.parent.and_then(|id| snapshot.process(id)) {
            ui.weak("Родитель");
            let label = format!("{} · PID {}", parent.name, parent.pid);
            if ui
                .add(egui::Button::new(label).truncate())
                .on_hover_text(&parent.executable)
                .clicked()
            {
                self.reveal_process(snapshot, Some(parent.identity()));
            }
        } else {
            ui.weak("Родитель неизвестен или завершён");
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Соединения").clicked() {
                self.connections_open = true;
            }
            let metric = history_metric(self.sort.column);
            if ui
                .button("История приложения")
                .on_hover_text(format!(
                    "{} за последние 15 минут, интервалы по 30 секунд. \
                     Учитываются все запуски по пути, при отсутствии пути — по имени.",
                    metric.label()
                ))
                .clicked()
            {
                self.history_ui.explore_application(metric, row);
                self.screen = Screen::History;
            }
        });
    }
}

fn process_values(ui: &mut egui::Ui, row: &ProcessRow) {
    ui.separator();
    if row.executable.is_empty() {
        ui.weak("Путь недоступен");
    } else {
        ui.add(egui::Label::new(&row.executable).wrap().selectable(true));
        if ui.small_button("Копировать путь").clicked() {
            ui.ctx().copy_text(row.executable.clone());
        }
    }
    ui.separator();
    for (column, label) in SortColumn::ALL.into_iter().skip(2) {
        ui.horizontal_wrapped(|ui| {
            ui.weak(label);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.monospace(ui::table::value(row, column));
            });
        });
    }
}

fn history_metric(column: SortColumn) -> Metric {
    match column {
        SortColumn::Ram => Metric::Ram,
        SortColumn::Gpu => Metric::Gpu,
        SortColumn::Down | SortColumn::TotalDown => Metric::Download,
        SortColumn::Up | SortColumn::TotalUp => Metric::Upload,
        SortColumn::Metric(MetricKind::IoRead) => Metric::Read,
        SortColumn::Metric(MetricKind::IoWrite) => Metric::Write,
        _ => Metric::Cpu,
    }
}
