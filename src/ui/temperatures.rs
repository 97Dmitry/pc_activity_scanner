use super::{ACCENT, AMBER, COLORS, LINE, MUTED, PANEL, TEXT, cell, format_pct};
use crate::{
    alerts::AlertConfig,
    metrics::DeviceRow,
    model::{Snapshot, logical_cpu_average},
    thermal::{FRESH_FOR, TREND_LIMIT, ThermalGroup as Group, ThermalReading as Reading},
};
use eframe::egui::{self, Color32, Rect, RichText, ScrollArea, Sense, Ui, pos2, vec2};
use std::time::{Duration, Instant};

mod comparison;
mod processor;
#[cfg(test)]
mod tests;
use comparison::Comparison;

const CPU_TITLE: &str = "Процессор";
const CPU_DETAILS: &str = "Ядра и датчики";
const FREQUENCY_TITLE: &str = "Частоты логических CPU";
const GPU_DETAILS: &str = "Другие датчики GPU";
const STORAGE_TITLE: &str = "Накопители";
const ACTIVITY_TITLE: &str = "Активность накопителей";
const GROUPS: [(Group, &str); 8] = [
    (Group::Cpu, CPU_TITLE),
    (Group::Gpu, "Видеокарта"),
    (Group::Memory, "Оперативная память"),
    (Group::Storage, STORAGE_TITLE),
    (Group::Board, "Материнская плата"),
    (Group::Other, "Другие датчики"),
    (Group::Zones, "Температурные зоны"),
    (Group::Events, "Срабатывания термозащиты CPU"),
];

#[derive(Clone, Default)]
struct Sensors {
    search: String,
    comparison: Comparison,
    cpu: processor::State,
    gpu_details: bool,
}

struct Readings<'a> {
    snapshot: &'a Snapshot,
    rows: Vec<&'a Reading>,
    now: Instant,
    live: bool,
    compact: bool,
    row_height: f32,
}

impl Readings<'_> {
    fn valid_cpu_interval(&self) -> bool {
        self.live && self.snapshot.sample_seconds > 0. && self.snapshot.sample_seconds <= 15.
    }

    fn thread_load(&self, index: usize) -> Option<f32> {
        self.snapshot
            .logical_cpus
            .get(index)?
            .filter(|v| self.valid_cpu_interval() && (0.0..=100.).contains(v))
    }
}

pub fn landing(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Sensors>(egui::Id::unique("sensors"))
            .comparison
            .open = false
    });
}

// No collector repaint is guaranteed while paused. Each clock has its own
// deadline, and a sample at exactly FRESH_FOR is still valid.
fn live_until(ui: &Ui, at: Option<Instant>, now: Instant) -> bool {
    let Some(left) = at.and_then(|at| FRESH_FOR.checked_sub(now.saturating_duration_since(at)))
    else {
        return false;
    };
    ui.ctx()
        .request_repaint_after(left + Duration::from_millis(1));
    true
}

fn search_field(ui: &mut Ui, query: &mut String) -> bool {
    let clear = !query.is_empty();
    let width = (ui.available_width() - if clear { 56. } else { 20. }).clamp(85., 315.);
    let search = ui.add(
        egui::TextEdit::singleline(query)
            .hint_text(if width < 235. {
                "Поиск · Ctrl+F"
            } else {
                "Датчик, ID, источник · Ctrl+F"
            })
            .desired_width(width)
            .char_limit(128)
            .margin(egui::Margin::symmetric(9, 6)),
    );
    if ui.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::F)) {
        search.request_focus();
    }
    if clear && ui.button("×").on_hover_text("Очистить поиск").clicked() {
        query.clear();
        search.request_focus();
        return true;
    }
    search.changed()
}

fn matches(query: &str, fields: &[&str]) -> bool {
    query.is_empty()
        || fields
            .iter()
            .any(|text| text.to_lowercase().contains(query))
}

