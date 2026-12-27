use super::*;
use crate::alerts::{AlertMetric, AlertRule};
use egui::{Context, Event, Pos2, RawInput, Shape};
use std::collections::HashMap;

fn context() -> Context {
    let ctx = Context::default();
    crate::ui::configure(&ctx);
    ctx
}

// Return only fully visible labels in the content area of a 960×600 window.
fn frame(ctx: &Context, s: &Snapshot, now: Instant, events: Vec<Event>) -> HashMap<String, Pos2> {
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(828., 540.))),
            events,
            ..Default::default()
        },
        |ui| show_at(ui, s, &AlertConfig::default(), now),
    );
    output.textures_delta.clear();
    output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            Shape::Text(t)
                if shape.clip_rect.contains(t.pos)
                    && shape.clip_rect.contains(t.pos + t.galley.size()) =>
            {
                Some((t.galley.text().to_owned(), t.pos + t.galley.size() * 0.5))
            }
            _ => None,
        })
        .collect()
}

fn click(ctx: &Context, s: &Snapshot, now: Instant, pos: Pos2) {
    for pressed in [true, false] {
        frame(
            ctx,
            s,
            now,
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    pressed,
                    button: egui::PointerButton::Primary,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
}

fn search(ctx: &Context, query: &str) {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Sensors>(egui::Id::unique("sensors"))
            .search = query.into();
    });
}

