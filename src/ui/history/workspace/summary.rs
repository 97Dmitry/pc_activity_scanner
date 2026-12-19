//! Read-only landing views. All rows and traces come from one accepted query.
use super::*;
use egui::{Align2, Color32, FontId, Rect, Sense, pos2};

#[derive(Clone, Copy)]
enum Lane {
    Resource(Metric),
    Io,
}
use Lane::{Io, Resource};

#[test]
fn summary_weights_partial_observations_and_keeps_unknown_lanes_empty() {
    let points = [
        HistoryPoint {
            cpu_avg: Some(20.),
            cpu_observed_secs: 30.,
            ..Default::default()
        },
        HistoryPoint {
            cpu_avg: Some(100.),
            cpu_observed_secs: 10.,
            ..Default::default()
        },
        HistoryPoint::default(),
    ];
    assert_eq!(Resource(Metric::Cpu).mean(&points), Some(40.));
    assert_eq!(Resource(Metric::Gpu).mean(&points), None);
    assert_eq!(Io.mean(&points), None);
}

const LANES: [(Lane, &str); 5] = [
    (Resource(Metric::Cpu), "Процессор"),
    (Resource(Metric::Ram), "Память"),
    (Resource(Metric::Gpu), "Видеокарта"),
    (Resource(Metric::Traffic), "Сеть"),
    (Io, "Ввод-вывод"),
];

impl Lane {
    fn sample(self, p: &HistoryPoint) -> (Option<f64>, f64) {
        let (value, seconds) = match self {
            Resource(m) => (m.value(p), m.observed(p)),
            Io => {
                let (Some(read), Some(write)) = (
                    p.metrics.get(&MetricKind::IoRead),
                    p.metrics.get(&MetricKind::IoWrite),
                ) else {
                    return (None, 0.);
                };
                if (read.observed_secs - write.observed_secs).abs() > 0.001 {
                    return (None, 0.);
                }
                (Some(read.average + write.average), read.observed_secs)
            }
        };
        (value.filter(|v| v.is_finite() && seconds > 0.), seconds)
    }

    fn format(self, v: f64) -> String {
        match self {
            Resource(m) => m.format(v),
            Io => format_rate(Some(v)),
        }
    }

    fn mean(self, points: &[HistoryPoint]) -> Option<f64> {
        let (sum, total) = points
            .iter()
            .filter_map(|p| {
                let (value, seconds) = self.sample(p);
                Some((value? * seconds, seconds))
            })
            .fold((0., 0.), |(sum, total), (x, t)| (sum + x, total + t));
        (total > 0.).then(|| sum / total)
    }
}