fn matches_reading(query: &str, r: &Reading, brand: &str) -> bool {
    let alias = match r.group {
        Group::Cpu => "CPU",
        Group::Gpu => "GPU",
        Group::Memory => "RAM",
        _ => "",
    };
    matches(
        query,
        &[&r.label, &r.id, &r.source, r.measurement().1, alias],
    ) || (r.per_cpu_frequency() && matches(query, &[FREQUENCY_TITLE]))
        || (r.group == Group::Cpu && matches(query, &[brand, CPU_DETAILS]))
        || (r.group == Group::Gpu && matches(query, &[GPU_DETAILS]))
        || GROUPS
            .iter()
            .any(|(group, title)| r.group == *group && matches(query, &[title]))
}

pub fn show(ui: &mut Ui, s: &Snapshot, alerts: &AlertConfig) {
    show_at(ui, s, alerts, Instant::now());
}

fn show_at(ui: &mut Ui, s: &Snapshot, alerts: &AlertConfig, now: Instant) {
    let t = &s.thermal;
    let fresh = live_until(ui, t.updated_at, now);
    let live = live_until(ui, s.updated_at, now);
    let compact = ui.available_height() < 660. || ui.available_width() < 960.;
    let key = egui::Id::unique("sensors");
    let mut state = ui.data(|d| d.get_temp::<Sensors>(key).unwrap_or_default());
    let compare = &mut state.comparison;
    let mut rows: Vec<_> = Vec::new();
    if fresh {
        rows.extend(t.readings.iter().chain(&s.host_trends));
        // Expiry during pause hides old values without forgetting the selection.
        compare.reconcile(&rows);
        if !live {
            rows.truncate(t.readings.len());
        }
        // PDH and sysfs both return logical CPUs in arbitrary order.
        rows.sort_by_key(|r| (r.per_cpu_frequency(), r.frequency_cpu().unwrap_or(u32::MAX)));
    }
    let mut units = Vec::new();
    for r in &rows {
        let u = r.measurement().1;
        if !r.trend.is_empty() && !units.contains(&u) {
            units.push(u);
        }
    }
    units.sort_unstable_by_key(|&unit| (unit != "°C", unit));
    let mut reset_scroll = false;
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(if compare.open {
                "Сравнение датчиков"
            } else {
                "Датчики"
            })
            .strong()
            .size(if compact { 24. } else { 30. }),
        );
        match t.updated_at {
            None => {
                ui.weak("Ждём первый замер");
            }
            Some(_) if !fresh => {
                ui.colored_label(AMBER, "Показания устарели");
            }
            Some(_) if !t.readings.iter().any(|r| r.celsius.is_some()) => {
                ui.weak("Температуры недоступны").on_hover_text(&t.status);
            }
            Some(at) => {
                let age = now.saturating_duration_since(at);
                ui.weak(format!("Обновлено {} с назад", age.as_secs()));
                ui.ctx().request_repaint_after(Duration::from_secs(age.as_secs() + 1) - age);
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
                    compare.choose(units[0], &rows);
                }
            }
            ui.menu_button("Источники", |ui| {
                ui.set_width(340.);
                ui.label(&t.status);
                ui.label(&s.disk_status);
                ui.weak(format!("Статистика за последние {TREND_LIMIT} последовательных замеров. После пропуска отсчёт начинается заново."));
            });
            if !compare.open {
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add_space((ui.available_width() - 360.).max(0.));
                    reset_scroll = search_field(ui, &mut state.search);
                });
            }
        });
    });
    ui.add_space(if compact { 4. } else { 14. });
    if compare.open {
        compare.show(ui, &rows, &units, &s.cpu.brand);
    } else {
        let height = ui.available_height();
        // Budget for four group headings, twelve overview rows (including
        // both expanders), the column header and a thermal status line.
        let row_height = (height / 18.)
            .floor()
            .clamp(28., if compact { 38. } else { 42. });
        let data = Readings {
            snapshot: s,
            rows,
            now,
            live,
            compact: row_height < 40.,
            row_height,
        };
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
            let hovered = ui
                .allocate_ui_with_layout(vec2(main_width, height), vertical, |ui| {
                    table(ui, &data, alerts, &mut state, reset_scroll)
                })
                .inner;
            if show_cores {
                ui.allocate_ui_with_layout(vec2(side, height), vertical, |ui| {
                    threads(ui, &data, hovered)
                });
            }
        });
    }
    ui.data_mut(|d| d.insert_temp(key, state));
}

