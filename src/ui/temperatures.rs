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
    ui.colored_label(
        super::MUTED,
        "Максимальная температура в группе   ·   Нажмите для подробностей",
    );
    let height = ((ui.available_height() - 245.) / 4.).clamp(48., 82.);
    for (i, (group, title)) in PRIMARY.iter().copied().enumerate() {
        let id = ui.make_persistent_id(("sensor-open", i));
        let mut open = ui.data(|d| d.get_temp::<bool>(id).unwrap_or_default());
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), height),
            egui::Sense::click(),
        );
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, open, title));
        if response.clicked() {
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
            Group::Gpu if fresh => super::dashboard::gpu(s, now)
                .map_or_else(String::new, |v| format!("Загрузка до {v:.1}%")),
            _ => String::new(),
        };
        let color = super::COLORS[i];
        let p = ui.painter();
        p.rect_filled(
            rect,
            14,
            if open || response.hovered() || response.has_focus() {
                egui::Color32::from_rgb(25, 39, 55)
            } else {
                super::PANEL
            },
        );
        p.rect_filled(
            egui::Rect::from_center_size(
                rect.left_center() + egui::vec2(2., 0.),
                egui::vec2(4., height * 0.55),
            ),
            2,
            color,
        );
        let origin = rect.left_center();
        let width = rect.width();
        let sensor = hottest.and_then(|v| {
            t.readings
                .iter()
                .find(|r| r.group == group && r.celsius == Some(v))
        });
        let subtitle = sensor.filter(|_| height >= 65.);
        super::dashboard::text(
            ui,
            origin + egui::vec2(22., if subtitle.is_some() { -13. } else { 0. }),
            title,
            18.,
            super::TEXT,
        );
        if let Some(r) = subtitle {
            let a = origin + egui::vec2(22., 13.);
            let clip = egui::Rect::from_min_size(
                a - egui::vec2(0., 11.),
                egui::vec2(width * 0.30 - 28., 22.),
            );
            p.with_clip_rect(clip).text(
                a,
                egui::Align2::LEFT_CENTER,
                &r.label,
                egui::FontId::proportional(14.),
                super::MUTED,
            );
        }
        super::dashboard::text(
            ui,
            origin + egui::vec2(width * 0.30, 0.),
            &info,
            15.,
            super::TEXT,
        );
        let center = origin + egui::vec2(width * 0.69, 0.);
        if let Some(r) = sensor {
            spark(
                ui,
                egui::Rect::from_center_size(center, egui::vec2(width * 0.135, 26.)),
                &r.trend,
                color,
            );
        } else {
            p.text(
                center,
                egui::Align2::CENTER_CENTER,
                "Нет данных",
                egui::FontId::proportional(14.),
                super::MUTED,
            );
        }
        let value = hottest.map_or_else(|| "—".into(), |v| format!("{v:.1} °C"));
        super::dashboard::text(
            ui,
            origin + egui::vec2(width * 0.81, 0.),
            &value,
            23.,
            if warning {
                egui::Color32::LIGHT_RED
            } else {
                color
            },
        );
        let b = rect.right_center() - egui::vec2(32., 0.);
        let dy = if open { 4. } else { -4. };
        p.add(egui::Shape::line(
            vec![
                b + egui::vec2(-7., dy),
                b - egui::vec2(0., dy),
                b + egui::vec2(7., dy),
            ],
            (2., super::MUTED),
        ));
        if let Some(r) = sensor {
            response.on_hover_text(format!("{} · Динамика этого датчика", r.label));
        }
        ui.add_space(5.);
    }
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
            super::card().show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                for (i, (group, title)) in PRIMARY.iter().copied().enumerate() {
                    if !expanded[i] {
                        continue;
                    }
                    ui.heading(title);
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
                                        .map(|(k, v)| {
                                            format!("{}: {}", k.label(), k.format(Some(*v)))
                                        })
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
                ui.collapsing("Источники данных", |ui| {
                    ui.add(egui::Label::new(&t.status).wrap());
                });
            });
        });
}

fn details<'a>(ui: &mut egui::Ui, title: &str, rows: impl Iterator<Item = &'a ThermalReading>) {
    egui::Grid::new(title)
        .spacing(egui::vec2(26., 17.))
        .min_col_width(94.)
        .show(ui, |ui| {
            for label in ["Датчик", "Сейчас", "Мин.", "Сред.", "Макс.", "Динамика"]
            {
                ui.colored_label(super::MUTED, label);
            }
            ui.end_row();
            for (i, r) in rows.enumerate() {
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
                    spark(ui, rect, values, super::COLORS[i % 4]);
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

fn spark(ui: &egui::Ui, rect: egui::Rect, values: &[f64], color: egui::Color32) {
    let min = values.iter().copied().fold(f64::INFINITY, f64::min);
    let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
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
        .add(egui::Shape::line(points, egui::Stroke::new(1.5, color)));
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
