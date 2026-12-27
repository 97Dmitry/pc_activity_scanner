use super::{ACCENT, AMBER, COLORS, LINE, MUTED, PANEL, TEXT, cell};
use crate::{
    alerts::AlertConfig,
    model::Snapshot,
    thermal::{ThermalGroup as Group, ThermalReading as Reading},
};
use eframe::egui::{self, Color32, Rect, RichText, ScrollArea, Sense, Ui, pos2, vec2};
use std::time::Instant;

const CPU_TITLE: &str = "Процессор";
const GROUPS: [(Group, &str); 8] = [
    (Group::Cpu, CPU_TITLE),
    (Group::Gpu, "Видеокарта"),
    (Group::Memory, "Оперативная память"),
    (Group::Storage, "Накопители"),
    (Group::Board, "Материнская плата"),
    (Group::Other, "Другие датчики"),
    (Group::Zones, "Температурные зоны"),
    (Group::Events, "Срабатывания термозащиты CPU"),
];

#[derive(Clone, Default)]
struct Comparison {
    open: bool,
    unit: &'static str,
    selected: Vec<String>,
}

impl Comparison {
    fn choose(&mut self, unit: &'static str, rows: &[&Reading]) {
        self.unit = unit;
        self.selected = rows
            .iter()
            .filter(|r| r.measurement().1 == unit && !r.trend.is_empty())
            .take(2)
            .map(|r| r.id.clone())
            .collect();
    }
    fn reconcile(&mut self, rows: &[&Reading]) {
        self.selected.retain(|id| {
            rows.iter()
                .any(|r| r.id == *id && r.measurement().1 == self.unit && !r.trend.is_empty())
        });
    }
}

pub fn landing(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Comparison>(egui::Id::unique("sensor-comparison"))
            .open = false
    });
}

pub fn show(ui: &mut Ui, s: &Snapshot, alerts: &AlertConfig) {
    let now = Instant::now();
    let t = &s.thermal;
    let fresh = t.fresh(now);
    let live = s
        .updated_at
        .is_some_and(|at| now.saturating_duration_since(at).as_secs_f64() <= 12.);
    let compact = ui.available_height() < 660. || ui.available_width() < 960.;
    let key = egui::Id::unique("sensor-comparison");
    let mut compare = ui.data(|d| d.get_temp::<Comparison>(key).unwrap_or_default());
    let rows: Vec<_> = t
        .readings
        .iter()
        .chain(&s.host_trends)
        .filter(|_| fresh)
        .collect();
    let mut units = Vec::new();
    for r in &rows {
        let u = r.measurement().1;
        if !r.trend.is_empty() && !units.contains(&u) {
            units.push(u);
        }
    }
    if fresh {
        compare.reconcile(&rows);
    }
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(if !compare.open {
                "Датчики"
            } else if compare.unit == "°C" {
                "Температуры"
            } else {
                "Сравнение датчиков"
            })
            .strong()
            .size(if compact { 24. } else { 30. }),
        );
        match t.updated_at {
            None => {
                ui.weak("Ожидание первого измерения…");
            }
            Some(_) if !fresh => {
                ui.colored_label(AMBER, "Показания устарели");
            }
            Some(at) => {
                ui.weak(format!(
                    "Обновлено {:.0} с назад",
                    now.saturating_duration_since(at).as_secs_f64()
                ));
                if !compact {
                    ui.weak(" ·  До 60 последних замеров");
                }
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if compare.open {
                if ui.button("Ко всем датчикам").clicked() {
                    compare.open = false;
                }
            } else if ui
                .add_enabled(!units.is_empty(), egui::Button::new("Сравнить датчики"))
                .clicked()
            {
                compare.open = true;
                if !units.contains(&compare.unit) {
                    compare.choose(
                        if units.contains(&"°C") {
                            "°C"
                        } else {
                            units[0]
                        },
                        &rows,
                    );
                }
            }
            ui.menu_button("Источники", |ui| {
                ui.set_width(340.);
                ui.label(&t.status);
                ui.label(&s.disk_status);
                ui.weak("Статистика за последние 60 последовательных замеров.");
            });
        });
    });
    ui.add_space(if compact { 4. } else { 14. });
    if compare.open {
        compare.show(ui, &rows, &units);
    } else {
        let height = ui.available_height();
        let width = ui.available_width();
        let show_cores = !collapsed(ui, CPU_TITLE);
        let gap = if compact { 12. } else { 20. };
        let side = (width - gap) * 0.30;
        let main_width = if show_cores {
            width - side - gap
        } else {
            width
        };
        ui.spacing_mut().item_spacing.x = gap;
        ui.horizontal_top(|ui| {
            let vertical = egui::Layout::top_down(egui::Align::Min);
            ui.allocate_ui_with_layout(vec2(main_width, height), vertical, |ui| {
                table(ui, s, alerts, &rows, live, compact);
            });
            if show_cores {
                ui.allocate_ui_with_layout(vec2(side, height), vertical, |ui| {
                    cores(ui, s, live, compact)
                });
            }
        });
    }
    ui.data_mut(|d| d.insert_temp(key, compare));
}

