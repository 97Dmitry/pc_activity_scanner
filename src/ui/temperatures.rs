use super::{ACCENT, RAM};
use crate::thermal::{ThermalGroup as Group, ThermalSnapshot};
use eframe::egui;

impl Group {
    fn title(self) -> &'static str {
        match self {
            Self::Cpu => "Процессор",
            Self::Gpu => "Видеокарты",
            Self::Storage => "Накопители",
            Self::Memory => "Оперативная память",
            Self::Board => "Материнская плата",
            Self::Other => "Другие датчики",
            Self::Zones => "Температурные зоны",
            Self::Events => "Срабатывания термозащиты CPU за последний интервал",
        }
    }
}

fn stale(age: std::time::Duration) -> bool {
    age > std::time::Duration::from_secs(12)
}

#[test]
fn hide_immediately_after_freshness_limit() {
    use std::time::Duration;
    assert!(!stale(Duration::from_secs(12)));
    assert!(stale(Duration::from_millis(12_001)));
}

pub fn show(ui: &mut egui::Ui, snapshot: &ThermalSnapshot) {
    egui::ScrollArea::vertical()
        .id_salt("temperatures")
        .show(ui, |ui| {
            ui.heading("Температуры комплектующих");
            let Some(updated) = snapshot.updated_at else {
                ui.label("Ожидание первого опроса датчиков…");
                return;
            };
            let age = updated.elapsed();
            if stale(age) {
                ui.colored_label(RAM, "Показания устарели. Ожидание нового измерения…");
                return;
            }
            ui.small(format!(
                "Обновлено {:.1} с назад · — нет данных",
                age.as_secs_f64()
            ));
            if !snapshot.readings.iter().any(|row| row.celsius.is_some()) {
                ui.colored_label(RAM, "Система не предоставила показаний температуры.");
            }
            for kind in [
                Group::Cpu,
                Group::Gpu,
                Group::Storage,
                Group::Memory,
                Group::Board,
                Group::Other,
                Group::Zones,
                Group::Events,
            ] {
                let mut rows = snapshot
                    .readings
                    .iter()
                    .filter(|row| row.group == kind)
                    .peekable();
                if rows.peek().is_none() {
                    continue;
                }
                ui.separator();
                ui.strong(kind.title());
                match kind {
                    Group::Zones => {
                        ui.small("Зона ACPI не обязательно соответствует процессору.");
                    }
                    Group::Events => {
                        ui.small("Число срабатываний не показывает, активен ли троттлинг сейчас.");
                    }
                    _ => {}
                }
                egui::Grid::new(kind.title()).striped(true).show(ui, |ui| {
                    for row in rows {
                        let value = if kind == Group::Events {
                            row.thermal_events.map(|v| v.to_string())
                        } else {
                            row.celsius.map(|v| format!("{v:.1} °C"))
                        };
                        ui.colored_label(
                            ACCENT,
                            egui::RichText::new(value.as_deref().unwrap_or("—")).monospace(),
                        );
                        ui.add(egui::Label::new(&row.label).truncate())
                            .on_hover_text(format!("{}\n{}\n{}", row.label, row.id, row.source));
                        match row.throttled {
                            Some(true) => {
                                ui.colored_label(RAM, "Тепловой троттлинг активен");
                            }
                            Some(false) => {
                                ui.label("Тепловой троттлинг неактивен");
                            }
                            None => {
                                ui.label("");
                            }
                        }
                        ui.end_row();
                    }
                });
            }
            ui.separator();
            ui.small(&snapshot.status);
        });
}
