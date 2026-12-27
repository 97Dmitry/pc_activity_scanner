use super::{
    COLORS, GROUPS, Group, LINE, MUTED, PANEL, Reading, TEXT, band, cell, describe,
    matches_reading, precision, processor, search_field,
};
use eframe::egui::{self, Color32, Rect, ScrollArea, Sense, Ui, pos2, vec2};

#[derive(Clone)]
struct Channel {
    id: String,
    label: String,
    source: String,
    group: Group,
    core: Option<crate::cpu::CoreId>,
}

impl Channel {
    fn matches(&self, r: &Reading) -> bool {
        self.id == r.id
            && self.label == r.label
            && self.source == r.source
            && self.group == r.group
            && self.core == r.core
    }
}

#[derive(Clone, Default)]
pub(super) struct Comparison {
    pub(super) open: bool,
    pub(super) unit: &'static str,
    // A slot owns its color. Removing a line leaves all other slots intact.
    selected: [Option<Channel>; COLORS.len()],
    search: String,
}

impl Comparison {
    fn switch(&mut self, unit: &'static str) {
        self.unit = unit;
        self.selected.fill(None);
        self.search.clear();
    }

    pub(super) fn choose(&mut self, unit: &'static str, rows: &[&Reading]) {
        self.switch(unit);
        for r in rows.iter().filter(|r| eligible(r, unit)).take(2) {
            self.add(r);
        }
    }

    pub(super) fn reconcile(&mut self, rows: &[&Reading]) {
        for slot in &mut self.selected {
            if let Some(channel) = slot
                && !rows
                    .iter()
                    .any(|r| eligible(r, self.unit) && channel.matches(r))
            {
                *slot = None;
            }
        }
    }

    pub(super) fn index(&self, r: &Reading) -> Option<usize> {
        if !eligible(r, self.unit) {
            return None;
        }
        self.selected
            .iter()
            .position(|slot| slot.as_ref().is_some_and(|c| c.matches(r)))
    }

    fn add(&mut self, r: &Reading) {
        if eligible(r, self.unit)
            && self.index(r).is_none()
            && let Some(slot) = self.selected.iter_mut().find(|slot| slot.is_none())
        {
            *slot = Some(Channel {
                id: r.id.clone(),
                label: r.label.clone(),
                source: r.source.clone(),
                group: r.group,
                core: r.core,
            });
        }
    }

