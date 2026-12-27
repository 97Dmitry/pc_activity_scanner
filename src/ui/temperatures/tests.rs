use super::*;
use crate::alerts::{AlertMetric, AlertRule};
use crate::cpu::{Core, CoreId, CpuInfo};
use egui::{Context, Event, Pos2, RawInput, Shape};
use std::collections::HashMap;

fn context() -> Context {
    let ctx = Context::default();
    crate::ui::configure(&ctx);
    ctx
}

// Return only fully visible labels in the content area of a 960×600 window.
fn frame(ctx: &Context, s: &Snapshot, now: Instant, events: Vec<Event>) -> HashMap<String, Pos2> {
    labels(ctx, s, now, events).into_iter().collect()
}

fn labels(ctx: &Context, s: &Snapshot, now: Instant, events: Vec<Event>) -> Vec<(String, Pos2)> {
    labels_at_size(ctx, s, now, events, vec2(828., 540.))
}

fn labels_at_size(
    ctx: &Context,
    s: &Snapshot,
    now: Instant,
    events: Vec<Event>,
    size: egui::Vec2,
) -> Vec<(String, Pos2)> {
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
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

fn ryzen(now: Instant) -> Snapshot {
    let mut s = Snapshot {
        updated_at: Some(now),
        sample_seconds: 1.,
        logical_cpu_count: 16,
        logical_cpus: vec![Some(40.); 16],
        cpu: CpuInfo {
            brand: "AMD Ryzen 7 6800H with Radeon Graphics".into(),
            logical_ids: (0..16).collect(),
            cores: (0..8)
                .map(|i| Core {
                    id: CoreId {
                        package: 0,
                        number: i as u32,
                    },
                    threads: vec![i, i + 8],
                })
                .collect(),
        }
        .into(),
        ..Default::default()
    };
    s.logical_cpus[8] = Some(80.);
    s.thermal.updated_at = Some(now);
    let mut add = |id: &str, label: &str, value: f64, unit: &'static str, source: &str| {
        s.thermal.readings.push(Reading {
            group: Group::Cpu,
            id: id.into(),
            label: label.into(),
            source: source.into(),
            celsius: (unit == "°C").then_some(value),
            extra: (unit != "°C").then_some((value, unit)),
            trend: vec![value].into(),
            ..Default::default()
        });
    };
    let adl = "AMD ADL PMLog · AMD #0 · AMD Radeon(TM) Graphics [PCI 53:0:0]";
    add("adl:a:32", "Температура CPU", 87., "°C", adl);
    add("adl:a:33", "Мощность CPU", 6., "Вт", adl);
    add("adl:a:34", "Частота CPU", 3777., "МГц", adl);
    for id in (0..16).rev() {
        add(
            &format!("pdh:frequency:0,{id}"),
            &format!("CPU {id} · Частота"),
            if id == 8 { 2400. } else { 3200. },
            "МГц",
            "PDH Processor Frequency",
        );
    }
    let mut host = crate::thermal::ThermalSnapshot::default();
    host.update_host(&s.thermal, now, Some(42.5), 0, 0);
    s.host_trends = host.readings;
    s
}

// Separate WDDM and vendor readings, as on a laptop with both an APU and a
// discrete GPU. Their adapter indices are not cross-provider identities.
fn laptop(now: Instant) -> Snapshot {
    let mut s = ryzen(now);
    for (id, label, unit, value) in [
        ("wddm:a", "Температура · WDDM #0", "°C", 62.),
        ("wddm:b", "Температура · WDDM #1", "°C", 51.),
        ("adl:a:28", "Температура · AMD #0", "°C", 60.),
        ("nvidia:b", "Температура · NV #0", "°C", 50.),
        ("adl:a:19", "Загрузка · AMD #0", "%", 3.),
        ("nvidia:b:load", "Загрузка · NV #0", "%", 19.),
        ("adl:a:16", "Напряжение SoC · AMD #0", "В", 1.025),
        ("adl:a:21", "Напряжение GPU · AMD #0", "В", 1.290),
    ] {
        s.thermal.readings.push(Reading {
            group: Group::Gpu,
            id: id.into(),
            label: label.into(),
            celsius: (unit == "°C").then_some(value),
            extra: (unit != "°C").then_some((value, unit)),
            gpu_load: unit == "%",
            throttled: (id == "nvidia:b").then_some(false),
            trend: vec![value].into(),
            ..Default::default()
        });
    }
    s.thermal.readings.push(Reading {
        group: Group::Storage,
        id: "storage:0:0".into(),
        label: "Диск 0".into(),
        celsius: Some(37.),
        trend: vec![37.].into(),
        ..Default::default()
    });
    let mut host = crate::thermal::ThermalSnapshot::default();
    host.update_host(&s.thermal, now, Some(42.5), 14 << 30, 32 << 30);
    s.host_trends = host.readings;
    s
}

