use super::{ACCENT, COLORS, LINE, MUTED, PANEL, TEXT, card, format_optional_bytes, format_pct};
use crate::{
    model::{Snapshot, format_bytes, format_rate},
    thermal::ThermalGroup,
};
use eframe::egui::*;
use std::{collections::VecDeque, time::Instant};

pub struct Rail {
    icons: Vec<TextureHandle>,
    pub host: String,
}

impl Rail {
    pub fn new(ctx: &Context) -> Self {
        // 24 pt Figma icons rasterized to 2x alpha masks for state-dependent tint.
        let masks: [&[u8; 48 * 48]; 7] = [
            include_bytes!("icons/brand.alpha"),
            include_bytes!("icons/overview.alpha"),
            include_bytes!("icons/processes.alpha"),
            include_bytes!("icons/sensors.alpha"),
            include_bytes!("icons/history.alpha"),
            include_bytes!("icons/compare.alpha"),
            include_bytes!("icons/settings.alpha"),
        ];
        let icons = masks
            .iter()
            .enumerate()
            .map(|(i, mask)| {
                let pixels = mask
                    .iter()
                    .copied()
                    .map(Color32::from_white_alpha)
                    .collect();
                ctx.load_texture(
                    format!("navigation-{i}"),
                    ColorImage::new([48, 48], pixels),
                    TextureOptions::LINEAR,
                )
            })
            .collect();
        Self {
            icons,
            host: sysinfo::System::host_name().unwrap_or_else(|_| "Этот компьютер".into()),
        }
    }
    fn icon(&self, ui: &Ui, i: usize, center: Pos2, color: Color32) {
        ui.painter().image(
            self.icons[i].id(),
            Rect::from_center_size(center, Vec2::splat(24.)),
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            color,
        );
    }
    pub fn brand(&self, ui: &mut Ui, compact: bool) {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 92.), Sense::hover());
        let center = r.min + vec2(if compact { 24. } else { 30. }, 34.);
        ui.painter()
            .rect_filled(Rect::from_center_size(center, Vec2::splat(36.)), 10, ACCENT);
        self.icon(ui, 0, center, PANEL);
        if !compact {
            text(ui, center + vec2(30., -8.), "PC Activity", 18., TEXT);
            text(ui, center + vec2(30., 12.), "SCANNER", 11., MUTED);
        }
    }
    pub fn item(&self, ui: &mut Ui, i: usize, title: &str, active: bool, compact: bool) -> bool {
        let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 46.), Sense::click());
        response.widget_info(|| WidgetInfo::selected(Role::Tab, true, active, title));
        if active || response.hovered() || response.has_focus() {
            ui.painter().rect_filled(
                r,
                10,
                if active {
                    ui.visuals().selection.bg_fill
                } else {
                    LINE
                },
            );
        }
        let color = if active { ACCENT } else { MUTED };
        self.icon(
            ui,
            i + 1,
            r.left_center() + vec2(if compact { 24. } else { 30. }, 0.),
            color,
        );
        if !compact {
            text(ui, r.left_center() + vec2(58., 0.), title, 16., color);
        }
        response.on_hover_text(title).clicked()
    }
}

pub(super) fn text(ui: &Ui, at: Pos2, label: &str, size: f32, color: Color32) {
    ui.painter().text(
        at,
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(size),
        color,
    );
}

pub(super) fn gpu(s: &Snapshot, now: Instant) -> Option<f64> {
    s.thermal.gpu_load(now)
}

pub struct Sample {
    at: Instant,
    values: [Option<f32>; 4],
    interval: f64,
}
impl Sample {
    pub fn new(at: Instant, s: &Snapshot) -> Self {
        Self {
            at,
            interval: s.sample_seconds,
            values: [
                Some(s.cpu_pct),
                gpu(s, at).map(|v| v as f32),
                (s.ram_total > 0).then(|| 100. * s.ram_used as f32 / s.ram_total as f32),
                (s.interface_count > 0).then_some(s.down_bps as f32),
            ],
        }
    }
    fn connects(&self, previous: &Self) -> bool {
        self.interval > 0.
            && self.at.duration_since(previous.at).as_secs_f64() <= self.interval + 0.5
    }
}

fn network_max(h: &VecDeque<Sample>) -> f32 {
    h.back().map_or(1., |last| {
        h.iter()
            .filter(|x| last.at.duration_since(x.at).as_secs_f32() <= 60.)
            .filter_map(|x| x.values[3])
            .fold(1., f32::max)
    })
}
fn trace(ui: &Ui, r: Rect, h: &VecDeque<Sample>, index: usize, mini: bool) {
    let Some(last) = h.back() else { return };
    let age = |x: &Sample| last.at.duration_since(x.at).as_secs_f32();
    let (lo, hi) = if mini {
        h.iter()
            .filter(|x| age(x) <= 60.)
            .filter_map(|x| x.values[index])
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), v| {
                (lo.min(v), hi.max(v))
            })
    } else {
        (0., if index == 3 { network_max(h) } else { 100. })
    };
    let mut previous = None;
    let p = ui.painter_at(r.expand(2.));
    for sample in h.iter().filter(|x| age(x) <= 60.) {
        let Some(v) = sample.values[index] else {
            previous = None;
            continue;
        };
        let fraction = if hi > lo {
            ((v - lo) / (hi - lo)).clamp(0., 1.)
        } else {
            0.5
        };
        let pt = pos2(
            r.right() - age(sample) * r.width() / 60.,
            r.bottom() - fraction * r.height(),
        );
        if let Some((prev, from)) = previous
            && sample.connects(prev)
        {
            p.line_segment(
                [from, pt],
                Stroke::new(if mini { 1.6 } else { 2.3 }, COLORS[index]),
            );
        } else {
            p.circle_filled(pt, 1.6, COLORS[index]);
        }
        previous = Some((sample, pt));
    }
}