    pub(super) fn action(&self, r: &Reading) -> &'static str {
        if self.index(r).is_some() {
            "На графике · открыть сравнение"
        } else if self.selected.iter().all(Option::is_none) {
            "Открыть график"
        } else if self.unit != r.measurement().1 {
            "Открыть новый график с другой единицей измерения"
        } else if self.selected.iter().all(Option::is_some) {
            "Открыть сравнение · для добавления уберите одну из четырёх линий"
        } else {
            "Добавить на график и открыть сравнение"
        }
    }

    pub(super) fn open_reading(&mut self, r: &Reading) {
        if r.trend.is_empty() {
            return;
        }
        let unit = r.measurement().1;
        if self.unit != unit {
            self.switch(unit);
        }
        self.add(r);
        self.open = true;
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        rows: &[&Reading],
        units: &[&'static str],
        brand: &str,
    ) {
        ui.horizontal_wrapped(|ui| {
            for &unit in units {
                if ui.selectable_label(self.unit == unit, unit).clicked() && unit != self.unit {
                    self.choose(unit, rows);
                }
            }
            ui.weak("До 4 датчиков с одной единицей измерения");
        });
        let lines: Vec<_> = self
            .selected
            .iter()
            .enumerate()
            .filter_map(|(slot, channel)| {
                let channel = channel.as_ref()?;
                let r = rows
                    .iter()
                    .copied()
                    .find(|r| eligible(r, self.unit) && channel.matches(r))?;
                Some((slot, r))
            })
            .collect();
        let r = band(ui, ui.available_height() * 0.46, PANEL);
        if lines.is_empty() {
            let message = if units.is_empty() {
                "Нет доступных замеров".to_owned()
            } else if !units.contains(&self.unit) {
                format!(
                    "Нет показаний в {}. Выберите другую единицу измерения.",
                    self.unit
                )
            } else {
                "Добавьте датчик из списка ниже".to_owned()
            };
            cell(ui, r, &message, false, 16., MUTED);
        } else {
            let age = chart(ui, r, &lines, self.unit);
            for pair in lines.chunks(2) {
                ui.horizontal(|ui| {
                    let gap = ui.spacing().item_spacing.x;
                    let width = (ui.available_width() - gap) * 0.5 - gap - 78.;
                    for &(slot, reading) in pair {
                        let (rect, response) =
                            ui.allocate_exact_size(vec2(width, 32.), Sense::hover());
                        ui.painter().circle_filled(
                            rect.left_center() + vec2(6., 0.),
                            4.,
                            COLORS[slot],
                        );
                        let mut label = rect.with_min_x(rect.left() + 18.);
                        label.max.x -= 106.;
                        cell(ui, label, &reading.label, false, 15., TEXT);
                        let value = value_at(reading, age);
                        cell(
                            ui,
                            rect.with_min_x(label.right() + 4.),
                            &value,
                            true,
                            15.,
                            COLORS[slot],
                        );
                        response.on_hover_ui(|ui| describe(ui, reading));
                        if ui
                            .push_id(("remove", &reading.id), |ui| {
                                ui.add_sized([78., 32.], egui::Button::new("Убрать"))
                                    .clicked()
                            })
                            .inner
                        {
                            self.selected[slot] = None;
                            ui.request_repaint();
                        }
                    }
                });
            }
        }
        if units.contains(&self.unit) {
            self.options(ui, rows, brand);
        }
    }

    fn options(&mut self, ui: &mut Ui, rows: &[&Reading], brand: &str) {
        let count = self.selected.iter().flatten().count();
        let reset = ui
            .horizontal(|ui| {
                ui.heading(format!("На графике: {count} из {}", COLORS.len()));
                ui.add_space((ui.available_width() - 360.).max(0.));
                search_field(ui, &mut self.search)
            })
            .inner;
        let query = self.search.trim().to_lowercase();
        let choices: Vec<_> = rows
            .iter()
            .copied()
            .filter(|r| {
                eligible(r, self.unit)
                    && self.index(r).is_none()
                    && matches_reading(&query, r, brand)
            })
            .collect();
        if choices.is_empty() {
            ui.weak(if query.is_empty() {
                "Все доступные датчики с этой единицей уже на графике."
            } else {
                "Среди остальных датчиков совпадений нет."
            });
            return;
        }
        if count == COLORS.len() {
            ui.weak("Чтобы добавить датчик, уберите одну из линий с графика.");
        }
        let mut scroll = ScrollArea::vertical().id_salt(("sensor-options", self.unit));
        if reset {
            scroll = scroll.vertical_scroll_offset(0.);
        }
        scroll.show_rows(ui, 34., choices.len(), |ui, range| {
            for &r in &choices[range] {
                ui.horizontal(|ui| {
                    let width = ui.available_width() - 130.;
                    let (rect, response) = ui.allocate_exact_size(vec2(width, 34.), Sense::hover());
                    let mut name = rect;
                    name.max.x = rect.left() + rect.width() * 0.45;
                    let mut device = rect.with_min_x(name.right() + 12.);
                    device.max.x -= 112.;
                    let component = if r.group == Group::Cpu && !brand.is_empty() {
                        processor::short_brand(brand)
                    } else {
                        GROUPS
                            .iter()
                            .find(|(group, _)| *group == r.group)
                            .map_or("", |(_, title)| *title)
                    };
                    cell(ui, name, &r.label, false, 15., TEXT);
                    cell(ui, device, component, false, 14., MUTED);
                    cell(
                        ui,
                        rect.with_min_x(device.right() + 4.),
                        &value_at(r, 0),
                        true,
                        15.,
                        TEXT,
                    );
                    response.on_hover_ui(|ui| describe(ui, r));
                    if ui
                        .push_id(("add", &r.id), |ui| {
                            ui.add_enabled(count < COLORS.len(), egui::Button::new("Добавить"))
                                .clicked()
                        })
                        .inner
                    {
                        self.add(r);
                        ui.request_repaint();
                    }
                });
            }
        });
    }
}