#[test]
fn compact_laptop_keeps_two_gpus_and_storage_visible_and_other_sources_accessible() {
    let ctx = context();
    let now = Instant::now();
    let s = laptop(now);
    let view = || frame(&ctx, &s, now, vec![]);
    let summary = view();
    for label in [
        "Макс. сейчас: 62.0 °C",
        "Температура · AMD #0",
        "Температура · NV #0",
        "Тепловой троттлинг неактивен",
        "Загрузка · AMD #0",
        "Загрузка · NV #0",
        "Занято из 32.0 ГиБ",
        "Накопители",
        "37.0 °C",
        "CPU 15",
    ] {
        assert!(summary.contains_key(label), "{label}");
    }
    assert!(!summary.contains_key("1.025 В"));
    search(&ctx, "напряжение");
    let found = view();
    assert!(found.contains_key("1.025 В") && found.contains_key("1.290 В"));
    assert!(!found.contains_key(CPU_TITLE));
    search(&ctx, "");
    assert!(!view().contains_key("1.025 В"));
    click(&ctx, &s, now, view()[CPU_TITLE]);
    click(&ctx, &s, now, view()[GPU_DETAILS]);
    let open = view();
    assert!(open.contains_key("1.025 В") && open.contains_key("1.290 В"));
    assert!(open.contains_key("Температура · WDDM #1"));
}

#[test]
fn resizing_past_the_compact_breakpoint_keeps_the_laptop_summary_visible() {
    let now = Instant::now();
    let ctx = context();
    let s = laptop(now);
    // Content area after the navigation rail, margins and bottom status bar.
    for size in [vec2(1000., 660.), vec2(1088., 708.), vec2(1162., 840.)] {
        let screen = labels_at_size(&ctx, &s, now, vec![], size);
        for label in [
            "AMD Ryzen 7 6800H",
            CPU_DETAILS,
            GPU_DETAILS,
            "Диск 0",
            "CPU 15",
        ] {
            assert!(
                screen.iter().any(|(text, _)| text == label),
                "{label}: {size:?}"
            );
        }
    }
}

#[test]
fn warming_up_the_cpu_trend_does_not_report_an_unsupported_cpu() {
    let ctx = context();
    let now = Instant::now();
    let mut s = ryzen(now);
    s.thermal.readings.clear();
    s.host_trends.clear();
    let screen = frame(&ctx, &s, now, vec![]);
    assert!(screen.contains_key("Загрузка CPU"));
    assert!(screen.contains_key("Ждём следующий замер"));
    let stale = frame(&ctx, &s, now + FRESH_FOR + Duration::from_secs(1), vec![]);
    assert!(!stale.contains_key("Ждём следующий замер"));
}

#[test]
fn ryzen_overview_opens_core_details_without_exposing_driver_addresses_or_fake_temperatures() {
    let ctx = context();
    let now = Instant::now();
    let s = ryzen(now);
    let view = || frame(&ctx, &s, now, vec![]);
    let summary = view();
    for label in [
        "AMD Ryzen 7 6800H",
        "8 ядер · 16 потоков",
        "Температура CPU",
        "87.0 °C",
        "Мощность CPU",
        "Загрузка CPU",
        "Средняя частота",
        "3150 МГц",
        "Ядра и датчики",
    ] {
        assert!(summary.contains_key(label), "{label}");
    }
    assert!(
        !summary
            .keys()
            .any(|s| s.contains("PCI") || s.contains("Radeon"))
    );
    assert!(!summary.contains_key("Ядро 0") && !summary.contains_key("Частота CPU"));
    click(&ctx, &s, now, summary["Ядра и датчики"]);
    let opened = view();
    for label in [
        "Ядро 0",
        "Ядро 7",
        "60%",
        "2400–3200 МГц",
        "Частота CPU",
        "3777 МГц",
    ] {
        assert!(opened.contains_key(label), "{label}");
    }
    assert!(opened.keys().any(|s| s.contains("температура ядер")));
    assert!(!opened.contains_key("CPU 0 · Частота"));
    for query in ["6800H", "pci 53:0", "ADL"] {
        search(&ctx, query);
        assert!(view().contains_key("Частота CPU"));
    }
    search(&ctx, "pdh");
    let frequencies = view();
    assert!(frequencies["CPU 2 · Частота"].y < frequencies["CPU 10 · Частота"].y);
    search(&ctx, "");
    assert!(view().contains_key("Ядро 7"));
    click(&ctx, &s, now, view()["Ядра и датчики"]);
    assert!(!view().contains_key("Ядро 0"));
}

#[test]
fn core_tiles_require_complete_threads_and_age_clocks_separately_from_usage() {
    let ctx = context();
    let now = Instant::now();
    let mut s = ryzen(now);
    let first = frame(&ctx, &s, now, vec![]);
    click(&ctx, &s, now, first[CPU_DETAILS]);
    let valid = frame(&ctx, &s, now, vec![]);
    assert!(valid.contains_key("60%") && valid.contains_key("2400–3200 МГц"));

    let later = now + FRESH_FOR + Duration::from_millis(1);
    s.updated_at = Some(later);
    let only_load = frame(&ctx, &s, later, vec![]);
    assert!(only_load.contains_key("60%") && !only_load.contains_key("2400–3200 МГц"));
    s.updated_at = Some(now);
    s.thermal.updated_at = Some(later);
    let only_clocks = frame(&ctx, &s, later, vec![]);
    assert!(!only_clocks.contains_key("60%") && only_clocks.contains_key("2400–3200 МГц"));

    s.updated_at = Some(later);
    s.logical_cpus[0] = None;
    let thread = s
        .thermal
        .readings
        .iter_mut()
        .find(|r| r.frequency_cpu() == Some(0))
        .unwrap();
    thread.id = "pdh:frequency:1,0".into();
    let incomplete = frame(&ctx, &s, later, vec![]);
    assert!(!incomplete.contains_key("60%"));
    assert!(!incomplete.contains_key("2400–3200 МГц"));
    assert!(!incomplete.contains_key("2400 МГц"));
    assert!(incomplete.contains_key("3200 МГц"));
}

