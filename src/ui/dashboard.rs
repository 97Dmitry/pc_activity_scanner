use super::{ACCENT, LINE, MUTED, PANEL, TEXT, card, format_optional_bytes, format_pct};
use crate::{
    history::types::Metric,
    model::{
        ProcessIdentity, Snapshot, format_bytes, format_rate,
        minute::{LiveMetric, Minute, Sample},
    },
    thermal::ThermalGroup,
};
use eframe::egui::*;
use std::time::Instant;

mod plot;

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

impl From<LiveMetric> for Metric {
    fn from(value: LiveMetric) -> Self {
        match value {
            LiveMetric::Cpu => Self::Cpu,
            LiveMetric::Ram => Self::Ram,
            LiveMetric::Gpu => Self::Gpu,
            LiveMetric::Download => Self::Download,
            LiveMetric::Upload => Self::Upload,
        }
    }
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

#[test]
fn minute_and_all_four_leaders_fit_above_the_status_bar() {
    let ctx = Context::default();
    super::configure(&ctx);
    let now = Instant::now();
    let s = Snapshot {
        updated_at: Some(now),
        process_rows: (1..=4)
            .map(|pid| crate::model::ProcessRow {
                pid,
                name: format!("process-{pid}"),
                lifetime: Some(1),
                cpu_pct: Some(2.),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    let mut minute = Minute::default();
    minute.push(Sample::new(now, &s));
    assert_eq!(minute.latest().unwrap().leaders(LiveMetric::Cpu).len(), 4);
    for (screen, body) in [
        (vec2(960., 600.), vec2(832., 474.)),
        (vec2(1440., 900.), vec2(1162., 774.)),
    ] {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, screen)),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            ui.set_width(body.x);
            let mut overview = Overview {
                focused: Some(now),
                ..Default::default()
            };
            overview.show(ui, &s, &minute, false, true);
            assert!(
                ui.min_rect().height() <= body.y,
                "{screen:?}: {:?}",
                ui.min_rect()
            );
        });
        output.textures_delta.clear();
    }
}

pub enum Jump {
    History(Metric, Option<i64>),
    Processes(LiveMetric, Option<ProcessIdentity>),
    TrafficSettings,
}

#[derive(Default)]
pub struct Overview {
    selected: LiveMetric,
    upload: bool,
    focused: Option<Instant>,
}

// The overview is inside a vertical ScrollArea; its available height is
// unbounded. Size the primary content against the actual window instead.
fn short_window(ui: &Ui) -> bool {
    ui.ctx().content_rect().height() < 840.
}