fn eligible(r: &Reading, unit: &str) -> bool {
    r.measurement().1 == unit && !r.trend.is_empty()
}

fn value_at(r: &Reading, age: usize) -> String {
    let unit = r.measurement().1;
    let digits = precision(unit);
    r.trend
        .iter()
        .rev()
        .nth(age)
        .map_or_else(|| "—".into(), |v| format!("{v:.digits$} {unit}"))
}

// All trends end at the latest hardware poll. An age is an offset in polls,
// never an estimate of elapsed seconds.
struct Plot {
    area: Rect,
    samples: usize,
    min: f64,
    max: f64,
}

impl Plot {
    fn x(&self, age: usize) -> f32 {
        self.area.right() - age as f32 * self.area.width() / (self.samples - 1).max(1) as f32
    }

    fn age(&self, x: f32) -> usize {
        let fraction = ((self.area.right() - x) / self.area.width()).clamp(0., 1.);
        (fraction * (self.samples - 1) as f32).round() as usize
    }

    fn point(&self, age: usize, value: f64) -> egui::Pos2 {
        let y = if self.max > self.min {
            (value - self.min) / (self.max - self.min)
        } else {
            0.5
        };
        pos2(
            self.x(age),
            self.area.bottom() - y as f32 * self.area.height(),
        )
    }

    fn draw(&self, ui: &Ui, values: &[f64], color: Color32) {
        let points: Vec<_> = values
            .iter()
            .rev()
            .enumerate()
            .map(|(age, &v)| self.point(age, v))
            .collect();
        if let [pt] = points.as_slice() {
            ui.painter().circle_filled(*pt, 2.5, color);
        } else {
            ui.painter().add(egui::Shape::line(points, (1.8, color)));
        }
    }
}

pub(super) fn sparkline(
    ui: &Ui,
    area: Rect,
    values: &[f64],
    samples: usize,
    color: Color32,
    min: f64,
    max: f64,
) {
    Plot {
        area,
        samples,
        min,
        max,
    }
    .draw(ui, values, color);
}