impl HistoryUi {
    pub(in crate::ui::history) fn summary(
        &mut self,
        ui: &mut Ui,
        data: &HistoryData,
        comparing: bool,
    ) {
        let height = ui.available_height();
        let compact = height < 610.;
        let graph_height = (height * 0.49).clamp(193., 390.);
        let custom = comparing && self.manual[1];
        let chosen: Vec<_> = if custom {
            self.compare
                .iter()
                .filter_map(|id| {
                    data.applications
                        .iter()
                        .chain(&self.compare_labels)
                        .find(|a| a.id == *id)
                })
                .collect()
        } else if comparing {
            data.series.iter().map(|s| &s.application).collect()
        } else {
            Vec::new()
        };
        if comparing {
            egui::Frame::new()
                .fill(ui::PANEL)
                .corner_radius(12)
                .inner_margin(if compact { 8 } else { 16 })
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    if chosen.is_empty() {
                        ui.heading("Нет измерений CPU за период");
                        ui.weak("Выберите другой период или укажите приложения вручную.");
                        return;
                    }
                    let title = if custom {
                        "Свой список".into()
                    } else {
                        format!("Лидеры по времени CPU: {}", chosen.len())
                    };
                    ui.label(
                        RichText::new(format!("Загрузка CPU   ·   {title}"))
                            .size(if compact { 16. } else { 19. })
                            .strong(),
                    );
                    let mut lines = Vec::new();
                    for (row, chunk) in chosen.chunks(4).enumerate() {
                        ui.horizontal(|ui| {
                            let w = (ui.available_width() / 4. - 12.).min(222.);
                            for (col, a) in chunk.iter().enumerate() {
                                let color = APP_COLORS[row * 4 + col];
                                let (r, response) =
                                    ui.allocate_exact_size(vec2(w, 18.), Sense::hover());
                                ui.painter().circle_filled(
                                    r.left_center() + vec2(5., 0.),
                                    4.,
                                    color,
                                );
                                ui::cell(
                                    ui,
                                    Rect::from_min_max(r.min + vec2(16., 0.), r.max),
                                    &a.name,
                                    false,
                                    14.,
                                    ui::TEXT,
                                );
                                response.on_hover_text(format!("{}\n{}", a.name, a.executable));
                                if let Some(series) =
                                    data.series.iter().find(|s| s.application.id == a.id)
                                {
                                    lines.push(ChartLine {
                                        metric: Metric::Cpu,
                                        name: &a.name,
                                        points: &series.points,
                                        color,
                                    });
                                }
                            }
                        });
                    }
                    let h = (graph_height
                        - if compact { 106. } else { 133. }
                        - if chosen.len() > 4 { 25. } else { 0. })
                    .max(70.);
                    if lines.is_empty() {
                        ui.weak("Нет измерений выбранных приложений за период.");
                    } else {
                        plot(
                            ui,
                            &ChartOptions {
                                auto_scale: true,
                                ..Default::default()
                            },
                            &lines,
                            Metric::Cpu,
                            &self.query,
                            &mut self.pending_zoom,
                            h,
                        );
                    }
                });
        } else {
            self.pending_zoom = self.lanes(ui, data, graph_height);
        }
        ui.horizontal(|ui| {
            ui.heading(if custom {
                "Свой список"
            } else if comparing {
                "Сравнение по ресурсам"
            } else {
                "Приложения"
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.small("CPU, память и GPU — среднее   ·   Трафик и ввод-вывод — объём");
            });
        });
        let n = if comparing {
            chosen.len()
        } else {
            data.applications.len()
        };
        let row = |i: usize| {
            if comparing {
                chosen[i]
            } else {
                &data.applications[i]
            }
        };
        let mut maxima = [0_f64; 6];
        for a in &chosen {
            for (max, v) in maxima.iter_mut().zip(values(a)) {
                *max = max.max(v.unwrap_or_default());
            }
        }
        ui.spacing_mut().item_spacing.y = 0.;
        let header = if compact { 26. } else { 36. };
        table_row(ui, header, None, None, &maxima);
        let h = if comparing {
            (ui.available_height() / 4.).clamp(38., 78.)
        } else {
            header + 2.
        };
        let mut open = None;
        ScrollArea::vertical()
            .id_salt(("summary", comparing, custom))
            .auto_shrink([false, false])
            .show_rows(ui, h, n, |ui, range| {
                for i in range {
                    let a = row(i);
                    if table_row(ui, h, Some(a), comparing.then(|| APP_COLORS[i]), &maxima) {
                        open = Some(a.id);
                    }
                }
            });
        if let Some(id) = open {
            self.selected = Some(id);
            self.manual[0] = true;
            self.show_chart[0] = true;
            self.metric = Metric::Cpu;
            self.details = false;
            self.hidden.clear();
        }
    }

    fn lanes(&self, ui: &mut Ui, data: &HistoryData, height: f32) -> Option<(i64, i64)> {
        let (outer, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
        let p = ui.painter_at(outer);
        p.rect_filled(outer, 12, ui::PANEL);
        let compact = outer.width() < 960.;
        let area = Rect::from_min_max(
            outer.min + vec2(if compact { 198. } else { 248. }, 10.),
            outer.max - vec2(45., 29.),
        );
        let from = self.query.from;
        let span = self.query.to - from;
        let x = |t: i64| area.left() + (t - from) as f32 / span as f32 * area.width();
        let ticks = if span > 86400 { 4 } else { 6 };
        for i in 0..=ticks {
            let at = from + i * span / ticks;
            p.vline(x(at), area.y_range(), (1., ui::LINE));
            p.text(
                pos2(x(at), area.bottom() + 14.),
                Align2::CENTER_CENTER,
                time(at, axis_time_format(span)),
                FontId::proportional(12.),
                MUTED,
            );
        }
        let mut zoom = None;
        let cursor = navigate_plot(ui, &response, area, &self.query, &mut zoom);
        let point = cursor.and_then(|t| hovered_point(&data.systems, t));
        let dy = area.height() / 5.;
        for (i, (lane, name)) in LANES.into_iter().enumerate() {
            let color = APP_COLORS[i];
            let top = area.top() + i as f32 * dy;
            let bottom = top + dy - 4.;
            let runs = measured_runs(&data.systems, |pt| lane.sample(pt));
            let max = match lane {
                Resource(Metric::Cpu | Metric::Gpu) => 100.,
                Resource(Metric::Ram) if data.ram_total_bytes > 0 => data.ram_total_bytes as f64,
                _ => runs.iter().flatten().map(|(_, v)| *v).fold(1., f64::max) * 1.05,
            };
            let mean = if cursor.is_some() {
                point.and_then(|pt| lane.sample(pt).0)
            } else {
                lane.mean(&data.systems)
            };
            let label = mean.map_or_else(|| "Нет данных".into(), |v| lane.format(v));
            let left = outer.left() + 15.;
            p.text(
                pos2(left, top + dy * 0.26),
                Align2::LEFT_CENTER,
                name,
                FontId::proportional(if compact { 14. } else { 16. }),
                ui::TEXT,
            );
            p.text(
                pos2(left, top + dy * 0.71),
                Align2::LEFT_CENTER,
                label,
                FontId::proportional(if compact { 12. } else { 14. }),
                if cursor.is_some() { color } else { MUTED },
            );
            p.hline(area.x_range(), bottom, (1., ui::LINE));
            if runs.is_empty() {
                continue;
            }
            p.text(
                pos2(area.left() - 7., top + 6.),
                Align2::RIGHT_CENTER,
                lane.format(max),
                FontId::proportional(11.),
                MUTED,
            );
            for run in runs {
                let mut points: Vec<_> = run
                    .into_iter()
                    .map(|(t, v)| {
                        pos2(
                            x(t),
                            bottom - (bottom - top) * (v / max).clamp(0., 1.) as f32,
                        )
                    })
                    .collect();
                if points.len() > area.width() as usize * 4 {
                    screen_points(&mut points);
                }
                if points.len() == 1 {
                    p.circle_filled(points[0], 2., color);
                    continue;
                }
                let mut fill = egui::Mesh::default();
                for pt in &points {
                    let n = fill.vertices.len() as u32;
                    fill.colored_vertex(*pt, color.linear_multiply(0.14));
                    fill.colored_vertex(pos2(pt.x, bottom), color.linear_multiply(0.14));
                    if n >= 2 {
                        fill.add_triangle(n - 2, n - 1, n);
                        fill.add_triangle(n - 1, n, n + 1);
                    }
                }
                p.add(egui::Shape::mesh(fill));
                p.add(egui::Shape::line(points, (1.6, color)));
            }
        }
        if let Some(t) = cursor {
            p.vline(x(t), area.y_range(), (1., MUTED));
            response.on_hover_text(time(t, "%d.%m %H:%M:%S"));
        }
        zoom
    }
}

