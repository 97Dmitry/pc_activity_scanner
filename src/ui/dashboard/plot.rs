use super::*;
use crate::model::minute::SPAN;

fn x(area: Rect, h: &Minute, sample: &Sample) -> f32 {
    area.right() - h.age(sample) * area.width() / SPAN
}

pub(super) fn trace(ui: &Ui, area: Rect, h: &Minute, metric: LiveMetric, scale: Option<f32>) {
    let (lo, hi) = if let Some(max) = scale {
        (0., max)
    } else {
        h.points()
            .filter_map(|s| s.value(metric))
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), v| {
                (lo.min(v), hi.max(v))
            })
    };
    let color = Metric::from(metric).color();
    let mut previous = None;
    let p = ui.painter_at(area.expand(2.));
    for sample in h.points() {
        let Some(v) = sample.value(metric) else {
            previous = None;
            continue;
        };
        let fraction = if hi > lo {
            ((v - lo) / (hi - lo)).clamp(0., 1.)
        } else {
            0.5
        };
        let pt = pos2(x(area, h, sample), area.bottom() - fraction * area.height());
        if let Some((prev, from)) = previous
            && sample.connects(prev)
        {
            p.line_segment(
                [from, pt],
                Stroke::new(if scale.is_some() { 2.3 } else { 1.6 }, color),
            );
        } else {
            p.circle_filled(pt, 1.6, color);
        }
        previous = Some((sample, pt));
    }
}

pub(super) fn show<'a>(
    ui: &mut Ui,
    h: &'a Minute,
    metric: LiveMetric,
    focused: &mut Option<Instant>,
    jump: &mut Option<Jump>,
) -> Option<&'a Sample> {
    let w = ui.available_width();
    let short = short_window(ui);
    let height = if short {
        120.
    } else if w < 960. {
        152.
    } else {
        194.
    };
    let (r, response) = ui.allocate_exact_size(vec2(w, height), Sense::click());
    let margin = if short { 25. } else { 30. };
    let area = Rect::from_min_max(
        r.min + vec2(if metric.network() { 110. } else { 58. }, margin),
        r.max - vec2(23., margin),
    );
    let hi = if metric.network() {
        h.points()
            .filter_map(|s| s.value(metric))
            .fold(1., f32::max)
    } else {
        100.
    };
    let format = |v: f32| {
        if metric.network() {
            format_rate(Some(v as f64))
        } else {
            format!("{v:.1} %")
        }
    };
    let p = ui.painter();
    for i in 0..=4 {
        let y = area.bottom() - area.height() * i as f32 / 4.;
        p.hline(area.x_range(), y, (1., LINE));
        let label = if metric.network() {
            format(hi * i as f32 / 4.)
        } else {
            format!("{} %", i * 25)
        };
        text(ui, pos2(r.left(), y), &label, 13., MUTED);
    }
    for i in 0..=6 {
        let t = if i == 6 {
            h.latest().map_or_else(
                || "—".into(),
                |point| crate::ui::history::time(point.sampled_at, "%H:%M:%S"),
            )
        } else {
            format!("−{} с", 60 - i * 10)
        };
        p.text(
            pos2(area.left() + area.width() * i as f32 / 6., r.bottom() - 6.),
            Align2::CENTER_CENTER,
            t,
            FontId::proportional(13.),
            MUTED,
        );
    }
    trace(ui, area, h, metric, Some(hi));
    let pointer = response
        .hover_pos()
        .filter(|pos| area.expand(3.).contains(*pos));
    if let Some(pos) = pointer {
        let age = ((area.right() - pos.x) / area.width()).clamp(0., 1.) * SPAN;
        let sample = h.at_age(age);
        *focused = sample.map(|s| s.at);
        let Some(point) = sample else {
            p.vline(pos.x, area.y_range(), (1., MUTED));
            text(
                ui,
                r.min + vec2(0., 6.),
                "Нет измерений в этой точке",
                14.,
                MUTED,
            );
            return None;
        };
        if response.on_hover_cursor(CursorIcon::Crosshair).clicked() {
            *jump = Some(Jump::History(metric.into(), Some(point.sampled_at)));
        }
    }
    // Keep the observation while moving from the graph to a leader row.
    // It expires together with its sample; no extra buffer is retained.
    let point = focused.and_then(|at| h.points().find(|s| s.at == at));
    if let Some(point) = point {
        let x = x(area, h, point);
        let color = Metric::from(metric).color();
        p.vline(x, area.y_range(), (1., MUTED));
        let value = point.value(metric);
        if let Some(v) = value {
            let pt = pos2(x, area.bottom() - (v / hi).clamp(0., 1.) * area.height());
            p.circle_filled(pt, 6., PANEL);
            p.circle_filled(pt, 4., color);
        }
        let t = crate::ui::history::time(point.sampled_at, "%H:%M:%S");
        let label = format!(
            "{t}    {}: {}",
            Metric::from(metric).label(),
            value.map_or_else(|| "—".into(), format)
        );
        text(ui, r.min + vec2(0., 6.), &label, 15., color);
        p.text(
            r.right_top() + vec2(0., 6.),
            Align2::RIGHT_CENTER,
            "Щелчок откроет историю приложений · интервалы по 30 с",
            FontId::proportional(13.),
            MUTED,
        );
        Some(point)
    } else {
        *focused = None;
        text(
            ui,
            r.min + vec2(0., 6.),
            "Наведите на график, чтобы увидеть время, значение и лидеров",
            14.,
            MUTED,
        );
        h.latest()
    }
}

#[test]
fn hover_and_click_select_the_same_timestamp_and_metric() {
    use std::time::Duration;
    let ctx = Context::default();
    let mut h = Minute::default();
    let at = Instant::now();
    for i in 0..=60 {
        let s = Snapshot {
            sampled_at: 1700000000 + i,
            sample_seconds: 1.,
            interface_count: 1,
            up_bps: i as f64,
            ..Default::default()
        };
        h.push(Sample::new(at + Duration::from_secs(i as u64), &s));
    }
    let mut target = Pos2::ZERO;
    let mut focused = None;
    let mut jump = None;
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
            let r = ui.available_rect_before_wrap();
            target = pos2((r.left() + 110. + r.right() - 23.) / 2., r.top() + 75.);
            let point = show(ui, &h, LiveMetric::Upload, &mut focused, &mut jump);
            if pressed.is_some() {
                assert_eq!(point.unwrap().value(LiveMetric::Upload), Some(30.));
            }
        });
        output.textures_delta.clear();
    }
    assert!(matches!(
        jump,
        Some(Jump::History(Metric::Upload, Some(1700000030)))
    ));
}