fn band(ui: &mut Ui, h: f32, color: Color32) -> Rect {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    ui.painter().rect_filled(r, 0, color);
    r.shrink2(vec2(12., 0.))
}

fn cores(ui: &mut Ui, s: &Snapshot, live: bool, compact: bool) {
    ui.spacing_mut().item_spacing.y = 0.;
    let r = band(ui, if compact { 30. } else { 40. }, LINE);
    let size = if compact { 13. } else { 15. };
    cell(ui, r, "Загрузка CPU", false, size, TEXT);
    let valid = live && s.sample_seconds > 0. && s.sample_seconds <= 15.;
    cell(
        ui,
        r,
        &format!("{} CPU", s.logical_cpu_count),
        true,
        size,
        ACCENT,
    );
    let h = ((ui.available_height() - 2.) / 16.).clamp(23., 48.);
    let n = s.logical_cpus.len();
    if n == 0 {
        ui.weak("Нет данных по ядрам");
        return;
    }
    ScrollArea::vertical()
        .id_salt("logical-cpu")
        .auto_shrink([false, false])
        .show_rows(ui, h, n, |ui, range| {
            for i in range {
                let r = band(ui, h, PANEL);
                cell(ui, r, &format!("CPU {i}"), false, size, TEXT);
                let v = s.logical_cpus[i].filter(|_| valid);
                let color = if v.is_some_and(|x| x >= 80.) {
                    AMBER
                } else {
                    ACCENT
                };
                let bar = Rect::from_center_size(
                    r.center() + vec2(7., 0.),
                    vec2((r.width() - if n > 999 { 124. } else { 108. }).max(20.), 7.),
                );
                ui.painter().rect_filled(bar, 4, LINE);
                if let Some(value) = v.filter(|v| *v > 0.) {
                    ui.painter().rect_filled(
                        Rect::from_min_size(
                            bar.min,
                            vec2(bar.width() * value / 100., bar.height()),
                        ),
                        4,
                        color,
                    );
                }
                cell(
                    ui,
                    r,
                    &v.map_or_else(|| "—".into(), |v| format!("{v:.0}%")),
                    true,
                    size,
                    if color == AMBER { AMBER } else { TEXT },
                );
            }
        });
}