fn values(a: &ApplicationSummary) -> [Option<f64>; 6] {
    let io = a
        .metrics
        .get(&MetricKind::IoRead)
        .zip(a.metrics.get(&MetricKind::IoWrite))
        .map(|(r, w)| r.integral + w.integral);
    [
        a.cpu_avg,
        a.ram_avg,
        a.gpu_avg,
        a.downloaded_bytes,
        a.uploaded_bytes,
        io,
    ]
}

fn table_row(
    ui: &mut Ui,
    h: f32,
    app: Option<&ApplicationSummary>,
    color: Option<Color32>,
    maxima: &[f64; 6],
) -> bool {
    let clickable = app.is_some() && color.is_none();
    let (r, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), h),
        if clickable {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let p = ui.painter();
    p.rect_filled(
        r,
        0,
        if app.is_none() || clickable && response.hovered() {
            ui.visuals().extreme_bg_color
        } else {
            ui::PANEL
        },
    );
    p.hline(r.x_range(), r.bottom(), (1., ui::LINE));
    let size = if r.width() < 960. { 13. } else { 15. };
    let mut left = r.left() + 14.;
    if let Some(c) = color {
        p.circle_filled(pos2(left + 4., r.center().y), 4., c);
        left += 18.;
    }
    let x = |fraction: f32| r.left() + r.width() * fraction;
    ui::cell(
        ui,
        Rect::from_min_max(pos2(left, r.top()), pos2(x(0.205), r.bottom())),
        app.map_or("Приложение", |a| a.name.as_str()),
        false,
        size,
        if app.is_some() { ui::TEXT } else { MUTED },
    );
    let vals = app.map(values).unwrap_or_default();
    let mut start = x(0.21);
    for (i, (title, end)) in [
        ("CPU", 0.30),
        ("Память", 0.44),
        ("GPU", 0.55),
        ("Приём", 0.69),
        ("Отдача", 0.83),
        ("Ввод-вывод", 0.98),
    ]
    .into_iter()
    .enumerate()
    {
        let end = x(end);
        let val = vals[i];
        let text = if app.is_none() {
            title.to_string()
        } else if i == 0 || i == 2 {
            pct(val)
        } else {
            optional_bytes(val)
        };
        let rect = Rect::from_min_max(
            pos2(start, r.top()),
            pos2(end, r.bottom() - if color.is_some() { 9. } else { 0. }),
        );
        ui::cell(
            ui,
            rect,
            &text,
            true,
            size,
            if val.is_some() { ui::TEXT } else { MUTED },
        );
        if let (Some(c), Some(v)) = (color, val) {
            let w = rect.width().min(97.);
            let y = r.bottom() - h * 0.22;
            p.hline(end - w..=end, y, (3., ui::LINE));
            if maxima[i] > 0. && v > 0. {
                p.hline(end - w..=end - w + w * (v / maxima[i]) as f32, y, (3., c));
            }
        }
        start = end + 8.;
    }
    let clicked = clickable && response.clicked();
    if let Some(a) = app {
        response.on_hover_text(format!(
            "{}\n{}\nВремя наблюдения: {}",
            a.name,
            a.executable,
            duration(a.observed_secs)
        ));
    }
    clicked
}