fn band(ui: &mut Ui, h: f32, color: Color32) -> Rect {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    ui.painter().rect_filled(r, 0, color);
    r.shrink2(vec2(12., 0.))
}

fn threads(ui: &mut Ui, data: &Readings<'_>, hovered: Option<usize>) {
    let s = data.snapshot;
    let compact = data.compact;
    let highlighted = hovered.and_then(|i| s.cpu.cores.get(i));
    ui.spacing_mut().item_spacing.y = 0.;
    let r = band(ui, if compact { 30. } else { 40. }, LINE);
    let size = if compact { 13. } else { 15. };
    let valid = data.valid_cpu_interval();
    let n = s.logical_cpus.len();
    let count = s.logical_cpu_count;
    let title = if n < count {
        format!("CPU · {n} из {count}")
    } else {
        format!("Потоки CPU · {count}")
    };
    let mean = if valid && n == count {
        logical_cpu_average(&s.logical_cpus)
    } else {
        None
    };
    let mut name = r;
    name.max.x -= 84.;
    cell(ui, name, &title, false, size, TEXT);
    cell(
        ui,
        r.with_min_x(name.right() + 4.),
        &format!("Ср. {}", format_pct(mean)),
        true,
        size,
        if mean.is_some() { ACCENT } else { MUTED },
    );
    ui.interact(r, ui.scope_id().with("cpu-mean"), Sense::hover())
        .on_hover_ui(|ui| {
            ui.label(format!("Среднее по логическим CPU: {}", format_pct(mean)));
            let total = (valid && s.cpu_pct.is_finite()).then_some(s.cpu_pct);
            ui.label(format!("Общая загрузка CPU: {}", format_pct(total)));
            ui.weak("Потоки обновляются с каждым замером системы.");
        });
    let h = ((ui.available_height() - 2.) / 16.).clamp(23., 48.);
    if n == 0 {
        ui.weak("Нет данных по потокам");
        return;
    }
    ScrollArea::vertical()
        .id_salt("logical-cpu")
        .auto_shrink([false, false])
        .show_rows(ui, h, n, |ui, range| {
            for i in range {
                let background = if highlighted.is_some_and(|c| c.threads.contains(&i)) {
                    ui.visuals().selection.bg_fill
                } else {
                    PANEL
                };
                let r = band(ui, h, background);
                let id = s.cpu.logical_ids.get(i).copied().unwrap_or(i as u32);
                cell(ui, r, &format!("CPU {id}"), false, size, TEXT);
                let v = data.thread_load(i);
                let bar = Rect::from_center_size(
                    r.center() + vec2(7., 0.),
                    vec2((r.width() - if n > 999 { 124. } else { 108. }).max(20.), 7.),
                );
                let color = usage_bar(ui, bar, v);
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

fn usage_bar(ui: &Ui, bar: Rect, usage: Option<f32>) -> Color32 {
    let color = match usage {
        None => MUTED,
        Some(v) if v >= 80. => AMBER,
        Some(_) => ACCENT,
    };
    ui.painter().rect_filled(bar, 4, LINE);
    if let Some(value) = usage.filter(|v| *v > 0.) {
        ui.painter().rect_filled(
            Rect::from_min_size(bar.min, vec2(bar.width() * value / 100., bar.height())),
            4,
            color,
        );
    }
    color
}

fn threshold(alerts: &AlertConfig, group: Group) -> Option<f64> {
    alerts
        .rules
        .iter()
        .filter(|rule| alerts.enabled && rule.enabled && rule.metric.group() == Some(group))
        .map(|rule| rule.threshold)
        .reduce(f64::min)
}

fn empty_message(data: &Readings<'_>, searching: bool) -> &'static str {
    let t = &data.snapshot.thermal;
    if t.updated_at.is_none() {
        "Ожидание первого замера"
    } else if !t.fresh(data.now) {
        "Показания устарели"
    } else if searching {
        "Совпадений нет. Измените или очистите поиск."
    } else {
        "Нет доступных показаний"
    }
}

fn table(
    ui: &mut Ui,
    data: &Readings<'_>,
    alerts: &AlertConfig,
    state: &mut Sensors,
    reset: bool,
) -> Option<usize> {
    let s = data.snapshot;
    let compact = data.compact;
    let query = state.search.trim().to_lowercase();
    let searching = !query.is_empty();
    // Filtering and collapsing groups must not shift peaks on the time axis.
    let samples = data.rows.iter().map(|r| r.trend.len()).max().unwrap_or(0);
    let rows: Vec<_> = data
        .rows
        .iter()
        .copied()
        .filter(|r| matches_reading(&query, r, &s.cpu.brand))
        .collect();
    let devices: Vec<_> = s
        .devices
        .iter()
        .filter(|d| data.live && matches(&query, &[&d.name, &d.id, STORAGE_TITLE, ACTIVITY_TITLE]))
        .collect();
    ui.spacing_mut().item_spacing.y = 0.;
    let h = data.row_height;
    let header = band(ui, if compact { 30. } else { 40. }, LINE);
    columns(ui, header, None, MUTED, false, compact);
    if searching && rows.is_empty() && devices.is_empty() {
        let r = band(ui, h, PANEL);
        cell(ui, r, empty_message(data, true), false, 14., MUTED);
        return None;
    }
    let mut scroll = ScrollArea::vertical()
        .id_salt("sensor-rows")
        .auto_shrink([false, false]);
    if reset {
        scroll = scroll.vertical_scroll_offset(0.);
    }
    let mut hovered = None;
    scroll.show(ui, |ui| {
        let mut cpu_open = true;
        let mut storage_open = true;
        for (i, (group, name)) in GROUPS.into_iter().enumerate() {
            if group == Group::Events && !cpu_open {
                continue;
            }
            let readings: Vec<_> = rows.iter().copied().filter(|r| r.group == group).collect();
            if (i >= 4 || searching)
                && readings.is_empty()
                && (group != Group::Storage || devices.is_empty())
            {
                continue;
            }
            let color = COLORS[i % 4];
            let limit = threshold(alerts, group);
            let peak = s
                .thermal
                .hottest_reading(group, data.now)
                .map(|(reading, value)| Peak {
                    reading,
                    value,
                    limit,
                });
            let brand = if group == Group::Cpu {
                s.cpu.brand.as_str()
            } else {
                ""
            };
            if !heading(ui, name, color, h, searching, peak, brand) {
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
            if readings.is_empty() && group == Group::Storage && !devices.is_empty() {
                disk_table(ui, &devices, h);
                continue;
            }
            if readings.is_empty() && !(group == Group::Cpu && processor::waiting_for_load(data)) {
                let r = band(ui, h, PANEL);
                cell(ui, r, empty_message(data, false), false, 14., MUTED);
            }
            let mut row = |ui: &mut Ui, reading: &Reading| {
                let warning = reading
                    .celsius
                    .zip(limit)
                    .is_some_and(|(value, limit)| value >= limit);
                reading_row(
                    ui,
                    reading,
                    color,
                    warning,
                    h,
                    samples,
                    &mut state.comparison,
                );
            };
            match group {
                Group::Cpu if !searching => {
                    hovered = processor::show(ui, data, &readings, limit, &mut state.cpu, row);
                }
                Group::Gpu if !searching && readings.len() > 4 => {
                    gpu_section(ui, readings, h, &mut state.gpu_details, row);
                }
                _ => {
                    for reading in readings {
                        row(ui, reading);
                    }
                }
            }
        }
        if storage_open
            && !devices.is_empty()
            && rows.iter().any(|r| r.group == Group::Storage)
            && heading(ui, ACTIVITY_TITLE, AMBER, h, searching, None, "")
        {
            disk_table(ui, &devices, h);
        }
    });
    hovered
}

fn gpu_section(
    ui: &mut Ui,
    mut readings: Vec<&Reading>,
    h: f32,
    open: &mut bool,
    mut row: impl FnMut(&mut Ui, &Reading),
) {
    // Keep all thermal flags visible. Prefer vendor temperatures and loads
    // over WDDM on hybrid laptops, without guessing which adapters correspond.
    readings.sort_by_key(|r| {
        if r.throttled.is_some() {
            0
        } else if r.gpu_load {
            1
        } else if r.celsius.is_some() {
            2 + u8::from(r.id.starts_with("wddm:"))
        } else {
            4
        }
    });
    let primary = readings
        .iter()
        .enumerate()
        .take_while(|(i, r)| {
            r.throttled.is_some() || (*i < 4 && (r.gpu_load || r.celsius.is_some()))
        })
        .count()
        .max(1);
    let (summary, extra) = readings.split_at_mut(primary);
    summary.sort_by_key(|r| r.gpu_load);
    for r in summary {
        row(ui, r);
    }
    if !extra.is_empty()
        && details(
            ui,
            GPU_DETAILS,
            &extra.len().to_string(),
            COLORS[1],
            h,
            open,
        )
    {
        for r in extra {
            row(ui, r);
        }
    }
}

fn disk_table(ui: &mut Ui, devices: &[&DeviceRow], h: f32) {
    use crate::metrics::MetricKind::{DiskActive, IoRead, IoWrite};
    for device in std::iter::once(None).chain(devices.iter().copied().map(Some)) {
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

struct Peak<'a> {
    reading: &'a Reading,
    value: f64,
    limit: Option<f64>,
}

fn triangle(ui: &Ui, r: Rect, open: bool, color: Color32) {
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
}

fn details(ui: &mut Ui, title: &str, hint: &str, color: Color32, h: f32, open: &mut bool) -> bool {
    let r = band(ui, h, ui.visuals().extreme_bg_color);
    let full = r.expand2(vec2(12., 0.));
    let response = ui
        .interact(full, ui.scope_id().with(title), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    if response.clicked() {
        *open = !*open;
    }
    if response.hovered() || response.has_focus() {
        ui.painter()
            .rect_filled(full, 0, ui.visuals().widgets.hovered.bg_fill);
    }
    triangle(ui, r, *open, color);
    let size = if h < 40. { 13. } else { 15. };
    cell(ui, r.with_min_x(r.left() + 18.), title, false, size, color);
    cell(ui, r.with_min_x(r.center().x), hint, true, size, TEXT);
    *open
}

fn heading(
    ui: &mut Ui,
    title: &str,
    color: Color32,
    h: f32,
    searching: bool,
    peak: Option<Peak<'_>>,
    brand: &str,
) -> bool {
    let r = band(ui, h * 0.86, ui.visuals().panel_fill);
    let full = r.expand2(vec2(12., 0.));
    let size = if h < 40. { 14. } else { 16. };
    ui.painter()
        .vline(r.left() - 10., r.shrink(5.).y_range(), (3., color));
    if searching {
        // Reveal matches in collapsed groups without overwriting the user's choices.
        cell(ui, r, title, false, size, color);
        if !brand.is_empty() {
            cell(
                ui,
                r.with_min_x(r.left() + 110.),
                processor::short_brand(brand),
                false,
                size,
                TEXT,
            );
        }
        return true;
    }
    let id = egui::Id::unique(("sensor-group", title));
    let mut open = !collapsed(ui, title);
    let response = ui
        .interact(full, id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    if response.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_temp(id, !open));
        ui.request_repaint();
    }
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(full, 0, LINE);
    }
    triangle(ui, r, open, color);
    let mut name = r.with_min_x(r.left() + 18.);
    if let Some(peak) = &peak {
        name.max.x = r.left() + r.width() * if brand.is_empty() { 0.36 } else { 0.46 };
        let mut sensor = r.with_min_x(name.right() + 10.);
        sensor.max.x -= if h < 40. { 150. } else { 172. };
        let warning = peak.limit.is_some_and(|limit| peak.value >= limit);
        cell(ui, sensor, &peak.reading.label, true, size - 1., MUTED);
        cell(
            ui,
            r.with_min_x(sensor.right() + 6.),
            &format!("Макс. сейчас: {:.1} °C", peak.value),
            true,
            size,
            if warning { Color32::LIGHT_RED } else { color },
        );
    }
    if !brand.is_empty() {
        let model = name.with_min_x(name.left() + if h < 40. { 94. } else { 110. });
        name.max.x = model.left() - 6.;
        cell(ui, model, processor::short_brand(brand), false, size, TEXT);
    }
    if !brand.is_empty() || peak.is_some() {
        response.on_hover_ui(|ui| {
            if !brand.is_empty() {
                ui.strong(brand);
            }
            let Some(peak) = peak else { return };
            ui.strong(format!("Максимум сейчас: {:.1} °C", peak.value));
            describe(ui, peak.reading);
            if let Some(limit) = peak.limit {
                ui.label(format!("Подсветка от {limit:.1} °C"));
            }
        });
    }
    cell(ui, name, title, false, size, color);
    open
}

fn describe(ui: &mut Ui, r: &Reading) {
    ui.label(&r.label);
    if r.id == "host:cpu" {
        ui.weak("Загрузка на момент опроса датчиков. Значения по ядрам и потокам могут обновляться чаще.");
    } else if r.group == Group::Cpu && r.id.starts_with("adl:") {
        ui.label("Показание процессора передаёт драйвер Radeon.");
        if r.measurement().1 == "МГц" {
            ui.weak("AMD сообщает одну частоту CPU. Средняя частота рассчитывается по потокам ОС.");
        }
    }
    ui.label(&r.source);
    ui.weak(&r.id);
    ui.weak(format!("Замеров: {}", r.trend.len()));
}

fn reading_row(
    ui: &mut Ui,
    r: &Reading,
    color: Color32,
    warning: bool,
    h: f32,
    samples: usize,
    compare: &mut Comparison,
) {
    let rect = band(ui, h + if r.throttled.is_some() { 19. } else { 0. }, PANEL);
    if ui.is_rect_visible(rect) {
        let full = rect.expand2(vec2(12., 0.));
        let mut values = rect;
        values.max.y = values.top() + h;
        let available = !r.trend.is_empty();
        let selected = compare.index(r);
        let response = ui.interact(
            full,
            ui.scope_id()
                .with((&r.id, &r.label, &r.source, r.measurement().1)),
            if available {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        if available && (response.hovered() || response.has_focus()) {
            ui.painter()
                .rect_filled(full, 0, ui.visuals().faint_bg_color);
        }
        if let Some(slot) = selected {
            ui.painter()
                .circle_filled(values.left_center() - vec2(6., 0.), 3.5, COLORS[slot]);
        }
        columns(
            ui,
            values,
            Some((r, samples)),
            selected.map_or(color, |i| COLORS[i]),
            warning,
            h < 40.,
        );
        if let Some(active) = r.throttled {
            let (text, color) = if active {
                ("Тепловой троттлинг активен", AMBER)
            } else {
                ("Тепловой троттлинг неактивен", MUTED)
            };
            let status = Rect::from_min_max(pos2(rect.left(), values.bottom() - 6.), rect.max);
            cell(ui, status, text, false, 13., color);
        }
        ui.painter()
            .hline(rect.x_range(), rect.bottom(), (1., LINE));
        let response = response.on_hover_ui(|ui| {
            describe(ui, r);
            if available {
                ui.colored_label(ACCENT, compare.action(r));
            }
        });
        if available {
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &r.label));
            if response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                compare.open_reading(r);
                ui.request_repaint();
            }
        }
    }
}

fn precision(unit: &str) -> usize {
    match unit {
        "В" => 3,
        "МГц" | "раз" | "об/мин" => 0,
        _ => 1,
    }
}

fn columns(
    ui: &Ui,
    r: Rect,
    row: Option<(&Reading, usize)>,
    color: Color32,
    warning: bool,
    compact: bool,
) {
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
        row.map_or("Датчик", |(r, _)| &r.label),
        false,
        size,
        if row.is_some() { TEXT } else { MUTED },
    );
    let mut labels = ["Сейчас", "Мин.", "Среднее", "Макс."].map(str::to_owned);
    let chart = part(0.835, 1.).shrink2(vec2(0., 8.));
    if let Some((row, samples)) = row {
        let (current, u) = row.measurement();
        let precision = precision(u);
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
            comparison::sparkline(ui, chart, t, samples, color, min, max);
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
