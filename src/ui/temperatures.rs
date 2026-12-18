use super::{ACCENT, RAM};
use crate::{
    alerts::AlertConfig,
    model::{Snapshot, format_size},
    thermal::{ThermalGroup as Group, ThermalReading},
};
use eframe::egui;
use std::time::Instant;

const PRIMARY: [(Group, &str); 4] = [
    (Group::Cpu, "Процессор"),
    (Group::Gpu, "Видеокарты"),
    (Group::Memory, "Оперативная память"),
    (Group::Storage, "Накопители"),
];

pub fn show(ui: &mut egui::Ui, s: &Snapshot, alerts: &AlertConfig) {
    let t = &s.thermal;
    let now = Instant::now();
    let fresh = t.fresh(now);
    let live = s
        .updated_at
        .is_some_and(|at| now.saturating_duration_since(at).as_secs_f64() <= 12.);
    let mut expanded = [false; 4];
    ui.heading("Датчики");
    ui.small("Макс. t° — самый горячий датчик в группе · Нажмите для подробностей · — нет данных");
    egui::Grid::new("sensor-summary")
        .striped(true)
        .show(ui, |ui| {
            for (i, (group, title)) in PRIMARY.iter().copied().enumerate() {
                let id = ui.make_persistent_id(("sensor-open", i));
                let mut open = ui.data(|d| d.get_temp::<bool>(id).unwrap_or_default());
                let sign = if open { "−" } else { "+" };
                if ui
                    .selectable_label(open, format!("{sign}  {title}"))
                    .clicked()
                {
                    open = !open;
                    ui.data_mut(|d| d.insert_temp(id, open));
                }
                expanded[i] = open;
                let hottest = t.hottest(group, now);
                let warning = alerts.enabled
                    && alerts.rules.iter().any(|r| {
                        r.enabled
                            && r.metric.group() == Some(group)
                            && hottest.is_some_and(|v| v >= r.threshold)
                    });
                ui.colored_label(
                    if warning {
                        egui::Color32::LIGHT_RED
                    } else {
                        ACCENT
                    },
                    hottest.map_or_else(|| "—".into(), |v| format!("{v:.1} °C")),
                );
                let info = match group {
                    Group::Cpu if live => format!(
                        "Загрузка {:.1}% · {} логических CPU",
                        s.cpu_pct, s.logical_cpu_count
                    ),
                    Group::Memory if live && s.ram_total > 0 => format!(
                        "Занято {} из {}",
                        format_size(s.ram_used as f64),
                        format_size(s.ram_total as f64)
                    ),
                    Group::Storage if live => s
                        .devices
                        .iter()
                        .filter_map(|d| d.metrics.get(&crate::metrics::MetricKind::DiskActive))
                        .copied()
                        .reduce(f64::max)
                        .map_or_else(String::new, |v| format!("Активность до {v:.1}%")),
                    Group::Gpu if fresh => t
                        .readings
                        .iter()
                        .filter(|r| r.gpu_load)
                        .filter_map(|r| r.extra.map(|p| p.0))
                        .reduce(f64::max)
                        .map_or_else(String::new, |v| format!("Загрузка до {v:.1}%")),
                    _ => String::new(),
                };
                ui.label(info);
                ui.end_row();
            }
        });
    match t.updated_at {
        None => {
            ui.small("Ожидание первого опроса датчиков…");
        }
        Some(_) if !fresh => {
            ui.colored_label(RAM, "Показания устарели. Ожидание нового измерения…");
        }
        Some(at) => {
            ui.small(format!(
                "Обновлено {:.1} с назад · Статистика за последние 60 замеров",
                now.saturating_duration_since(at).as_secs_f64()
            ));
            if !t.readings.iter().any(|r| r.celsius.is_some()) {
                ui.colored_label(RAM, "Система не предоставила показаний температуры.");
            }
        }
    }
    ui.separator();
    egui::ScrollArea::both()
        .id_salt("sensor-details")
        .show(ui, |ui| {
            for (i, (group, title)) in PRIMARY.iter().copied().enumerate() {
                if !expanded[i] {
                    continue;
                }
                ui.strong(title);
                if live {
                    match group {
                        Group::Cpu => {
                            ui.horizontal_wrapped(|ui| {
                                for (i, v) in s.logical_cpus.iter().enumerate() {
                                    if let Some(v) = v {
                                        ui.label(format!("CPU {i}: {v:.1}%"));
                                    }
                                }
                            });
                        }
                        Group::Memory if s.ram_total > 0 => {
                            ui.label(format!(
                                "Доступно {} · занято {:.1}%",
                                format_size(s.ram_total.saturating_sub(s.ram_used) as f64),
                                100. * s.ram_used as f64 / s.ram_total as f64
                            ));
                        }
                        Group::Storage => {
                            for d in &s.devices {
                                let metrics = d
                                    .metrics
                                    .iter()
                                    .map(|(k, v)| format!("{}: {}", k.label(), k.format(Some(*v))))
                                    .collect::<Vec<_>>()
                                    .join(" · ");
                                ui.label(format!("{} · {metrics}", d.name));
                            }
                        }
                        _ => {}
                    }
                }
                if fresh && t.readings.iter().any(|r| r.group == group) {
                    details(ui, title, t.readings.iter().filter(|r| r.group == group));
                } else {
                    ui.small("Нет доступных аппаратных показаний.");
                }
                ui.separator();
            }
            if !fresh {
                return;
            }
            for (group, title) in [
                (Group::Board, "Материнская плата"),
                (Group::Other, "Другие датчики"),
                (Group::Zones, "Температурные зоны"),
                (Group::Events, "Срабатывания термозащиты CPU"),
            ] {
                if !t.readings.iter().any(|r| r.group == group) {
                    continue;
                }
                ui.collapsing(title, |ui| {
                    if group == Group::Zones {
                        ui.small("Зона ACPI не обязательно соответствует процессору.");
                    }
                    if group == Group::Events {
                        ui.small("За интервал; не показывает, активен ли троттлинг сейчас.");
                    }
                    details(ui, title, t.readings.iter().filter(|r| r.group == group));
                });
            }
            ui.add(egui::Label::new(&t.status).wrap());
        });
}