fn chart(ui: &mut Ui, r: Rect, lines: &[(usize, &Reading)], unit: &str) -> usize {
    let samples = lines.iter().map(|(_, r)| r.trend.len()).max().unwrap_or(1);
    let values = lines.iter().flat_map(|(_, r)| r.trend.iter().copied());
    let min = values.clone().fold(f64::INFINITY, f64::min);
    let max = values.fold(f64::NEG_INFINITY, f64::max);
    let digits = precision(unit);
    let pad = ((max - min) * 0.1).max(2. * 10_f64.powi(-(digits as i32)));
    let area = Rect::from_min_max(r.min + vec2(104., 18.), r.max - vec2(8., 30.));
    let plot = Plot {
        area,
        samples,
        min: min - pad,
        max: max + pad,
    };
    let hover = ui
        .interact(
            area.expand(4.),
            ui.scope_id().with("sensor-plot"),
            Sense::hover(),
        )
        .on_hover_cursor(egui::CursorIcon::Crosshair)
        .hover_pos()
        .map(|p| plot.age(p.x));
    let p = ui.painter();
    for i in 0..=4 {
        let f = i as f32 / 4.;
        let y = area.bottom() - area.height() * f;
        p.hline(area.x_range(), y, (1., LINE));
        let v = plot.min + (plot.max - plot.min) * f as f64;
        cell(
            ui,
            Rect::from_center_size(pos2(r.left() + 45., y), vec2(90., 20.)),
            &format!("{v:.digits$} {unit}"),
            true,
            13.,
            MUTED,
        );
    }
    if let Some(age) = hover {
        p.vline(plot.x(age), area.y_range(), (1., MUTED));
    }
    for &(slot, reading) in lines {
        let color = COLORS[slot];
        plot.draw(ui, &reading.trend, color);
        if let Some(age) = hover
            && let Some(&value) = reading.trend.iter().rev().nth(age)
        {
            let point = plot.point(age, value);
            p.circle_filled(point, 6., PANEL);
            p.circle_filled(point, 4., color);
        }
    }
    let axis = Rect::from_min_max(pos2(area.left(), area.bottom()), r.max);
    let label = match hover {
        Some(age) => format!("Замер {} из {samples}", samples - age),
        None if samples == 1 => "Первый замер".into(),
        None => format!("Замеров: {samples} · наведите курсор для сравнения"),
    };
    cell(ui, axis, &label, false, 13., MUTED);
    cell(ui, axis, "Сейчас", true, 13., MUTED);
    hover.unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(id: &str) -> Reading {
        Reading {
            id: id.into(),
            label: id.into(),
            group: Group::Cpu,
            source: "hwmon".into(),
            celsius: Some(42.),
            trend: vec![35., 42.].into(),
            ..Default::default()
        }
    }

    #[test]
    fn selected_lines_keep_their_color_when_a_slot_is_freed_or_reused() {
        let [a, b, c, d, e] = ["a", "b", "c", "d", "e"].map(reading);
        let mut chart = Comparison::default();
        chart.choose("°C", &[&a, &b, &c]);
        assert_eq!(chart.index(&a), Some(0));
        assert_eq!(chart.index(&b), Some(1));
        assert_eq!(chart.index(&c), None);
        for r in [&a, &c, &d, &e] {
            chart.open_reading(r);
        }
        assert_eq!(chart.index(&e), None);
        assert_eq!(chart.index(&d), Some(3));
        chart.reconcile(&[&e, &d, &b, &c]);
        assert_eq!(chart.index(&a), None);
        chart.open_reading(&e);
        assert_eq!(chart.index(&e), Some(0));
        assert_eq!(chart.index(&b), Some(1));
        assert_eq!(chart.index(&c), Some(2));
        assert_eq!(chart.index(&d), Some(3));
    }

    #[test]
    fn changing_sensor_unit_or_losing_a_channel_drops_incompatible_lines() {
        let mut chart = Comparison::default();
        let a = reading("a");
        let b = Reading {
            extra: Some((34., "%")),
            trend: vec![34.].into(),
            ..reading("b")
        };
        for changed in [
            Reading {
                extra: Some((123., "МГц")),
                ..a.clone()
            },
            Reading {
                source: "other".into(),
                ..a.clone()
            },
            Reading {
                label: "other".into(),
                ..a.clone()
            },
            Reading {
                group: Group::Zones,
                ..a.clone()
            },
            Reading {
                core: Some(crate::cpu::CoreId {
                    package: 0,
                    number: 1,
                }),
                ..a.clone()
            },
            Reading {
                trend: Default::default(),
                ..a.clone()
            },
        ] {
            chart.choose("°C", &[&a, &b]);
            assert_eq!(chart.index(&a), Some(0));
            chart.reconcile(&[&changed, &b]);
            assert!(chart.selected.iter().all(Option::is_none));
        }
        chart.open_reading(&a);
        chart.open_reading(&b);
        assert_eq!(chart.unit, "%");
        assert_eq!(chart.index(&b), Some(0));
        assert_eq!(chart.index(&a), None);
        chart.reconcile(&[&a]);
        assert!(chart.selected.iter().all(Option::is_none));
    }

    #[test]
    fn shared_cursor_uses_the_actual_sample_count_and_preserves_missing_values() {
        let mut plot = Plot {
            area: Rect::from_min_size(pos2(10., 5.), vec2(360., 120.)),
            samples: 1,
            min: 30.,
            max: 30.,
        };
        assert_eq!(plot.point(0, 30.), plot.area.right_center());
        assert_eq!(plot.age(10.), 0);
        for samples in 2..=crate::thermal::TREND_LIMIT {
            plot.samples = samples;
            assert_eq!(plot.age(0.), samples - 1);
            assert_eq!(plot.age(400.), 0);
            for i in 0..samples {
                assert_eq!(plot.age(plot.x(i)), i);
            }
        }
        let short = reading("short");
        assert_eq!(value_at(&short, 0), "42.0 °C");
        assert_eq!(value_at(&short, 1), "35.0 °C");
        assert_eq!(value_at(&short, 2), "—");
        let voltage = Reading {
            extra: Some((0., "В")),
            trend: vec![1.234, 0.].into(),
            ..Default::default()
        };
        assert_eq!(value_at(&voltage, 0), "0.000 В");
        assert_eq!(value_at(&voltage, 1), "1.234 В");
    }
}