#[test]
fn core_temperatures_need_a_unique_matching_package_and_core() {
    let ctx = context();
    let now = Instant::now();
    let mut s = ryzen(now);
    let mut sensor = Reading {
        group: Group::Cpu,
        id: "hwmon:a/temp2".into(),
        label: "Ядро 0 · пакет 0".into(),
        core: Some(s.cpu.cores[0].id),
        celsius: Some(52.5),
        trend: vec![52.5].into(),
        ..Default::default()
    };
    sensor.core.as_mut().unwrap().package = 1;
    s.thermal.readings.push(sensor.clone());
    let first = frame(&ctx, &s, now, vec![]);
    click(&ctx, &s, now, first[CPU_DETAILS]);
    let on_tile = |s: &Snapshot| {
        let visible = labels(&ctx, s, now, vec![]);
        let (_, core) = visible.iter().find(|(text, _)| text == "Ядро 0").unwrap();
        visible
            .iter()
            .any(|(text, pos)| text == "52.5 °C" && (pos.y - core.y).abs() < 2. && pos.x < 280.)
    };
    let unavailable = |s: &Snapshot| {
        frame(&ctx, s, now, vec![])
            .keys()
            .any(|label| label.contains("температура ядер"))
    };
    assert!(!on_tile(&s));
    assert!(unavailable(&s));
    sensor.core = Some(s.cpu.cores[0].id);
    sensor.id = "hwmon:b/temp2".into();
    s.thermal.readings.push(sensor.clone());
    assert!(on_tile(&s));
    assert!(!unavailable(&s));
    sensor.id = "hwmon:c/temp2".into();
    s.thermal.readings.push(sensor);
    assert!(!on_tile(&s));
    assert!(unavailable(&s));
}

#[test]
fn a_driver_clock_is_not_an_os_mean_and_cpu_voltage_is_in_the_details() {
    let ctx = context();
    let now = Instant::now();
    let mut s = ryzen(now);
    s.thermal.readings.retain(|r| !r.per_cpu_frequency());
    s.host_trends.retain(|r| r.id != "host:frequency");
    s.thermal.readings.push(Reading {
        group: Group::Cpu,
        id: "hwmon:test/in0".into(),
        label: "CPU · Vcore".into(),
        source: "zenpower".into(),
        extra: Some((1.112, "В")),
        trend: vec![1.112].into(),
        ..Default::default()
    });
    let summary = frame(&ctx, &s, now, vec![]);
    assert!(summary.contains_key("3777 МГц") && summary.contains_key("Частота CPU"));
    assert!(!summary.contains_key("Средняя частота") && !summary.contains_key("1.112 В"));
    click(&ctx, &s, now, summary[CPU_DETAILS]);
    let open = frame(&ctx, &s, now, vec![]);
    assert!(open.contains_key("1.112 В") && open.contains_key("Недоступна температура ядер."));
    assert!(!open.contains_key(FREQUENCY_TITLE));
    click(&ctx, &s, now, open["CPU · Vcore"]);
    let chart = frame(&ctx, &s, now, vec![]);
    assert!(chart.contains_key("1.112 В") && chart.contains_key("На графике: 1 из 4"));
}

#[test]
fn incomplete_topology_keeps_logical_readings_without_inventing_sibling_pairs() {
    let ctx = context();
    let now = Instant::now();
    let mut s = ryzen(now);
    std::sync::Arc::get_mut(&mut s.cpu).unwrap().cores.clear();
    let view = || frame(&ctx, &s, now, vec![]);
    let summary = view();
    assert!(summary.contains_key("16 потоков") && !summary.contains_key("8 ядер · 16 потоков"));
    click(&ctx, &s, now, summary[CPU_DETAILS]);
    let open = view();
    assert!(open.contains_key("Не удалось сопоставить потоки с ядрами."));
    assert!(!open.contains_key("Ядро 0") && open.contains_key("CPU 15"));
    click(&ctx, &s, now, open[FREQUENCY_TITLE]);
    assert!(view().contains_key("CPU 0 · Частота"));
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
    assert!(!view().contains_key(FREQUENCY_TITLE));
    click(&ctx, &s, now, view()[CPU_DETAILS]);
    assert!(!view().contains_key("Ядро 0"));
    click(&ctx, &s, now, view()[FREQUENCY_TITLE]);
    assert!(view().contains_key("Ядро 0"));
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