fn details<'a>(ui: &mut egui::Ui, title: &str, rows: impl Iterator<Item = &'a ThermalReading>) {
    egui::Grid::new(title).striped(true).show(ui, |ui| {
        for label in ["Датчик", "Сейчас", "Мин.", "Сред.", "Макс.", "Динамика"]
        {
            ui.small(label);
        }
        ui.end_row();
        for r in rows {
            let (v, unit) = r.measurement();
            ui.add_sized([235., 20.], egui::Label::new(&r.label).truncate())
                .on_hover_text(format!("{}\n{}\n{}", r.label, r.id, r.source));
            let precision = if unit == "В" { 3 } else { 1 };
            ui.colored_label(
                ACCENT,
                v.map_or_else(|| "—".into(), |v| format!("{v:.precision$} {unit}")),
            );
            let values = &r.trend;
            if !values.is_empty() {
                let min = values.iter().copied().fold(f64::INFINITY, f64::min);
                let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                for x in [min, values.iter().sum::<f64>() / values.len() as f64, max] {
                    ui.monospace(format!("{x:.precision$}"));
                }
                let (rect, response) =
                    ui.allocate_exact_size(egui::vec2(112., 18.), egui::Sense::hover());
                response.on_hover_text(format!("Замеров: {}", values.len()));
                let points = values
                    .iter()
                    .enumerate()
                    .map(|(i, v)| {
                        let y = if max > min {
                            (v - min) / (max - min)
                        } else {
                            0.5
                        };
                        egui::pos2(
                            rect.right() - (values.len() - 1 - i) as f32 * rect.width() / 59.,
                            rect.bottom() - y as f32 * rect.height(),
                        )
                    })
                    .collect();
                ui.painter()
                    .add(egui::Shape::line(points, egui::Stroke::new(1.5, ACCENT)));
            } else {
                for _ in 0..4 {
                    ui.label("—");
                }
            }
            match r.throttled {
                Some(true) => {
                    ui.colored_label(RAM, "Тепловой троттлинг активен");
                }
                Some(false) => {
                    ui.label("Тепловой троттлинг неактивен");
                }
                None => {}
            }
            ui.end_row();
        }
    });
}

#[test]
fn hide_immediately_after_freshness_limit() {
    use std::time::Duration;
    let at = Instant::now();
    let t = crate::thermal::ThermalSnapshot {
        updated_at: Some(at),
        ..Default::default()
    };
    assert!(t.fresh(at + Duration::from_secs(12)));
    assert!(!t.fresh(at + Duration::from_millis(12001)));
}
