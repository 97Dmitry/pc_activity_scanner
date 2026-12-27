//! Pure presentation helpers; no sampling, persistence or subprocess control.
pub mod dashboard;
pub mod history;
pub mod notifications;
pub mod table;
pub mod temperatures;
use crate::model::{Snapshot, format_bytes};
use eframe::egui;
use egui::Color32;

pub const ACCENT: Color32 = Color32::from_rgb(91, 227, 189);
pub const MUTED: Color32 = Color32::from_rgb(154, 170, 188);
pub const AMBER: Color32 = Color32::from_rgb(244, 188, 115);
pub const TEXT: Color32 = Color32::from_rgb(241, 245, 251);
pub const PANEL: Color32 = Color32::from_rgb(20, 26, 35);
pub const LINE: Color32 = Color32::from_rgb(37, 46, 58);
pub const COLORS: [Color32; 4] = [
    ACCENT,
    Color32::from_rgb(121, 174, 255),
    Color32::from_rgb(182, 161, 255),
    AMBER,
];

/// Fit numerical columns without wrapping; long names keep their full hover text.
fn cell(ui: &egui::Ui, rect: egui::Rect, text: &str, right: bool, size: f32, color: Color32) {
    let p = ui.painter_at(rect);
    let mut font = egui::FontId::proportional(size);
    let mut galley = p.layout_no_wrap(text.into(), font.clone(), color);
    if galley.size().x > rect.width() {
        font.size = (size * rect.width() / galley.size().x).max(11.);
        galley = p.layout_no_wrap(text.into(), font, color);
    }
    let x = if right {
        rect.right() - galley.size().x
    } else {
        rect.left()
    };
    p.galley(
        egui::pos2(x, rect.center().y - galley.size().y * 0.5),
        galley,
        color,
    );
}

pub fn card() -> egui::Frame {
    egui::Frame::new()
        .fill(PANEL)
        .corner_radius(14)
        .inner_margin(egui::Margin::symmetric(22, 16))
}

pub fn choice(ui: &mut egui::Ui, active: bool, label: &str) -> egui::Response {
    let button = egui::Button::new(egui::RichText::new(label).color(if active {
        Color32::from_rgb(9, 36, 29)
    } else {
        TEXT
    }))
    .min_size(egui::vec2(98., 34.));
    ui.add(if active { button.fill(ACCENT) } else { button })
}

pub fn section(ui: &mut egui::Ui, title: &str, body: impl FnOnce(&mut egui::Ui)) {
    let wide = ui.available_width() > 940.;
    ui.add_space(if wide { 25. } else { 11. });
    ui.label(
        egui::RichText::new(title)
            .size(if wide { 20. } else { 18. })
            .strong(),
    );
    ui.add_space(6.);
    ui.vertical(|ui| {
        card()
            .inner_margin(egui::Margin::symmetric(if wide { 24 } else { 17 }, 9))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                body(ui);
            })
    });
}

pub fn setting<R>(
    ui: &mut egui::Ui,
    label: &str,
    caption: &str,
    width: f32,
    control: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let h = if ui.available_width() > 650. {
        68.
    } else {
        56.
    };
    ui.horizontal(|ui| {
        let label_width = (ui.available_width() - width - 10.).max(1.);
        ui.allocate_ui_with_layout(
            egui::vec2(label_width, h),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_min_width(label_width);
                ui.spacing_mut().item_spacing.y = 4.;
                ui.add_space((h - 45.) / 2.);
                ui.label(egui::RichText::new(label).size(17.).color(TEXT));
                ui.label(egui::RichText::new(caption).size(14.).color(MUTED));
            },
        );
        ui.allocate_ui_with_layout(
            egui::vec2(width, h),
            egui::Layout::right_to_left(egui::Align::Center),
            control,
        )
        .inner
    })
    .inner
}

pub fn link_row(ui: &mut egui::Ui, label: &str, caption: &str, status: &str) -> bool {
    let start = ui.next_widget_position();
    setting(ui, label, caption, 155., |ui| {
        ui.label(egui::RichText::new("›").size(25.).color(MUTED));
        ui.colored_label(ACCENT, status);
    });
    let rect = egui::Rect::from_min_max(start, ui.min_rect().right_bottom());
    let response = ui.interact(rect, ui.scope_id().with(label), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if response.hovered() || response.has_focus() {
        ui.painter()
            .rect_stroke(rect.expand(3.), 6, (1., ACCENT), egui::StrokeKind::Inside);
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

pub fn toggle(ui: &mut egui::Ui, value: &mut bool, label: &str, caption: &str) -> egui::Response {
    setting(ui, label, caption, 46., |ui| switch(ui, value, label))
}

fn switch(ui: &mut egui::Ui, value: &mut bool, label: &str) -> egui::Response {
    let (r, mut response) = ui.allocate_exact_size(egui::vec2(46., 42.), egui::Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), *value, label)
    });
    let p = ui.painter();
    let center = r.right_center() - egui::vec2(23., 0.);
    p.rect_filled(
        egui::Rect::from_center_size(center, egui::vec2(46., 26.)),
        13,
        if *value {
            ACCENT
        } else {
            Color32::from_rgb(66, 81, 103)
        },
    );
    p.circle_filled(
        center + egui::vec2(if *value { 10. } else { -10. }, 0.),
        10.,
        if *value { PANEL } else { TEXT },
    );
    if response.has_focus() {
        p.rect_stroke(r, 6, (1., ACCENT), egui::StrokeKind::Inside);
    }
    response
}

