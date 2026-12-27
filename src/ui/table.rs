//! One scroll viewport keeps the fixed header, name/PID and virtual rows aligned.
use super::{ACCENT, LINE, MUTED, TEXT, format_optional_bytes, format_pct};
use crate::model::{ProcessIdentity, ProcessRow, ProcessView, SortColumn, SortOrder, format_rate};
use eframe::egui::{self, Align2, CursorIcon, FontId, Rect, Sense, Ui, pos2, vec2};

const HEADER: f32 = 34.;
const ROW: f32 = 37.;
const PID_WIDTH: f32 = 74.;

#[derive(Default)]
pub struct ProcessTable {
    widths: [Option<f32>; SortColumn::ALL.len()],
    pub reveal: bool,
}

struct Column {
    index: usize,
    kind: SortColumn,
    label: &'static str,
    left: f32,
    width: f32,
}

impl Column {
    fn pinned(&self) -> bool {
        matches!(self.kind, SortColumn::Name | SortColumn::Pid)
    }

    fn rect(&self, viewport: Rect, offset: f32, top: f32, height: f32) -> Rect {
        let x = viewport.left() + self.left - if self.pinned() { 0. } else { offset };
        Rect::from_min_size(pos2(x, top), vec2(self.width, height))
    }
}

impl ProcessTable {
    fn layout(&self, width: f32, visible: &[SortColumn], sorted: SortColumn) -> Vec<Column> {
        let mut left = 0.;
        let mut columns: Vec<Column> = Vec::new();
        let defaults = visible == SortColumn::BASIC;
        for (index, (kind, label)) in SortColumn::ALL.into_iter().enumerate() {
            // A jump may reveal a hidden metric without changing saved preferences.
            if kind != SortColumn::Name && kind != sorted && !visible.contains(&kind) {
                continue;
            }
            let initial = match kind {
                SortColumn::Name => (width * 0.31).clamp(172., 380.),
                SortColumn::Pid => PID_WIDTH,
                SortColumn::Cpu | SortColumn::Gpu => 88.,
                SortColumn::Metric(_) => 140.,
                _ => 115.,
            };
            let extra = if defaults && visible.contains(&sorted) && index >= 2 {
                ((width - columns[0].width - PID_WIDTH - 2. * 88. - 3. * 115.) / 5.).max(0.)
            } else {
                0.
            };
            let width = self.widths[index].unwrap_or(initial + extra);
            columns.push(Column {
                index,
                kind,
                label,
                left,
                width,
            });
            left += width;
        }
        columns
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        rows: &[ProcessRow],
        sort: &mut SortOrder,
        selected: &mut Option<ProcessIdentity>,
        visible: &[SortColumn],
        view: &mut ProcessView,
    ) {
        let columns = self.layout(ui.available_width() - 12., visible, sort.column);
        let width = columns.iter().map(|c| c.width).sum::<f32>();
        let fixed: f32 = columns
            .iter()
            .take_while(|c| c.pinned())
            .map(|c| c.width)
            .sum();
        let mut area = egui::ScrollArea::both()
            .id_salt("process-table")
            .auto_shrink([false, false])
            .min_scrolled_height(60.);
        if std::mem::take(&mut self.reveal) {
            let index =
                selected.and_then(|id| rows.iter().position(|r| !r.is_group && r.identity() == id));
            let y = index.map_or(0., |i| (i as f32 * ROW - ROW).max(0.));
            let right = columns
                .iter()
                .find(|c| c.kind == sort.column)
                .map_or(0., |c| c.left + c.width);
            area = area.scroll_offset(vec2((right - ui.available_width() + 16.).max(0.), y));
        }
        area.show_viewport(ui, |ui, viewport| {
            let origin = ui.max_rect().min;
            ui.set_min_size(vec2(width, HEADER + ROW * rows.len() as f32));
            let screen = viewport.translate(origin.to_vec2());
            let mut body = screen;
            body.min.y += HEADER;
            let mut metrics = screen;
            metrics.min.x += fixed;
            let offset = viewport.left();
            for col in &columns {
                let clip = if col.pinned() { screen } else { metrics };
                let rect = col.rect(screen, offset, screen.top(), HEADER);
                if rect.intersects(clip) {
                    self.header(ui, col, rect, clip, sort);
                }
            }
            let first = (viewport.top() / ROW).floor() as usize;
            let last = ((viewport.bottom() - HEADER) / ROW).ceil() as usize;
            for (i, row) in rows.iter().enumerate().take(last).skip(first) {
                let y = origin.y + HEADER + ROW * i as f32;
                let rect = Rect::from_min_size(pos2(screen.left(), y), vec2(screen.width(), ROW));
                let active = !row.is_group && *selected == Some(row.identity());
                let id = ui
                    .scope_id()
                    .with((row.is_group, row.identity(), &row.name));
                let response = ui
                    .interact(rect.intersect(body), id, Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                response.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::Button, true, active, &row.name)
                });
                if active || response.hovered() || response.has_focus() {
                    ui.painter_at(body).rect_filled(
                        rect,
                        4,
                        if active {
                            ui.visuals().selection.bg_fill
                        } else {
                            ui.visuals().faint_bg_color
                        },
                    );
                }
                if response.clicked() {
                    if row.is_group {
                        view.toggle_group(&row.name);
                    } else if row.lifetime.is_some() {
                        *selected = Some(row.identity());
                    }
                    ui.ctx().request_repaint();
                }
                response.context_menu(|ui| copy_menu(ui, row));
                let pointer = response.hover_pos();
                response.on_hover_ui(|ui| {
                    ui.strong(&row.name);
                    if let Some(pos) = pointer
                        && let Some(c) = columns.iter().find(|c| {
                            (c.pinned() || metrics.contains(pos))
                                && c.rect(screen, offset, y, ROW).contains(pos)
                        })
                        && c.kind != SortColumn::Name
                    {
                        ui.label(format!("{}: {}", c.label, value(row, c.kind)));
                    }
                    if !row.executable.is_empty() {
                        ui.label(&row.executable);
                    }
                    if !row.is_group && row.lifetime.is_none() {
                        ui.weak("Время запуска не подтверждено. Карточка процесса недоступна.");
                    }
                });
                for col in &columns {
                    let cell = col.rect(screen, offset, y, ROW);
                    let clip = cell.intersect(if col.pinned() {
                        body
                    } else {
                        metrics.intersect(body)
                    });
                    if !clip.is_positive() {
                        continue;
                    }
                    if col.kind == SortColumn::Name {
                        name_cell(ui, cell, clip, row, view);
                    } else {
                        let text = value(row, col.kind);
                        let color = if text == "—" {
                            MUTED
                        } else if col.kind == sort.column {
                            ACCENT
                        } else {
                            TEXT
                        };
                        number_cell(ui, cell, clip, text, color);
                    }
                }
            }
            ui.painter_at(screen)
                .hline(screen.x_range(), body.top(), (1., LINE));
            if width > screen.width() {
                ui.painter_at(screen)
                    .vline(metrics.left(), screen.y_range(), (1., LINE));
            }
        });
    }

    fn header(&mut self, ui: &Ui, col: &Column, rect: Rect, clip: Rect, sort: &mut SortOrder) {
        let id = ui.scope_id().with(("column", col.index));
        let response = ui
            .interact(
                rect.shrink2(vec2(4., 0.)).intersect(clip),
                id,
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, col.label));
        let active = sort.column == col.kind;
        let visible = rect.intersect(clip);
        let p = ui.painter_at(visible);
        let color = if active || response.hovered() {
            ACCENT
        } else {
            MUTED
        };
        let name = col.kind == SortColumn::Name;
        let right = visible.right() - if active { 23. } else { 10. };
        let width = right - visible.left() - 8.;
        if width >= 14. {
            let text = p.layout_job(single_line(col.label.into(), width, 14., color));
            let x = if name {
                visible.left() + 8.
            } else {
                right - text.size().x
            };
            if active {
                let center = pos2(x + text.size().x + 9., visible.center().y);
                let dy = if sort.descending { 3. } else { -3. };
                p.add(egui::Shape::convex_polygon(
                    vec![
                        center + vec2(-4., -dy),
                        center + vec2(4., -dy),
                        center + vec2(0., dy),
                    ],
                    ACCENT,
                    egui::Stroke::NONE,
                ));
            }
            p.galley(
                pos2(x, visible.center().y - text.size().y / 2.),
                text,
                color,
            );
        }
        if response.clicked() {
            sort.select(col.kind);
            ui.ctx().request_repaint();
        }
        response.on_hover_text(match col.kind {
            SortColumn::Ram => "Resident RAM: Linux VmRSS / Windows working set. Общие страницы могут учитываться несколько раз.",
            SortColumn::Cpu => "CPU нормализован по всем логическим процессорам хоста. Первый интервал и недоступные счётчики неизвестны.",
            SortColumn::Gpu => "Максимум доступных GPU-движков процесса. Для группы — максимум участников.",
            SortColumn::Metric(kind) => kind.description(),
            _ => col.label,
        });
        if !name {
            let handle = Rect::from_center_size(rect.right_center(), vec2(8., HEADER));
            let drag = ui
                .interact(
                    handle.intersect(clip),
                    id.with("resize"),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(CursorIcon::ResizeHorizontal);
            if drag.dragged() {
                let (min, max) = if col.kind == SortColumn::Pid {
                    (PID_WIDTH, 110.)
                } else {
                    (85., 340.)
                };
                self.widths[col.index] = Some((col.width + drag.drag_delta().x).clamp(min, max));
            } else if drag.double_clicked() {
                self.widths[col.index] = None;
            }
            ui.painter_at(clip).vline(
                rect.right(),
                rect.top() + 7. ..=rect.bottom() - 7.,
                (1., if drag.hovered() { ACCENT } else { LINE }),
            );
        }
    }
}