#[test]
fn compact_sensor_table_and_sixteen_cpu_rows_are_visible_without_clicks() {
    let now = Instant::now();
    let mut s = Snapshot {
        updated_at: Some(now),
        sample_seconds: 2.,
        logical_cpu_count: 16,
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
    let screen = frame(&context(), &s, now, vec![]);
    let mut y = 0.;
    for i in 0..16 {
        let pos = screen[&format!("CPU {i}")];
        assert!(pos.x > 550. && pos.y > y);
        y = pos.y;
    }
    for (_, title) in &GROUPS[..4] {
        assert!(screen[*title].x < 150.);
    }
    for label in [
        "Накопители 1",
        "Ср. 40.0%",
        "Макс. сейчас: 43.0 °C",
        "Сравнить датчики",
    ] {
        assert!(screen.contains_key(label), "{label}");
    }
}

#[test]
fn search_reveals_collapsed_readings_and_survives_a_round_trip_to_the_chart() {
    let ctx = context();
    let now = Instant::now();
    let mut s = Snapshot {
        logical_cpus: vec![Some(42.)],
        ..Default::default()
    };
    s.thermal.updated_at = Some(now);
    s.thermal.readings.push(Reading {
        group: Group::Cpu,
        id: "cpufreq:0".into(),
        label: "Ядро 0".into(),
        source: "SysFS".into(),
        extra: Some((3400., "МГц")),
        trend: vec![3400.].into(),
        ..Default::default()
    });
    let view = || frame(&ctx, &s, now, vec![]);
    let pos = view()[CPU_TITLE];
    click(&ctx, &s, now, pos);
    let closed = view();
    for label in ["CPU 0", FREQUENCY_TITLE, "Ядро 0"] {
        assert!(!closed.contains_key(label));
    }
    for query in [
        " Sysfs ",
        "CPUFREQ:0",
        "ЯДРО",
        "мгц",
        "процессор",
        "частоты",
    ] {
        search(&ctx, query);
        let filtered = view();
        assert!(filtered.contains_key("Ядро 0"), "{query}");
        assert!(!filtered.contains_key("Видеокарта"));
    }
    click(&ctx, &s, now, view()["Ядро 0"]);
    let chart = view();
    assert!(chart.contains_key("На графике: 1 из 4"));
    assert!(chart.contains_key("Первый замер"));
    click(&ctx, &s, now, chart["Ко всем датчикам"]);
    assert!(view().contains_key("Ядро 0"));
    search(&ctx, "несуществующий");
    assert!(view().contains_key("Совпадений нет. Измените или очистите поиск."));
    search(&ctx, "");
    let closed = view();
    assert!(closed.contains_key("Видеокарта") && !closed.contains_key("Ядро 0"));
    click(&ctx, &s, now, closed[CPU_TITLE]);
    let open = view();
    for label in ["CPU 0", FREQUENCY_TITLE, "Ядро 0"] {
        assert!(open.contains_key(label), "{label}");
    }
}

#[test]
fn thermal_and_collector_values_expire_independently_after_twelve_seconds() {
    let ctx = context();
    let at = Instant::now();
    let mut s = Snapshot::default();
    assert!(frame(&ctx, &s, at, vec![]).contains_key("Ждём первый замер"));
    s.thermal.updated_at = Some(at);
    assert!(frame(&ctx, &s, at, vec![]).contains_key("Температуры недоступны"));
    s.thermal.readings.push(Reading {
        group: Group::Gpu,
        id: "nv:1".into(),
        label: "GPU 1".into(),
        celsius: Some(44.5),
        trend: vec![44.5].into(),
        ..Default::default()
    });
    s.updated_at = Some(at + Duration::from_secs(1));
    s.logical_cpu_count = 1;
    s.logical_cpus.push(Some(25.));
    s.sample_seconds = 1.;
    s.devices.push(DeviceRow {
        id: "disk:3".into(),
        name: "NVMe".into(),
        ..Default::default()
    });
    let until = at + FRESH_FOR;
    let screen = frame(&ctx, &s, until, vec![]);
    assert!(screen.contains_key("Макс. сейчас: 44.5 °C"));
    assert!(screen.contains_key("44.5 °C"));
    let expired = frame(&ctx, &s, until + Duration::from_nanos(1), vec![]);
    assert!(expired.contains_key("Показания устарели"));
    assert!(!expired.contains_key("GPU 1") && !expired.contains_key("44.5 °C"));
    assert!(expired.contains_key("NVMe") && expired.contains_key("Ср. 25.0%"));
    for query in ["DISK:3", "накопители", "nvme"] {
        search(&ctx, query);
        let found = frame(&ctx, &s, until + Duration::from_millis(100), vec![]);
        assert!(found.contains_key("NVMe"), "{query}");
    }
    search(&ctx, "");
    let paused = frame(&ctx, &s, until + Duration::from_secs(2), vec![]);
    assert!(!paused.contains_key("NVMe") && !paused.contains_key("25%"));
    assert!(paused.contains_key("Ср. —"));
}

#[test]
fn chart_hides_stale_values_and_restores_unchanged_channels_at_the_same_color() {
    let ctx = context();
    let at = Instant::now();
    let mut s = Snapshot::default();
    s.thermal.updated_at = Some(at);
    for i in 0..5 {
        let v = 40. + i as f64;
        s.thermal.readings.push(Reading {
            id: format!("gpu:{i}"),
            label: format!("GPU {i}"),
            group: Group::Gpu,
            celsius: Some(v),
            trend: vec![v; TREND_LIMIT].into(),
            ..Default::default()
        });
    }
    let mut state = Sensors::default();
    for r in &s.thermal.readings[..4] {
        state.comparison.open_reading(r);
    }
    let key = egui::Id::unique("sensors");
    ctx.data_mut(|d| d.insert_temp(key, state));
    let full = frame(&ctx, &s, at, vec![]);
    for label in ["На графике: 4 из 4", "GPU 0", "GPU 3", "Убрать", "Добавить"]
    {
        assert!(full.contains_key(label), "{label}");
    }
    let later = at + FRESH_FOR + Duration::from_secs(1);
    let paused = frame(&ctx, &s, later, vec![]);
    assert!(paused.contains_key("Показания устарели"));
    assert!(!paused.contains_key("GPU 0") && !paused.contains_key("40.0 °C"));
    s.thermal.updated_at = Some(later);
    s.thermal.readings.remove(0);
    let resumed = frame(&ctx, &s, later, vec![]);
    assert!(resumed.contains_key("На графике: 3 из 4"));
    click(&ctx, &s, later, resumed["Добавить"]);
    let state = ctx.data(|d| d.get_temp::<Sensors>(key).unwrap());
    for (r, slot) in s.thermal.readings.iter().zip([1, 2, 3, 0]) {
        assert_eq!(state.comparison.index(r), Some(slot));
    }
}

#[test]
fn highlight_uses_only_enabled_temperature_limits_for_that_component() {
    let rule = |metric, threshold, enabled| AlertRule {
        metric,
        threshold,
        enabled,
        ..Default::default()
    };
    let mut config = AlertConfig {
        rules: vec![
            rule(AlertMetric::GpuTemp, 85., true),
            rule(AlertMetric::GpuTemp, 72., true),
            rule(AlertMetric::GpuTemp, 60., false),
            rule(AlertMetric::Gpu, 40., true),
            rule(AlertMetric::CpuTemp, 50., true),
        ],
        ..Default::default()
    };
    assert_eq!(threshold(&config, Group::Gpu), None);
    config.enabled = true;
    assert_eq!(threshold(&config, Group::Gpu), Some(72.));
    assert_eq!(threshold(&config, Group::Zones), None);
}