pub fn configure(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = Color32::from_rgb(12, 16, 22);
    visuals.window_fill = PANEL;
    visuals.extreme_bg_color = Color32::from_rgb(30, 39, 51);
    // Keep labels readable in every widget state, including secondary text.
    let text = TEXT;
    visuals.weak_text_color = Some(MUTED);
    visuals.widgets.noninteractive.fg_stroke.color = text;
    visuals.widgets.inactive.fg_stroke.color = text;
    visuals.widgets.hovered.fg_stroke.color = egui::Color32::WHITE;
    visuals.widgets.active.fg_stroke.color = egui::Color32::WHITE;
    visuals.widgets.open.fg_stroke.color = egui::Color32::WHITE;
    visuals.faint_bg_color = egui::Color32::from_rgb(31, 42, 56);
    visuals.selection.bg_fill = Color32::from_rgb(23, 51, 47);
    visuals.selection.stroke = egui::Stroke::new(1.0, ACCENT);
    ctx.set_visuals(visuals);
    ctx.global_style_mut(|style| {
        style.spacing.item_spacing = egui::vec2(10.0, 7.0);
        style
            .text_styles
            .insert(egui::TextStyle::Heading, egui::FontId::proportional(20.0));
        style
            .text_styles
            .insert(egui::TextStyle::Body, egui::FontId::proportional(15.0));
        style
            .text_styles
            .insert(egui::TextStyle::Button, egui::FontId::proportional(15.0));
        style
            .text_styles
            .insert(egui::TextStyle::Small, egui::FontId::proportional(13.0));
        style
            .text_styles
            .insert(egui::TextStyle::Monospace, egui::FontId::monospace(14.0));
        style.visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, LINE);
        style.visuals.widgets.inactive.bg_fill = Color32::from_rgb(30, 39, 51);
        style.visuals.widgets.inactive.weak_bg_fill = style.visuals.widgets.inactive.bg_fill;
        style.visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(46, 66, 88);
        style.visuals.widgets.active.bg_fill = egui::Color32::from_rgb(42, 80, 105);
        style.visuals.widgets.inactive.bg_stroke = egui::Stroke::NONE;
        style.spacing.button_padding = egui::vec2(12.0, 7.0);
        style.visuals.widgets.inactive.corner_radius = 8.into();
        style.visuals.widgets.hovered.corner_radius = 8.into();
    });
}

pub fn live_summary(ui: &mut egui::Ui, snap: &Snapshot) {
    let ready = snap.updated_at.is_some();
    egui::CollapsingHeader::new(format!("Логические CPU ({})", snap.logical_cpu_count))
        .show(ui, |ui| {
            let mean = crate::model::logical_cpu_average(&snap.logical_cpus);
            ui.label(format!("Среднее логических CPU: {} · общий CPU: {}", format_pct(mean), format_pct(ready.then_some(snap.cpu_pct))));
            ui.small("Каждый логический CPU: 0–100%. CPU процессов нормализован по мощности всего хоста. Небольшие отличия среднего от общего возможны из-за округления и интервалов ОС.");
            if snap.logical_cpus.len() < snap.logical_cpu_count { ui.label(format!("Показаны {} из {} логических CPU", snap.logical_cpus.len(), snap.logical_cpu_count)); }
            let columns = ((ui.available_width()/100.0) as usize).clamp(2,16);
            egui::ScrollArea::vertical().id_salt("logical-cpu-scroll").max_height(180.0).show_rows(ui, 50.0, snap.logical_cpus.len().div_ceil(columns), |ui, visible| {
                egui::Grid::new("logical-cpu-grid").num_columns(columns).show(ui, |ui| {
                    for index in visible.start*columns .. (visible.end*columns).min(snap.logical_cpus.len()) {
                        let usage = &snap.logical_cpus[index];
                        ui.vertical(|ui| {
                            ui.small(format!("CPU {index}: {}", format_pct(*usage)));
                            if let Some(value) = usage { ui.add(egui::ProgressBar::new(value/100.0).desired_width(86.0).fill(ACCENT)); }
                            else { ui.monospace("—"); }
                        });
                        if (index+1)%columns == 0 { ui.end_row(); }
                    }
                });
            });
        });
    egui::CollapsingHeader::new("Накопители: физическая активность")
        .show(ui, |ui| {
            ui.label(&snap.disk_status);
            let mut disks = snap.devices.iter().collect::<Vec<_>>();
            let key = crate::metrics::MetricKind::DiskActive;
            disks.sort_by(|a,b| b.metrics.get(&key).copied().unwrap_or(-1.0).total_cmp(&a.metrics.get(&key).copied().unwrap_or(-1.0)));
            egui::Grid::new("physical-disks").striped(true).show(ui, |ui| {
                ui.label("Устройство"); ui.label("Чтение/с"); ui.label("Запись/с"); ui.label("Активность"); ui.end_row();
                for disk in disks {
                    ui.label(&disk.name).on_hover_text(&disk.id);
                    for kind in [crate::metrics::MetricKind::IoRead, crate::metrics::MetricKind::IoWrite, key] {
                        ui.label(kind.format(disk.metrics.get(&kind).copied()));
                    }
                    ui.end_row();
                }
            });
            ui.small("I/O процесса и активность накопителя — разные источники. Связь PID → диск не выводится предположительно.");
        });
}

fn format_pct(percent: Option<f32>) -> String {
    percent.map_or_else(|| "—".into(), |value| format!("{value:.1}%"))
}

fn format_optional_bytes(bytes: Option<u64>) -> String {
    bytes.map_or_else(|| "—".into(), format_bytes)
}