fn table(
    ui: &mut Ui,
    s: &Snapshot,
    alerts: &AlertConfig,
    rows: &[&Reading],
    live: bool,
    compact: bool,
) {
    ui.spacing_mut().item_spacing.y = 0.;
    let h = if compact { 33. } else { 45. };
    let header = band(ui, if compact { 30. } else { 40. }, LINE);
    columns(ui, header, None, MUTED, false, compact);
    ScrollArea::vertical()
        .id_salt("sensor-rows")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let mut cpu_open = true;
            let mut storage_open = true;
            for (i, (group, name)) in GROUPS.into_iter().enumerate() {
                if group == Group::Events && !cpu_open {
                    continue;
                }
                let readings = rows
                    .iter()
                    .copied()
                    .filter(|r| r.group == group && !r.per_cpu_frequency());
                if i >= 4 && readings.clone().next().is_none() {
                    continue;
                }
                let color = COLORS[i % 4];
                if !heading(ui, name, color, h) {
                    match group {
                        Group::Cpu => cpu_open = false,
                        Group::Storage => storage_open = false,
                        _ => {}
                    }
                    continue;
                }
                if group == Group::Zones {
                    ui.weak("Зона ACPI не обязательно соответствует процессору.");
                }
                if group == Group::Events {
                    ui.weak("За интервал. Не показывает, активен ли троттлинг сейчас.");
                }
                let mut empty = true;
                for reading in readings {
                    empty = false;
                    let warning = alerts.enabled
                        && reading.celsius.is_some_and(|v| {
                            alerts.rules.iter().any(|a| {
                                a.enabled && a.metric.group() == Some(group) && v >= a.threshold
                            })
                        });
                    reading_row(ui, reading, color, warning, h, compact);
                }
                if empty && group == Group::Storage && live && !s.devices.is_empty() {
                    disk_table(ui, s, h);
                } else if empty {
                    let r = band(ui, h, PANEL);
                    cell(ui, r, "Нет доступных показаний", false, 14., MUTED);
                }
            }
            if storage_open
                && live
                && !s.devices.is_empty()
                && rows.iter().any(|r| r.group == Group::Storage)
                && heading(ui, "Активность накопителей", AMBER, h)
            {
                disk_table(ui, s, h);
            }
            let freq = rows.iter().copied().filter(|r| r.per_cpu_frequency());
            if cpu_open
                && freq.clone().next().is_some()
                && heading(ui, "Частоты логических CPU", ACCENT, h)
            {
                for r in freq {
                    reading_row(ui, r, ACCENT, false, h, compact);
                }
            }
        });
}

fn disk_table(ui: &mut Ui, s: &Snapshot, h: f32) {
    use crate::metrics::MetricKind::{DiskActive, IoRead, IoWrite};
    for device in std::iter::once(None).chain(s.devices.iter().map(Some)) {
        let r = band(ui, h * 0.83, if device.is_some() { PANEL } else { LINE });
        if !ui.is_rect_visible(r) {
            continue;
        }
        let col = |i: usize| {
            Rect::from_min_size(
                r.min + vec2(i as f32 * r.width() / 4., 0.),
                vec2(r.width() / 4. - 4., r.height()),
            )
        };
        let color = if device.is_some() { TEXT } else { MUTED };
        cell(
            ui,
            col(0),
            device.map_or("Устройство", |d| &d.name),
            false,
            14.,
            color,
        );
        for (i, (kind, title)) in [
            (IoRead, "Чтение"),
            (IoWrite, "Запись"),
            (DiskActive, "Активность"),
        ]
        .into_iter()
        .enumerate()
        {
            let label = device.map_or_else(
                || title.into(),
                |d| kind.format(d.metrics.get(&kind).copied()),
            );
            cell(ui, col(i + 1), &label, true, 14., color);
        }
        if let Some(d) = device {
            ui.interact(r, ui.scope_id().with(("disk", &d.id)), Sense::hover())
                .on_hover_text(format!("{}\n{}", d.name, d.id));
        }
    }
}

fn collapsed(ui: &Ui, title: &str) -> bool {
    ui.data(|d| {
        d.get_temp(egui::Id::unique(("sensor-group", title)))
            .unwrap_or(false)
    })
}