fn number_cell(ui: &Ui, cell: Rect, clip: Rect, text: String, color: egui::Color32) {
    let p = ui.painter_at(clip);
    let galley = p.layout_no_wrap(text, FontId::monospace(14.), color);
    let right = cell.right_center() - vec2(10., 0.);
    let start = right - vec2(galley.size().x, galley.size().y / 2.);
    // Never show the tail of a number as a smaller value under the pinned
    // columns. The row tooltip still contains the full measurement.
    if start.x >= clip.left() && right.x <= clip.right() {
        p.galley(start, galley, color);
    } else if clip.width() >= 26. {
        p.text(
            clip.center(),
            Align2::CENTER_CENTER,
            "…",
            FontId::proportional(14.),
            MUTED,
        );
    }
}

fn name_cell(ui: &Ui, rect: Rect, clip: Rect, row: &ProcessRow, view: &ProcessView) {
    let p = ui.painter_at(clip);
    let depth = (row.view_depth as f32 * 14.).min(rect.width() * 0.5);
    let start = rect.left_center() + vec2(12. + depth, 0.);
    if row.is_group {
        let points = if view.is_group_expanded(&row.name) {
            [vec2(-5., -3.), vec2(5., -3.), vec2(0., 4.)]
        } else {
            [vec2(-3., -5.), vec2(-3., 5.), vec2(4., 0.)]
        };
        p.add(egui::Shape::convex_polygon(
            points.into_iter().map(|d| start + d).collect(),
            MUTED,
            egui::Stroke::NONE,
        ));
    }
    let name = if row.count > 1 {
        format!("{} ({})", row.name, row.count)
    } else {
        row.name.clone()
    };
    let text = p.layout_job(single_line(name, rect.right() - start.x - 20., 15., TEXT));
    p.galley(start + vec2(12., -text.size().y / 2.), text, TEXT);
}