#[test]
fn minute_chart_breaks_after_pause_and_missed_snapshots() {
    use std::time::Duration;
    let start = Instant::now();
    let first = Sample::new(start, &Snapshot::default());
    let mut s = Snapshot::default();
    let next = start + Duration::from_secs(5);
    assert!(!Sample::new(next, &s).connects(&first));
    s.sample_seconds = 1.;
    assert!(!Sample::new(next, &s).connects(&first));
    s.sample_seconds = 5.;
    let sample = Sample::new(next, &s);
    assert!(sample.connects(&first));
    assert_eq!(sample.values[1], None);
}

#[test]
fn compact_rail_last_item_receives_pointer_click_at_minimum_height() {
    let ctx = Context::default();
    super::configure(&ctx);
    let rail = Rail::new(&ctx);
    let mut selected = None;
    let mut target = Pos2::ZERO;
    for pressed in [None, Some(true), Some(false)] {
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(960., 600.))),
            ..Default::default()
        };
        if let Some(pressed) = pressed {
            input.events.push(Event::PointerMoved(target));
            input.events.push(Event::PointerButton {
                pos: target,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
        let mut output = ctx.run_ui(input, |ui| {
            Panel::left("navigation")
                .exact_size(72.)
                .frame(Frame::new().inner_margin(12))
                .show(ui, |ui| {
                    rail.brand(ui, true);
                    for i in 0..6 {
                        if i == 5 {
                            target = ui.available_rect_before_wrap().left_top() + vec2(24., 23.);
                        }
                        if rail.item(ui, i, "Экран", i == 0, true) {
                            selected = Some(i);
                        }
                    }
                });
        });
        output.textures_delta.clear();
    }
    assert_eq!(selected, Some(5));
}

pub enum Jump {
    History(usize),
    Processes,
}
pub fn overview(ui: &mut Ui, s: &Snapshot, h: &VecDeque<Sample>) -> Option<Jump> {
    let id = ui.make_persistent_id("live-resource");
    let mut selected = ui.data(|d| d.get_temp::<usize>(id).unwrap_or(0));
    let mut jump = None;
    let now = Instant::now();
    let ready = s.updated_at.is_some();
    let temp = s.thermal.hottest(ThermalGroup::Gpu, now);
    let cards = [
        (
            "Процессор",
            format_pct(ready.then_some(s.cpu_pct)),
            format!("{} потоков", s.logical_cpu_count),
        ),
        (
            "Видеокарта",
            format_pct(gpu(s, now).map(|v| v as f32)),
            temp.map_or_else(|| "—".into(), |t| format!("{t:.0} °C")),
        ),
        (
            "Память",
            format_optional_bytes((s.ram_total > 0).then_some(s.ram_used)),
            format!("из {}", format_bytes(s.ram_total)),
        ),
        (
            "Сеть",
            format_rate((ready && s.interface_count > 0).then_some(s.down_bps)),
            "Получение".into(),
        ),
    ];
    ui.spacing_mut().item_spacing = vec2(14., 14.);
    ui.columns(4, |cols| {
        for (column, i) in [0, 2, 1, 3].into_iter().enumerate() {
            let (title, value, note) = &cards[i];
            let ui = &mut cols[column];
            let w = ui.available_width();
            let (r, response) =
                ui.allocate_exact_size(vec2(w, if w < 235. { 115. } else { 134. }), Sense::click());
            if response.clicked() {
                selected = i;
                ui.data_mut(|d| d.insert_temp(id, i));
            }
            ui.painter().rect_filled(r, 14, PANEL);
            if selected == i || response.hovered() {
                ui.painter().hline(
                    (r.left() + 16.)..=(r.right() - 16.),
                    r.bottom() - 2.,
                    (3., COLORS[i]),
                );
            }
            let a = r.min + vec2(17., 28.);
            ui.painter().circle_filled(a + vec2(4., 0.), 4., COLORS[i]);
            text(ui, a + vec2(18., 0.), title, 16., MUTED);
            text(
                ui,
                a + vec2(0., 37.),
                value,
                if w < 235. { 21. } else { 27. },
                COLORS[i],
            );
            text(ui, r.left_bottom() + vec2(17., -32.), note, 14., MUTED);
            let chart = Rect::from_min_max(
                r.left_bottom() + vec2(w.max(204.) * 0.50, -52.),
                r.right_bottom() - vec2(16., 14.),
            );
            trace(ui, chart, h, i, true);
            if i == 3 {
                response.on_hover_text(format!(
                    "Отправка: {} · Интерфейсов: {}",
                    format_rate(ready.then_some(s.up_bps)),
                    s.interface_count
                ));
            } else if i == 1 {
                response.on_hover_text(format!(
                    "Максимальная доступная загрузка GPU · {}",
                    s.gpu_status
                ));
            }
        }
    });
    ui.horizontal(|ui| {
        ui.heading(format!(
            "{} за минуту",
            ["Процессор", "Видеокарта", "Память", "Приём"][selected]
        ));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button("История").clicked() {
                jump = Some(Jump::History([0, 5, 1, 3][selected]));
            }
            if ui.button("Процессы").clicked() {
                jump = Some(Jump::Processes);
            }
        });
    });
    card().show(ui, |ui| {
        let (r, _) = ui.allocate_exact_size(
            vec2(
                ui.available_width(),
                if ui.available_width() < 960. {
                    142.
                } else {
                    200.
                },
            ),
            Sense::hover(),
        );
        let plot = Rect::from_min_max(
            r.min + vec2(if selected == 3 { 105. } else { 58. }, 10.),
            r.max - vec2(4., 32.),
        );
        for i in 0..=4 {
            let y = plot.bottom() - plot.height() * i as f32 / 4.;
            ui.painter().hline(plot.x_range(), y, (1., LINE));
            let label = if selected == 3 {
                format_rate(Some(network_max(h) as f64 * i as f64 / 4.))
            } else {
                format!("{} %", i * 25)
            };
            text(ui, pos2(r.left(), y), &label, 13., MUTED);
        }
        for i in 0..=6 {
            let t = if i == 6 {
                "Сейчас".into()
            } else {
                format!("−{} с", 60 - i * 10)
            };
            text(
                ui,
                pos2(
                    plot.left() + (plot.width() - 44.) * i as f32 / 6.,
                    r.bottom() - 6.,
                ),
                &t,
                13.,
                MUTED,
            );
        }
        trace(ui, plot, h, selected, false);
    });
    card().show(ui, |ui| {
        ui.heading("Лидеры по нагрузке");
        let score = |r: &crate::model::ProcessRow| match selected {
            1 => r.gpu_pct.map(f64::from),
            2 => r.ram_bytes.map(|v| v as f64),
            3 => r.down_bps,
            _ => r.cpu_pct.map(f64::from),
        };
        let mut top = [None; 4];
        for row in &s.process_rows {
            let Some(value) = score(row) else { continue };
            if let Some(i) = top
                .iter()
                .position(|old: &Option<&crate::model::ProcessRow>| {
                    old.is_none_or(|x| score(x) < Some(value))
                })
            {
                top[i..].rotate_right(1);
                top[i] = Some(row);
            }
        }
        ui.spacing_mut().item_spacing.y = 0.;
        let mut line = |labels: [&str; 6], index: Option<usize>| {
            let (r, _) = ui.allocate_exact_size(
                vec2(
                    ui.available_width(),
                    if index.is_some() { 49. } else { 40. },
                ),
                Sense::hover(),
            );
            let positions = [0., 0.30, 0.44, 0.59, 0.73, 0.86, 1.];
            if let Some(i) = index {
                ui.painter()
                    .circle_filled(r.left_center() + vec2(5., 0.), 4., COLORS[i]);
            }
            for (j, label) in labels.iter().enumerate() {
                let color = if j == [1, 3, 2, 5][selected] {
                    COLORS[selected]
                } else if index.is_some() {
                    TEXT
                } else {
                    MUTED
                };
                let x = r.left()
                    + r.width() * positions[j]
                    + if j == 0 && index.is_some() { 22. } else { 0. };
                let cell = Rect::from_min_max(
                    pos2(x, r.top()),
                    pos2(r.left() + r.width() * positions[j + 1] - 4., r.bottom()),
                );
                ui.painter_at(cell).text(
                    cell.left_center(),
                    Align2::LEFT_CENTER,
                    label,
                    FontId::proportional(if index.is_some() { 15. } else { 14. }),
                    color,
                );
                ui.interact(cell, ui.scope_id().with((index, j)), Sense::hover())
                    .on_hover_text(*label);
            }
            ui.painter().hline(r.x_range(), r.bottom(), (1., LINE));
        };
        line(
            ["Приложение", "CPU", "Память", "GPU", "PID", "Получение"],
            None,
        );
        for (i, row) in top.into_iter().flatten().enumerate() {
            line(
                [
                    &row.name,
                    &format_pct(row.cpu_pct),
                    &format_optional_bytes(row.ram_bytes),
                    &format_pct(row.gpu_pct),
                    &row.pid.to_string(),
                    &format_rate(row.down_bps),
                ],
                Some(i),
            );
        }
        if top[0].is_none() {
            ui.colored_label(MUTED, "Нет измерений этого ресурса по процессам");
        }
    });
    jump
}