fn heading(ui: &mut Ui, title: &str, color: Color32, h: f32) -> bool {
    let r = band(ui, h * 0.86, ui.visuals().panel_fill);
    let full = r.expand2(vec2(12., 0.));
    let id = egui::Id::unique(("sensor-group", title));
    let mut open = !collapsed(ui, title);
    let response = ui
        .interact(full, id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_temp(id, !open));
        ui.request_repaint();
    }
    if response.hovered() {
        ui.painter().rect_filled(full, 0, LINE);
    }
    ui.painter()
        .vline(r.left() - 10., r.shrink(5.).y_range(), (3., color));
    let c = r.left_center() + vec2(5., 0.);
    let points = if open {
        vec![c + vec2(-5., -3.), c + vec2(5., -3.), c + vec2(0., 4.)]
    } else {
        vec![c + vec2(-3., -5.), c + vec2(-3., 5.), c + vec2(4., 0.)]
    };
    ui.painter().add(egui::Shape::convex_polygon(
        points,
        color,
        egui::Stroke::NONE,
    ));
    cell(
        ui,
        r.with_min_x(r.left() + 18.),
        title,
        false,
        if h < 40. { 14. } else { 16. },
        color,
    );
    open
}

fn reading_row(ui: &mut Ui, r: &Reading, color: Color32, warning: bool, h: f32, compact: bool) {
    let rect = band(ui, h, PANEL);
    if ui.is_rect_visible(rect) {
        columns(ui, rect, Some(r), color, warning, compact);
        ui.painter()
            .hline(rect.x_range(), rect.bottom(), (1., LINE));
        ui.interact(rect, ui.scope_id().with(&r.id), Sense::hover())
            .on_hover_text(format!(
                "{}\n{}\n{}\nЗамеров: {}",
                r.label,
                r.id,
                r.source,
                r.trend.len()
            ));
    }
    if let Some(active) = r.throttled {
        if active {
            ui.colored_label(AMBER, "Тепловой троттлинг активен");
        } else {
            ui.weak("Тепловой троттлинг неактивен");
        }
    }
}

fn columns(ui: &Ui, r: Rect, row: Option<&Reading>, color: Color32, warning: bool, compact: bool) {
    let size = if compact { 13. } else { 15. };
    let part = |a: f32, b: f32| {
        Rect::from_min_max(
            pos2(r.left() + a * r.width(), r.top()),
            pos2(r.left() + b * r.width() - 4., r.bottom()),
        )
    };
    cell(
        ui,
        part(0., 0.26),
        row.map_or("Датчик", |r| &r.label),
        false,
        size,
        if row.is_some() { TEXT } else { MUTED },
    );
    let mut labels = ["Сейчас", "Мин.", "Среднее", "Макс."].map(str::to_owned);
    let chart = part(0.835, 1.).shrink2(vec2(0., 8.));
    if let Some(row) = row {
        let (current, u) = row.measurement();
        let precision = match u {
            "В" => 3,
            "МГц" | "раз" | "об/мин" => 0,
            _ => 1,
        };
        let t = &row.trend;
        labels = std::array::from_fn(|_| "—".into());
        if let Some(v) = current {
            labels[0] = format!("{v:.precision$} {u}");
        }
        if !t.is_empty() {
            let min = t.iter().copied().fold(f64::INFINITY, f64::min);
            let max = t.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            for (label, v) in
                labels[1..]
                    .iter_mut()
                    .zip([min, t.iter().sum::<f64>() / t.len() as f64, max])
            {
                *label = format!("{v:.precision$}");
            }
            draw(ui, chart, t, color, min, max);
        }
    } else {
        cell(ui, chart, "График", true, size, MUTED);
    }
    for (i, (a, b)) in [(0.26, 0.435), (0.44, 0.55), (0.555, 0.69), (0.695, 0.815)]
        .into_iter()
        .enumerate()
    {
        let c = if i != 0 || row.is_none() {
            MUTED
        } else if warning {
            Color32::LIGHT_RED
        } else {
            TEXT
        };
        cell(ui, part(a, b), &labels[i], true, size, c);
    }
}

