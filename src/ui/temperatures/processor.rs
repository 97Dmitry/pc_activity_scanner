//! Compact CPU overview and on-demand details. Only join readings by OS IDs.
use super::{
    ACCENT, CPU_DETAILS, FREQUENCY_TITLE, MUTED, PANEL, Reading, Readings, Snapshot, TEXT, band,
    cell, details, format_pct, logical_cpu_average, usage_bar,
};
use crate::cpu::{Core, CoreId, CpuInfo};
use eframe::egui::{Color32, Rect, Sense, Ui, vec2};
use std::collections::BTreeMap;

#[derive(Clone, Default)]
pub(super) struct State {
    open: bool,
    frequencies: bool,
}

pub(super) fn short_brand(brand: &str) -> &str {
    brand
        .split_once(" with Radeon ")
        .or_else(|| brand.split_once(" w/ Radeon "))
        .map_or(brand, |(cpu, _)| cpu)
}

fn count(n: usize, forms: [&str; 3]) -> String {
    let word = match (n % 100, n % 10) {
        (11..=14, _) => forms[2],
        (_, 1) => forms[0],
        (_, 2..=4) => forms[1],
        _ => forms[2],
    };
    format!("{n} {word}")
}

fn counts(s: &Snapshot) -> String {
    let threads = count(s.logical_cpu_count, ["поток", "потока", "потоков"]);
    if !s.cpu.cores.is_empty() {
        let cores = count(s.cpu.cores.len(), ["ядро", "ядра", "ядер"]);
        format!("{cores} · {threads}")
    } else if s.logical_cpu_count > 0 {
        threads
    } else {
        String::new()
    }
}

// Host trends begin on the next poll if the first interval was incomplete.
// Never fill the gap with a faster, unaligned logical-CPU sample.
pub(super) fn waiting_for_load(data: &Readings<'_>) -> bool {
    data.live && data.snapshot.logical_cpu_count > 0 && data.snapshot.thermal.fresh(data.now)
}

pub(super) fn show(
    ui: &mut Ui,
    data: &Readings<'_>,
    readings: &[&Reading],
    limit: Option<f64>,
    state: &mut State,
    mut row: impl FnMut(&mut Ui, &Reading),
) -> Option<usize> {
    // Keep the initial rows stable even when the hottest sensor changes.
    // A driver clock can stand alone, but it is never the OS frequency mean.
    let mut primary = [None; 4];
    let mut extra = Vec::new();
    let mut frequencies = Vec::new();
    let has_mean = readings.iter().any(|r| r.id == "host:frequency");
    for &r in readings {
        if r.per_cpu_frequency() {
            frequencies.push(r);
            continue;
        }
        let slot = match (r.id.as_str(), r.measurement().1) {
            (_, "°C") if r.core.is_none() => Some(0),
            (_, "Вт") => Some(1),
            ("host:cpu", _) => Some(2),
            ("host:frequency", _) => Some(3),
            (_, "МГц") if !has_mean => Some(3),
            _ => None,
        };
        if let Some(i) = slot
            && primary[i].is_none()
        {
            primary[i] = Some(r);
        } else {
            extra.push(r);
        }
    }
    let h = data.row_height;
    for (i, reading) in primary.into_iter().enumerate() {
        if let Some(reading) = reading {
            row(ui, reading);
        } else if i == 2 && waiting_for_load(data) {
            let rect = band(ui, h, PANEL);
            let size = if data.compact { 13. } else { 15. };
            cell(ui, rect, "Загрузка CPU", false, size, TEXT);
            let message = rect.with_min_x(rect.left() + rect.width() * 0.29);
            cell(ui, message, "Ждём следующий замер", false, size, MUTED);
        }
    }
    let s = data.snapshot;
    if (s.logical_cpu_count == 0 && extra.is_empty() && frequencies.is_empty())
        || !details(ui, CPU_DETAILS, &counts(s), ACCENT, h, &mut state.open)
    {
        return None;
    }
    let channels = Channels::from_rows(readings, &s.cpu);
    let hovered = grid(ui, data, &channels, limit);
    for reading in extra {
        row(ui, reading);
    }
    if !frequencies.is_empty()
        && details(
            ui,
            FREQUENCY_TITLE,
            &frequencies.len().to_string(),
            ACCENT,
            h,
            &mut state.frequencies,
        )
    {
        for reading in frequencies {
            row(ui, reading);
        }
    }
    hovered
}