fn single_line(text: String, width: f32, size: f32, color: egui::Color32) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::simple_singleline(text, FontId::proportional(size), color);
    job.wrap.max_width = width.max(1.);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job
}

pub fn value(row: &ProcessRow, column: SortColumn) -> String {
    match column {
        SortColumn::Name => row.name.clone(),
        SortColumn::Pid if row.pid == 0 => "—".into(),
        SortColumn::Pid => row.pid.to_string(),
        SortColumn::Metric(kind) => kind.format(row.metrics.get(&kind).copied()),
        SortColumn::Cpu => format_pct(row.cpu_pct),
        SortColumn::Gpu => format_pct(row.gpu_pct),
        SortColumn::Ram => format_optional_bytes(row.ram_bytes),
        SortColumn::GpuMemory => format_optional_bytes(row.gpu_memory_bytes),
        SortColumn::Down => format_rate(row.down_bps),
        SortColumn::Up => format_rate(row.up_bps),
        SortColumn::TotalDown => format_optional_bytes(row.downloaded_bytes),
        SortColumn::TotalUp => format_optional_bytes(row.uploaded_bytes),
    }
}

fn copy_menu(ui: &mut Ui, row: &ProcessRow) {
    if ui.button("Копировать имя").clicked() {
        ui.ctx().copy_text(row.name.clone());
        ui.close();
    }
    if row.pid != 0 && ui.button("Копировать PID").clicked() {
        ui.ctx().copy_text(row.pid.to_string());
        ui.close();
    }
    if !row.executable.is_empty() && ui.button("Копировать путь").clicked() {
        ui.ctx().copy_text(row.executable.clone());
        ui.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frozen_columns_remain_interactive_after_revealing_a_hidden_metric() {
        let mut table = ProcessTable {
            reveal: true,
            ..Default::default()
        };
        let mut sort = SortOrder {
            column: SortColumn::TotalUp,
            descending: true,
        };
        let visible = SortColumn::BASIC;
        let columns = table.layout(500., &visible, sort.column);
        assert_eq!(columns.last().unwrap().kind, SortColumn::TotalUp);
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(512., 220.));
        let cell_x = |col: &Column, offset| col.rect(screen, offset, 0., ROW).left();
        for col in &columns[..2] {
            assert_eq!(cell_x(col, 0.), cell_x(col, 350.));
        }
        assert_eq!(cell_x(&columns[2], 0.) - cell_x(&columns[2], 350.), 350.);

        let ctx = egui::Context::default();
        let mut view = ProcessView::default();
        let mut selected = None;
        let rows = [
            ProcessRow {
                name: "worker".into(),
                count: 2,
                is_group: true,
                ..Default::default()
            },
            ProcessRow {
                name: "scanner".into(),
                pid: 45,
                lifetime: Some(123),
                ..Default::default()
            },
            ProcessRow {
                name: "unknown".into(),
                pid: 46,
                ..Default::default()
            },
        ];
        let mut origin = screen.min;
        // Start with the last metric in view. Exercise the actual pointer
        // regions rather than just testing the column offset calculation.
        for (x, y, expanded, target) in [
            (12., HEADER + 15., true, None),
            (58., HEADER + 15., false, None),
            (208., HEADER + ROW + 15., false, Some(rows[1].identity())),
            (
                208.,
                HEADER + 2. * ROW + 15.,
                false,
                Some(rows[1].identity()),
            ),
            (208., HEADER / 2., false, Some(rows[1].identity())),
        ] {
            for pressed in [None, Some(true), Some(false)] {
                let mut input = egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                };
                if let Some(pressed) = pressed {
                    let pos = origin + vec2(x, y);
                    input.events.push(egui::Event::PointerMoved(pos));
                    input.events.push(egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    });
                }
                let mut output = ctx.run_ui(input, |ui| {
                    origin = ui.available_rect_before_wrap().min;
                    table.show(ui, &rows, &mut sort, &mut selected, &visible, &mut view);
                });
                output.textures_delta.clear();
            }
            assert_eq!(view.is_group_expanded("worker"), expanded);
            assert_eq!(selected, target);
        }
        assert_eq!(sort.column, SortColumn::Pid);
        assert!(!sort.descending);
        assert!(!table.reveal);
        assert!(!visible.contains(&SortColumn::TotalUp));
    }
}