impl Comparison {
    fn show(&mut self, ui: &mut Ui, rows: &[&Reading], units: &[&'static str]) {
        ui.horizontal_wrapped(|ui| {
            for &unit in units {
                if ui.selectable_label(self.unit == unit, unit).clicked() && unit != self.unit {
                    self.choose(unit, rows);
                }
            }
            ui.weak("До 4 датчиков с одинаковыми единицами · последние 60 замеров");
        });
        let lines: Vec<_> = self
            .selected
            .iter()
            .filter_map(|id| rows.iter().find(|r| r.id == *id))
            .collect();
        let values = lines.iter().flat_map(|r| r.trend.iter().copied());
        let min = values.clone().fold(f64::INFINITY, f64::min);
        let max = values.fold(f64::NEG_INFINITY, f64::max);
        let h = ui.available_height() * 0.48;
        let r = band(ui, h, PANEL);
        if lines.is_empty() {
            cell(
                ui,
                r,
                if units.is_empty() {
                    "Нет доступных замеров"
                } else {
                    "Добавьте датчик из списка ниже"
                },
                false,
                16.,
                MUTED,
            );
        } else {
            let pad = ((max - min) * 0.1).max(0.1);
            let (lo, hi) = (min - pad, max + pad);
            let area = Rect::from_min_max(r.min + vec2(104., 18.), r.max - vec2(8., 30.));
            for i in 0..=4 {
                let f = i as f32 / 4.;
                let y = area.bottom() - area.height() * f;
                ui.painter().hline(area.x_range(), y, (1., LINE));
                let v = lo + (hi - lo) * f as f64;
                cell(
                    ui,
                    Rect::from_center_size(pos2(r.left() + 45., y), vec2(90., 20.)),
                    &format!("{v:.2} {}", self.unit),
                    true,
                    13.,
                    MUTED,
                );
            }
            for (i, r) in lines.iter().enumerate() {
                draw(ui, area, &r.trend, COLORS[i], lo, hi);
            }
            cell(
                ui,
                Rect::from_min_max(pos2(area.left(), area.bottom()), r.max),
                "59 замеров назад",
                false,
                13.,
                MUTED,
            );
            cell(
                ui,
                Rect::from_min_max(pos2(area.left(), area.bottom()), r.max),
                "Сейчас",
                true,
                13.,
                MUTED,
            );
        }
        ui.heading(format!("На графике: {} из 4", self.selected.len()));
        ScrollArea::vertical()
            .id_salt(("sensor-options", self.unit))
            .show(ui, |ui| {
                for r in rows
                    .iter()
                    .filter(|r| r.measurement().1 == self.unit && !r.trend.is_empty())
                {
                    let index = self.selected.iter().position(|id| *id == r.id);
                    let c = index.map_or(MUTED, |i| COLORS[i]);
                    ui.horizontal(|ui| {
                        let w = ui.available_width();
                        let (area, response) =
                            ui.allocate_exact_size(vec2(w * 0.42, 32.), Sense::hover());
                        ui.painter()
                            .circle_filled(area.left_center() + vec2(6., 0.), 4., c);
                        cell(
                            ui,
                            Rect::from_min_max(area.min + vec2(20., 0.), area.max),
                            &r.label,
                            false,
                            15.,
                            TEXT,
                        );
                        response.on_hover_text(format!("{}\n{}\n{}", r.label, r.id, r.source));
                        if let Some(v) = r.measurement().0 {
                            ui.label(format!("{v:.2} {}", self.unit));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if let Some(i) = index {
                                if ui.button("Убрать").clicked() {
                                    self.selected.remove(i);
                                }
                                ui.colored_label(c, "На графике");
                            } else if ui
                                .add_enabled(self.selected.len() < 4, egui::Button::new("Добавить"))
                                .clicked()
                            {
                                self.selected.push(r.id.clone());
                            }
                        });
                    });
                }
            });
    }
}

fn draw(ui: &Ui, rect: Rect, values: &[f64], color: Color32, min: f64, max: f64) {
    let points: Vec<_> = values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let y = if max > min {
                (v - min) / (max - min)
            } else {
                0.5
            };
            pos2(
                rect.right() - (values.len() - 1 - i) as f32 * rect.width() / 59.,
                rect.bottom() - y as f32 * rect.height(),
            )
        })
        .collect();
    if let [pt] = points.as_slice() {
        ui.painter().circle_filled(*pt, 2., color);
    } else {
        ui.painter().add(egui::Shape::line(points, (1.6, color)));
    }
}