#[derive(Default)]
struct Channels<'a> {
    frequencies: BTreeMap<u32, Option<f64>>,
    temperatures: BTreeMap<CoreId, Option<&'a Reading>>,
    voltage: bool,
}

impl<'a> Channels<'a> {
    fn from_rows(rows: &[&'a Reading], cpu: &CpuInfo) -> Self {
        let mut result = Self::default();
        for &r in rows {
            // If two channels claim the same ID, leave them individually
            // accessible in the table without arbitrarily choosing one.
            if let Some(cpu) = r.frequency_cpu() {
                let value = r.extra.map(|(v, _)| v).filter(|v| v.is_finite() && *v > 0.);
                result
                    .frequencies
                    .entry(cpu)
                    .and_modify(|v| *v = None)
                    .or_insert(value);
            }
            if let Some(core) = r.core
                && r.celsius.is_some_and(f64::is_finite)
            {
                result
                    .temperatures
                    .entry(core)
                    .and_modify(|v| *v = None)
                    .or_insert(Some(r));
            }
            result.voltage |= matches!(r.extra, Some((v, "В")) if v.is_finite());
        }
        // Raw channels remain searchable even if none can be shown on a tile.
        result.temperatures.retain(|id, value| {
            value.is_some() && cpu.cores.binary_search_by_key(id, |core| core.id).is_ok()
        });
        result
            .frequencies
            .retain(|id, value| value.is_some() && cpu.logical_ids.binary_search(id).is_ok());
        result
    }

    fn frequency(&self, s: &Snapshot, i: usize) -> Option<f64> {
        self.frequencies
            .get(s.cpu.logical_ids.get(i)?)
            .copied()
            .flatten()
    }

    fn range(&self, s: &Snapshot, core: &Core) -> Option<(f64, f64)> {
        let mut threads = core.threads.iter();
        let first = self.frequency(s, *threads.next()?)?;
        threads.try_fold((first, first), |(min, max), &i| {
            let v = self.frequency(s, i)?;
            Some((min.min(v), max.max(v)))
        })
    }
}

fn frequency_text(range: Option<(f64, f64)>) -> String {
    match range {
        Some((lo, hi)) if lo.round() != hi.round() => format!("{lo:.0}–{hi:.0} МГц"),
        Some((lo, _)) => format!("{lo:.0} МГц"),
        None => "—".into(),
    }
}

fn grid(
    ui: &mut Ui,
    data: &Readings<'_>,
    channels: &Channels<'_>,
    limit: Option<f64>,
) -> Option<usize> {
    let s = data.snapshot;
    let cores = &s.cpu.cores;
    let size = if data.compact { 13. } else { 15. };
    let step = if data.compact { 45. } else { 55. };
    let gap = 6.;
    let width = (ui.available_width() - gap) * 0.5;
    let height = cores.len().div_ceil(2) as f32 * step;
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let multi = cores
        .first()
        .zip(cores.last())
        .is_some_and(|(a, b)| a.id.package != b.id.package);
    let mut hovered = None;
    for (index, core) in cores.iter().enumerate() {
        let pos = area.min
            + vec2(
                (index % 2) as f32 * (width + gap),
                (index / 2) as f32 * step + gap,
            );
        let tile = Rect::from_min_size(pos, vec2(width, step - gap));
        if ui.is_rect_visible(tile) && core_tile(ui, tile, core, multi, data, channels, limit) {
            hovered = Some(index);
        }
    }
    let note = if cores.is_empty() {
        "Не удалось сопоставить потоки с ядрами."
    } else if !s.thermal.fresh(data.now) {
        ""
    } else {
        match (channels.temperatures.is_empty(), channels.voltage) {
            (true, false) => "Недоступны: температура ядер и напряжение CPU.",
            (true, true) => "Недоступна температура ядер.",
            (false, false) => "Недоступно напряжение CPU.",
            (false, true) => "",
        }
    };
    if !note.is_empty() {
        let r = band(ui, size + 14., ui.visuals().panel_fill);
        cell(ui, r, note, false, size, MUTED);
    } else {
        ui.add_space(gap);
    }
    hovered
}

fn core_tile(
    ui: &mut Ui,
    tile: Rect,
    core: &Core,
    multi: bool,
    data: &Readings<'_>,
    channels: &Channels<'_>,
    limit: Option<f64>,
) -> bool {
    let s = data.snapshot;
    let size = if data.compact { 13. } else { 15. };
    let response = ui.interact(
        tile,
        ui.scope_id()
            .with(("core", core.id.package, core.id.number)),
        Sense::hover(),
    );
    let hovered = response.hovered();
    ui.painter().rect_filled(
        tile,
        6,
        if hovered {
            ui.visuals().faint_bg_color
        } else {
            PANEL
        },
    );
    let loads: Vec<_> = core.threads.iter().map(|&i| data.thread_load(i)).collect();
    let mean = logical_cpu_average(&loads);
    let mut line = tile.shrink2(vec2(10., 0.));
    line.max.y -= 10.;
    let bar = Rect::from_min_size(line.min + vec2(0., line.height()), vec2(line.width(), 4.));
    let color = usage_bar(ui, bar, mean);
    let name = if multi {
        format!("Ядро {}:{}", core.id.package, core.id.number)
    } else {
        format!("Ядро {}", core.id.number)
    };
    let part = |a: f32, b: f32| {
        Rect::from_min_size(
            line.min + vec2(line.width() * a, 0.),
            vec2(line.width() * (b - a), line.height()),
        )
    };
    let has_temp = !channels.temperatures.is_empty();
    let has_clock = !channels.frequencies.is_empty();
    let load_end = match (has_temp, has_clock) {
        (true, true) => 0.37,
        (false, true) => 0.55,
        (true, false) => 0.70,
        _ => 1.,
    };
    cell(ui, part(0., load_end - 0.15), &name, false, size, TEXT);
    cell(
        ui,
        part(load_end - 0.14, load_end),
        &mean.map_or_else(|| "—".into(), |v| format!("{v:.0}%")),
        true,
        size,
        color,
    );
    if has_clock {
        let clock = frequency_text(channels.range(s, core));
        cell(
            ui,
            part(load_end + 0.02, if has_temp { 0.76 } else { 1. }),
            &clock,
            true,
            size,
            MUTED,
        );
    }
    let temperature = channels.temperatures.get(&core.id).copied().flatten();
    if has_temp {
        let value = temperature.and_then(|r| r.celsius);
        let warning = value.zip(limit).is_some_and(|(t, limit)| t >= limit);
        let label = value.map_or_else(|| "—".into(), |t| format!("{t:.1} °C"));
        cell(
            ui,
            part(0.78, 1.),
            &label,
            true,
            size,
            if warning { Color32::LIGHT_RED } else { TEXT },
        );
    }
    response.on_hover_ui(|ui| {
        ui.strong(format!("{name} · {}", format_pct(mean)));
        if multi {
            ui.label(format!(
                "Пакет {} · ядро {}",
                core.id.package, core.id.number
            ));
        }
        for (&i, load) in core.threads.iter().zip(loads) {
            if let Some(id) = s.cpu.logical_ids.get(i) {
                let mut line = format!("CPU {id} · {}", format_pct(load));
                if has_clock {
                    let frequency = frequency_text(channels.frequency(s, i).map(|v| (v, v)));
                    line.push_str(&format!(" · {frequency}"));
                }
                ui.label(line);
            }
        }
        ui.weak("Загрузка — среднее по потокам ядра.");
        if has_clock {
            ui.weak("Частоты потоков по данным ОС.");
        }
        if let Some(r) = temperature {
            super::describe(ui, r);
        }
    });
    hovered
}