impl Overview {
    fn cards(&mut self, ui: &mut Ui, s: &Snapshot, h: &Minute) {
        let short = short_window(ui);
        let now = Instant::now();
        let ready = s.updated_at.is_some();
        let temp = s.thermal.hottest(ThermalGroup::Gpu, now);
        let cards = [
            (
                LiveMetric::Cpu,
                "Процессор",
                format_pct(ready.then_some(s.cpu_pct)),
                format!("{} потоков", s.logical_cpu_count),
            ),
            (
                LiveMetric::Ram,
                "Память",
                format_optional_bytes((s.ram_total > 0).then_some(s.ram_used)),
                format!("из {}", format_bytes(s.ram_total)),
            ),
            (
                LiveMetric::Gpu,
                "Видеокарта",
                format_pct(s.thermal.gpu_load(now).map(|v| v as f32)),
                temp.map_or_else(|| "—".into(), |t| format!("{t:.0} °C")),
            ),
            (
                if self.upload {
                    LiveMetric::Upload
                } else {
                    LiveMetric::Download
                },
                "Сеть",
                format_rate((ready && s.interface_count > 0).then_some(if self.upload {
                    s.up_bps
                } else {
                    s.down_bps
                })),
                if self.upload {
                    "Отдача"
                } else {
                    "Приём"
                }
                .into(),
            ),
        ];
        ui.columns(4, |cols| {
            for (ui, (metric, title, value, note)) in cols.iter_mut().zip(cards) {
                let color = Metric::from(metric).color();
                let w = ui.available_width();
                let height = if short {
                    82.
                } else if w < 235. {
                    115.
                } else {
                    134.
                };
                let (r, response) = ui.allocate_exact_size(vec2(w, height), Sense::click());
                response.widget_info(|| {
                    WidgetInfo::selected(Role::Tab, true, self.selected == metric, title)
                });
                if response.clicked() {
                    self.selected = metric;
                    self.focused = None;
                }
                ui.painter().rect_filled(r, 14, PANEL);
                if self.selected == metric || response.hovered() || response.has_focus() {
                    ui.painter().hline(
                        (r.left() + 16.)..=(r.right() - 16.),
                        r.bottom() - 2.,
                        (3., color),
                    );
                }
                let compact = short || w < 235.;
                let a = r.min
                    + vec2(
                        17.,
                        if short {
                            16.
                        } else if compact {
                            22.
                        } else {
                            28.
                        },
                    );
                ui.painter().circle_filled(a + vec2(4., 0.), 4., color);
                text(ui, a + vec2(18., 0.), title, 16., MUTED);
                text(
                    ui,
                    a + vec2(
                        0.,
                        if short {
                            24.
                        } else if compact {
                            29.
                        } else {
                            37.
                        },
                    ),
                    &value,
                    if compact { 21. } else { 27. },
                    color,
                );
                text(
                    ui,
                    r.left_bottom() + vec2(17., if short { -18. } else { -32. }),
                    &note,
                    14.,
                    MUTED,
                );
                let chart = Rect::from_min_max(
                    r.left_bottom()
                        + vec2(
                            w.max(204.) * 0.50,
                            if short {
                                -29.
                            } else if compact {
                                -46.
                            } else {
                                -52.
                            },
                        ),
                    r.right_bottom() - vec2(16., if short { 9. } else { 14. }),
                );
                plot::trace(ui, chart, h, metric, None);
                if metric.network() {
                    response.on_hover_text(format!(
                        "Приём: {} · Отдача: {} · Интерфейсов: {}",
                        format_rate((ready && s.interface_count > 0).then_some(s.down_bps)),
                        format_rate((ready && s.interface_count > 0).then_some(s.up_bps)),
                        s.interface_count
                    ));
                } else if metric == LiveMetric::Gpu {
                    response.on_hover_text(format!(
                        "Максимальная доступная загрузка GPU · {}",
                        s.gpu_status
                    ));
                }
            }
        });
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        s: &Snapshot,
        h: &Minute,
        traffic_enabled: bool,
        current: bool,
    ) -> Option<Jump> {
        let short = short_window(ui);
        ui.spacing_mut().item_spacing = vec2(14., if short { 8. } else { 12. });
        let panel = card().inner_margin(Margin::symmetric(22, if short { 8 } else { 16 }));
        self.cards(ui, s, h);
        let mut jump = None;
        ui.horizontal(|ui| {
            ui.heading(match self.selected {
                LiveMetric::Cpu => "Процессор за минуту",
                LiveMetric::Ram => "Память за минуту",
                LiveMetric::Gpu => "Видеокарта за минуту",
                _ => "Сеть за минуту",
            });
            if self.selected.network() {
                for m in [LiveMetric::Download, LiveMetric::Upload] {
                    if ui
                        .selectable_label(self.selected == m, Metric::from(m).label())
                        .clicked()
                    {
                        self.selected = m;
                        self.upload = m == LiveMetric::Upload;
                    }
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("История").clicked() {
                    let at = h
                        .points()
                        .find(|p| Some(p.at) == self.focused)
                        .map(|p| p.sampled_at);
                    jump = Some(Jump::History(self.selected.into(), at));
                }
                if ui.button("Процессы").clicked() {
                    jump = Some(Jump::Processes(self.selected, None));
                }
            });
        });
        let focus = panel
            .show(ui, |ui| {
                plot::show(ui, h, self.selected, &mut self.focused, &mut jump)
            })
            .inner;
        panel.show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            let Some(point) = focus else {
                ui.heading("Нет измерений в этой точке");
                return;
            };
            ui.horizontal(|ui| {
                if self.focused.is_some() || !current {
                    ui.heading(format!(
                        "Лидеры в {}",
                        super::history::time(point.sampled_at, "%H:%M:%S")
                    ));
                    if self.focused.is_some()
                        && ui
                            .small_button(if current {
                                "К текущим"
                            } else {
                                "К последнему"
                            })
                            .clicked()
                    {
                        self.focused = None;
                    }
                } else {
                    ui.heading("Лидеры сейчас");
                }
                ui.colored_label(
                    Metric::from(self.selected).color(),
                    Metric::from(self.selected).label(),
                );
            });
            let top = point.leaders(self.selected);
            let tx = self.upload;
            if top.is_empty() {
                if self.selected.network() {
                    ui.label(if traffic_enabled {
                        "Для этого измерения нет данных о трафике отдельных процессов."
                    } else {
                        "Трафик по процессам выключен. График показывает общий трафик компьютера."
                    });
                    if ui.button("Настройки трафика").clicked() {
                        jump = Some(Jump::TrafficSettings);
                    }
                } else if self.selected == LiveMetric::Gpu {
                    ui.label("Нет данных GPU по отдельным процессам.");
                    ui.weak(&s.gpu_status);
                } else {
                    ui.weak("Нет измерений этого ресурса по процессам.");
                }
                return;
            }
            ui.spacing_mut().item_spacing.y = 0.;
            let highlight = match self.selected {
                LiveMetric::Cpu => 1,
                LiveMetric::Ram => 2,
                LiveMetric::Gpu => 3,
                _ => 5,
            };
            let mut line = |labels: [&str; 6], identity: Option<ProcessIdentity>| {
                let height = match (short, identity.is_some()) {
                    (true, true) => 30.,
                    (true, false) => 23.,
                    (false, true) => 43.,
                    (false, false) => 35.,
                };
                let (r, response) = ui.allocate_exact_size(
                    vec2(ui.available_width(), height),
                    if identity.is_some() {
                        Sense::click()
                    } else {
                        Sense::hover()
                    },
                );
                let positions = [0., 0.30, 0.42, 0.58, 0.70, 0.81, 1.];
                if let Some(id) = identity {
                    if response.hovered() || response.has_focus() {
                        ui.painter().rect_filled(r, 6, LINE);
                    }
                    let response = response
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text(format!("{} · PID {}\nОткрыть процесс", labels[0], id.pid));
                    if response.clicked() {
                        jump = Some(Jump::Processes(self.selected, Some(id)));
                    }
                }
                for (j, label) in labels.iter().enumerate() {
                    let color = if j == highlight {
                        Metric::from(self.selected).color()
                    } else if identity.is_some() {
                        TEXT
                    } else {
                        MUTED
                    };
                    let x = r.left() + r.width() * positions[j];
                    let cell = Rect::from_min_max(
                        pos2(x, r.top()),
                        pos2(r.left() + r.width() * positions[j + 1] - 4., r.bottom()),
                    );
                    super::cell(
                        ui,
                        cell,
                        label,
                        j != 0,
                        if identity.is_some() { 15. } else { 14. },
                        color,
                    );
                }
                ui.painter().hline(r.x_range(), r.bottom(), (1., LINE));
            };
            line(
                [
                    "Процесс",
                    "CPU",
                    "Память",
                    "GPU",
                    "PID",
                    if tx { "Отдача" } else { "Приём" },
                ],
                None,
            );
            for row in top {
                line(
                    [
                        &row.name,
                        &format_pct(row.cpu_pct),
                        &format_optional_bytes(row.ram_bytes),
                        &format_pct(row.gpu_pct),
                        &row.identity.pid.to_string(),
                        &format_rate(if tx { row.up_bps } else { row.down_bps }),
                    ],
                    Some(row.identity),
                );
            }
        });
        jump
    }
}