#[test]
fn compact_sensor_table_and_sixteen_cpu_rows_are_visible_without_clicks() {
    use egui::{Context, Pos2, RawInput, Shape};
    let ctx = Context::default();
    super::configure(&ctx);
    let now = Instant::now();
    let mut s = Snapshot {
        updated_at: Some(now),
        sample_seconds: 2.,
        logical_cpus: vec![Some(40.); 16],
        ..Default::default()
    };
    s.thermal.updated_at = Some(now);
    for (i, (group, name)) in GROUPS[..4].iter().enumerate() {
        for j in 0..[3, 3, 2, 2][i] {
            s.thermal.readings.push(Reading {
                group: *group,
                label: format!("{name} {j}"),
                id: format!("{i}:{j}"),
                celsius: Some(43.),
                trend: vec![43.].into(),
                ..Default::default()
            });
        }
    }
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(828., 540.))),
            ..Default::default()
        },
        |ui| {
            show(ui, &s, &AlertConfig::default());
        },
    );
    output.textures_delta.clear();
    let locate = |label: &str| {
        output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                Shape::Text(t)
                    if t.galley.text() == label
                        && shape.clip_rect.contains(t.pos)
                        && shape.clip_rect.contains(t.pos + t.galley.size()) =>
                {
                    Some(t.pos)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("not visible: {label}"))
    };
    let mut y = 0.;
    for i in 0..16 {
        let pos = locate(&format!("CPU {i}"));
        assert!(pos.x > 550. && pos.y > y);
        y = pos.y;
    }
    for (_, title) in &GROUPS[..4] {
        assert!(locate(title).x < 100.);
    }
    locate("Накопители 1");
}

#[test]
fn collapsing_cpu_hides_all_cpu_sections_and_restores_them() {
    let ctx = egui::Context::default();
    super::configure(&ctx);
    let mut s = Snapshot {
        logical_cpus: vec![Some(42.)],
        ..Default::default()
    };
    s.thermal.updated_at = Some(Instant::now());
    s.thermal.readings.push(Reading {
        group: Group::Cpu,
        id: "cpufreq:0".into(),
        label: "Frequency".into(),
        ..Default::default()
    });
    let frame = |events| {
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(828., 540.))),
                events,
                ..Default::default()
            },
            |ui| show(ui, &s, &AlertConfig::default()),
        );
        out.textures_delta.clear();
        out.shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(t) => {
                    Some((t.galley.text().to_owned(), t.pos + t.galley.size() * 0.5))
                }
                _ => None,
            })
            .collect::<std::collections::HashMap<_, _>>()
    };
    let pos = frame(vec![])["Процессор"];
    for open in [false, true] {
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
        let screen = frame(vec![]);
        assert!(screen.contains_key("Процессор") && screen.contains_key("Видеокарта"));
        for label in ["CPU 0", "Частоты логических CPU", "Frequency"] {
            assert_eq!(screen.contains_key(label), open, "{label}");
        }
    }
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

#[test]
fn changing_sensor_unit_or_losing_a_channel_drops_incompatible_lines() {
    let mut c = Comparison::default();
    let mut a = Reading {
        id: "a".into(),
        celsius: Some(35.),
        trend: vec![35.].into(),
        ..Default::default()
    };
    let b = Reading {
        id: "b".into(),
        extra: Some((34., "%")),
        trend: vec![34.].into(),
        ..Default::default()
    };
    c.choose("°C", &[&a, &b]);
    assert_eq!(c.selected, ["a"]);
    a.extra = Some((123., "МГц"));
    c.reconcile(&[&a, &b]);
    assert!(c.selected.is_empty());
    c.choose("%", &[&a, &b]);
    assert_eq!(c.selected, ["b"]);
    c.reconcile(&[&a]);
    assert!(c.selected.is_empty());
}
