//! Desktop presentation and user commands. Sampling stays on background threads.
use crate::collector::Collector;
use crate::export::export_csv;
use crate::history::{
    HistoryService,
    types::{HistoryConfig, Metric},
};
use crate::model::{Filters, ProcessIdentity, ProcessView, Snapshot, SortColumn, SortOrder};
use crate::network::{CaptureState, MAX_FRAME_AGE, NetworkBackend};
use crate::settings::{SaveKind, Settings, SettingsWriter};
use crate::tray::{Tray, TrayAction};
use crate::ui::history::{HistoryMode, HistoryUi};
use crate::ui::{self, ACCENT, MUTED};
use eframe::{self, egui};
use std::sync::Arc;
use std::time::{Duration, Instant};

mod preferences;
mod processes;

fn repaint_on_update(ctx: &egui::Context) -> impl Fn() + Send + 'static {
    let ctx = ctx.clone();
    move || ctx.request_repaint()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Screen {
    Overview,
    Processes,
    Temperatures,
    History,
    Compare,
    Settings,
}

#[cfg(any(target_os = "windows", test))]
fn reconcile_startup(
    actual: &mut Option<crate::autostart::State>,
    draft: &mut crate::autostart::State,
    result: Result<crate::autostart::State, crate::autostart::Error>,
) -> Option<String> {
    match result {
        Ok(state) => {
            *actual = Some(state);
            *draft = state;
            None
        }
        Err(error) => {
            if let Some(state) = error.state {
                *actual = Some(state);
            }
            Some(format!("{}\n{}", error.message, error.details))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum SettingsPage {
    General,
    #[cfg(target_os = "windows")]
    Startup,
    Traffic,
    Storage,
    Notifications,
}

#[derive(Clone, Copy)]
enum HistoryChange {
    Activate,
    Configure(HistoryConfig),
    Clear(Option<(u64, bool)>),
}

pub struct ActivityApp {
    settings: Settings,
    settings_writer: SettingsWriter,
    settings_recovery: Option<String>,
    settings_write_error: Option<String>,
    history_change: Option<HistoryChange>,
    settings_page: SettingsPage,
    notification_editor: ui::notifications::Editor,
    filters: Filters,
    process_view: ProcessView,
    connections: crate::connections::Connections,
    connections_open: bool,
    alerts_open: bool,
    last_alert_id: Option<u64>,
    alert_toast: Option<(Instant, crate::alerts::AlertEvent)>,
    sort: SortOrder,
    screen: Screen,
    collector: Collector,
    history_service: HistoryService,
    history_ui: HistoryUi,
    confirm_clear_history: bool,
    network: NetworkBackend,
    #[cfg(target_os = "windows")]
    startup: crate::autostart::Controller,
    #[cfg(target_os = "windows")]
    startup_current: Option<crate::autostart::State>,
    #[cfg(target_os = "windows")]
    startup_draft: crate::autostart::State,
    #[cfg(target_os = "windows")]
    startup_error: Option<String>,
    #[cfg(target_os = "windows")]
    startup_apply_requested: bool,
    tray: Option<Tray>,
    hidden_in_tray: bool,
    tray_error: Option<String>,
    exiting: bool,
    exit_requested_at: Option<Instant>,
    paused: bool,
    selected_process: Option<ProcessIdentity>,
    process_table: ui::table::ProcessTable,
    hide_on_start: bool,
    feedback: String,
    process_export: Option<std::sync::mpsc::Receiver<Result<std::path::PathBuf, String>>>,
    last_action_error: Option<String>,
    diagnostics_open: bool,
    network_error: Option<String>,
    overview: ui::dashboard::Overview,
    rail: ui::dashboard::Rail,
}

impl ActivityApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        ui::configure(&cc.egui_ctx);
        let loaded = Settings::load();
        let settings = loaded.settings;
        let mut settings_writer = SettingsWriter::new();
        if let Some(kind) = loaded.initial_save {
            settings_writer.submit(&settings, kind);
        }
        let mut network_error = None;
        let mut network = NetworkBackend::default();
        let mut feedback = String::new();
        if settings.network_enabled()
            && let Err(err) = network.enable()
        {
            network_error = Some(err);
            feedback = "Не удалось включить трафик по приложениям. Повторите попытку.".into();
        }
        let history_service = HistoryService::start(HistoryConfig {
            enabled: settings.history_enabled,
            retention_days: settings.history_retention_days,
            // First run and legacy upgrades have no durable retention policy
            // yet. Never start expiry until that first save succeeds.
            protected: loaded.recovery.is_some() || loaded.initial_save.is_some(),
        });
        let collector = Collector::start(
            settings.poll_interval_ms,
            network.shared(),
            history_service.recorder(),
            settings.alerts.clone(),
            repaint_on_update(&cc.egui_ctx),
        );
        let (tray, tray_error) = match Tray::new(&cc.egui_ctx) {
            Ok(tray) => (Some(tray), None),
            Err(error) => (None, Some(error)),
        };
        #[cfg(target_os = "windows")]
        let startup = {
            let mut controller = crate::autostart::Controller::new();
            controller.query();
            controller
        };
        Self {
            hide_on_start: settings.start_hidden && tray.is_some(),
            #[cfg(target_os = "windows")]
            startup,
            #[cfg(target_os = "windows")]
            startup_current: None,
            #[cfg(target_os = "windows")]
            startup_draft: crate::autostart::State::default(),
            #[cfg(target_os = "windows")]
            startup_error: None,
            #[cfg(target_os = "windows")]
            startup_apply_requested: false,
            history_ui: {
                let mut history = HistoryUi::default();
                history.charts = settings.charts;
                history
            },
            sort: if settings.process_columns.contains(&SortColumn::Cpu) {
                SortOrder::default()
            } else {
                SortOrder {
                    column: SortColumn::Name,
                    descending: false,
                }
            },
            settings,
            settings_writer,
            settings_recovery: loaded.recovery,
            settings_write_error: None,
            history_change: None,
            settings_page: SettingsPage::General,
            notification_editor: Default::default(),
            filters: Filters::default(),
            process_view: ProcessView::default(),
            connections: crate::connections::Connections::start(repaint_on_update(&cc.egui_ctx)),
            connections_open: false,
            alerts_open: false,
            last_alert_id: None,
            alert_toast: None,
            screen: Screen::Overview,
            collector,
            history_service,
            confirm_clear_history: false,
            network,
            tray,
            hidden_in_tray: false,
            tray_error,
            exiting: false,
            exit_requested_at: None,
            paused: false,
            selected_process: None,
            process_table: Default::default(),
            feedback,
            process_export: None,
            last_action_error: None,
            diagnostics_open: false,
            network_error,
            rail: ui::dashboard::Rail::new(&cc.egui_ctx),
            overview: Default::default(),
        }
    }

    fn save_settings(&mut self) {
        self.settings = self.settings.clone().validated();
        self.collector.set_interval(self.settings.poll_interval_ms);
        self.collector
            .set_alert_config(self.settings.alerts.clone());
        self.persist_settings();
    }

    fn persist_settings(&mut self) {
        if self.settings_recovery.is_none() {
            self.settings_writer
                .submit(&self.settings, SaveKind::Normal);
        }
    }

    fn apply_history(&mut self, config: HistoryConfig) {
        if self.history_service.configure(config) {
            self.history_change = Some(HistoryChange::Configure(config));
        } else {
            self.feedback = "Настройки истории не применены. Повторите попытку.".into();
        }
    }

    fn poll_preferences(&mut self, ctx: &egui::Context) {
        if let Some((kind, result)) = self.settings_writer.poll() {
            match result {
                Ok(backup) => {
                    self.settings_write_error = None;
                    if kind == SaveKind::Recover {
                        self.settings_recovery = None;
                        self.settings = self.settings.clone().without_recording();
                        self.feedback = backup.map_or_else(
                            || "Настройки созданы. Запись выключена.".into(),
                            |path| {
                                format!(
                                    "Запись выключена. Копия прежних настроек: {}",
                                    path.display()
                                )
                            },
                        );
                    }
                    if kind != SaveKind::Normal {
                        self.history_change = Some(HistoryChange::Activate);
                    }
                }
                Err(error) => {
                    if matches!(kind, SaveKind::FirstRun | SaveKind::Upgrade) {
                        self.settings_recovery = Some(error.clone());
                        self.settings = self.settings.clone().without_recording();
                    }
                    self.settings_write_error = Some(error);
                }
            }
        }
        if let Some(change) = self.history_change {
            let status = &self.history_service.view().status;
            match change {
                HistoryChange::Configure(config) if status.matches(config) => {
                    self.history_change = None;
                    if self.settings.history_enabled != config.enabled
                        || self.settings.history_retention_days != config.retention_days
                    {
                        self.settings.history_enabled = config.enabled;
                        self.settings.history_retention_days = config.retention_days;
                        self.persist_settings();
                    }
                    self.history_ui.invalidate();
                }
                HistoryChange::Clear(previous) if previous != status.clear_result => {
                    self.history_change = None;
                    if status.clear_result.is_some_and(|(_, ok)| ok) {
                        self.history_ui.cleared();
                        self.feedback = "История удалена.".into();
                    } else {
                        self.feedback =
                            "Не удалось удалить историю. Подробности в диагностике.".into();
                    }
                }
                _ if self.history_service.is_stopped() => {
                    self.history_change = None;
                    self.feedback = "Служба истории недоступна. Проверьте диагностику.".into();
                }
                HistoryChange::Activate => {
                    // The initial policy is already on disk. A saturated queue
                    // leaves the service protected until a later poll succeeds.
                    let config = HistoryConfig {
                        enabled: self.settings.history_enabled,
                        retention_days: self.settings.history_retention_days,
                        protected: false,
                    };
                    if self.history_service.configure(config) {
                        self.history_change = Some(HistoryChange::Configure(config));
                    }
                }
                _ => {}
            }
        }
        if self.settings_writer.busy() || self.history_change.is_some() {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }

    fn poll_process_export(&mut self) {
        use std::sync::mpsc::TryRecvError;
        let Some(rx) = &self.process_export else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("Export worker disconnected".into()),
        };
        self.process_export = None;
        match result {
            Ok(path) => {
                self.last_action_error = None;
                self.feedback = format!("Таблица сохранена: {}", path.display());
            }
            Err(error) => {
                self.last_action_error = Some(error);
                self.feedback = "Не удалось сохранить CSV. Подробности в диагностике.".into();
            }
        }
    }

    fn handle_tray(&mut self, ctx: &egui::Context) {
        if self.exiting {
            return;
        }
        let Some(tray) = &self.tray else { return };
        match tray.poll() {
            Some(TrayAction::Toggle)
                if !self.hidden_in_tray
                    && !ctx.input(|i| i.viewport().minimized.unwrap_or(false)) =>
            {
                self.hide_in_tray(ctx);
            }
            Some(TrayAction::Show | TrayAction::Toggle) => {
                self.hidden_in_tray = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            Some(TrayAction::Quit) => self.quit(ctx),
            None => {}
        }
    }

    fn hide_in_tray(&mut self, ctx: &egui::Context) {
        self.hidden_in_tray = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
    }

    fn quit(&mut self, ctx: &egui::Context) {
        if !self.exiting {
            self.exiting = true;
            self.exit_requested_at = Some(Instant::now());
            self.alert_toast = None;
            self.connections.select(None);
            self.collector.shutdown();
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.request_repaint_after(Duration::from_millis(50));
    }

    fn shutdown_ready(&self) -> bool {
        let timeout = self
            .exit_requested_at
            .is_some_and(|at| at.elapsed() >= Duration::from_secs(2));
        if timeout
            || (self.collector.is_stopped()
                && self.history_change.is_none()
                && !self.settings_writer.busy())
        {
            self.history_service.shutdown();
        }
        timeout
            || (self.collector.is_stopped()
                && self.history_service.is_stopped()
                && self.process_export.is_none()
                && !self.history_ui.exporting()
                && !self.settings_writer.busy()
                && self.history_change.is_none())
    }

    fn handle_close(&mut self, ctx: &egui::Context) {
        if ctx.input(|input| input.viewport().close_requested()) {
            if self.settings.close_to_tray && self.tray.is_some() && !self.exiting {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.hide_in_tray(ctx);
            } else {
                self.quit(ctx);
                if !self.shutdown_ready() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                }
            }
        }
        if self.exiting {
            if self.shutdown_ready() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                ctx.request_repaint_after(Duration::from_millis(50));
            }
        }
    }

    fn set_network(&mut self, enabled: bool) {
        self.settings.choose_network(enabled);
        // Restart a failed session too: enable alone is idempotent.
        self.network.disable();
        self.network_error = if enabled {
            self.network.enable().err()
        } else {
            None
        };
        self.save_settings();
    }

    fn navigation(&mut self, ui: &mut egui::Ui, snapshot: &Snapshot) {
        let screens = [
            (Screen::Overview, "Обзор"),
            (Screen::Processes, "Процессы"),
            (Screen::Temperatures, "Датчики"),
            (Screen::History, "История"),
            (Screen::Compare, "Сравнение"),
            (Screen::Settings, "Настройки"),
        ];
        let compact = ui.available_width() < 1180.;
        egui::Panel::left("navigation")
            .exact_size(if compact { 72. } else { 222. })
            .resizable(false)
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(egui::Color32::from_rgb(16, 21, 29))
                    .inner_margin(12),
            )
            .show(ui, |ui| {
                self.rail.brand(ui, compact);
                for (index, (screen, title)) in screens.iter().enumerate() {
                    if self
                        .rail
                        .item(ui, index, title, self.screen == *screen, compact)
                    {
                        self.screen = *screen;
                        match screen {
                            Screen::History => self.history_ui.landing(HistoryMode::Applications),
                            Screen::Compare => self.history_ui.landing(HistoryMode::Compare),
                            Screen::Temperatures => ui::temperatures::landing(ui.ctx()),
                            _ => {}
                        }
                    }
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    if ui
                        .button(if compact { "×" } else { "Выход" })
                        .on_hover_text("Завершить приложение")
                        .clicked()
                    {
                        self.quit(ui.ctx());
                    }
                    let count = self
                        .collector
                        .alerts
                        .read()
                        .unwrap_or_else(|e| e.into_inner())
                        .events
                        .len();
                    if ui
                        .button(if compact {
                            count.to_string()
                        } else {
                            format!("События ({count})")
                        })
                        .on_hover_text("Журнал событий")
                        .clicked()
                    {
                        self.alerts_open = true;
                    }
                    if !compact {
                        ui.small(format!(
                            "{}  /  {}",
                            std::env::consts::OS,
                            std::env::consts::ARCH
                        ));
                        ui.strong(&self.rail.host);
                    }
                    ui.separator();
                });
            });
        if matches!(
            self.screen,
            Screen::History | Screen::Compare | Screen::Settings | Screen::Temperatures
        ) {
            return;
        }
        egui::Panel::top("page-title")
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().panel_fill)
                    .inner_margin(egui::Margin::symmetric(30, 18)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let title = screens
                        .iter()
                        .find(|(screen, _)| *screen == self.screen)
                        .unwrap()
                        .1;
                    ui.label(egui::RichText::new(title).size(30.).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.colored_label(
                            MUTED,
                            format!("{} сек", self.settings.poll_interval_ms / 1000),
                        );
                        if snapshot.updated_at.is_some()
                            && let Some(at) =
                                chrono::DateTime::from_timestamp(snapshot.sampled_at, 0)
                        {
                            ui.label(
                                at.with_timezone(&chrono::Local)
                                    .format("%H:%M:%S")
                                    .to_string(),
                            );
                        }
                        ui.separator();
                        let (label, color) = match snapshot.updated_at {
                            _ if self.paused => ("Пауза", ui::AMBER),
                            None => ("Ожидание данных", MUTED),
                            Some(at) => {
                                let remaining = self.freshness(at);
                                if remaining.is_zero() {
                                    ("Данные устарели", ui::AMBER)
                                } else {
                                    ui.ctx().request_repaint_after(remaining);
                                    ("Сбор активен", ACCENT)
                                }
                            }
                        };
                        ui.colored_label(color, label);
                    });
                });
            });
    }

    fn freshness(&self, at: Instant) -> Duration {
        Duration::from_millis(self.settings.poll_interval_ms + 4000).saturating_sub(at.elapsed())
    }

    fn pause_button(&mut self, ui: &mut egui::Ui) {
        let action = if self.paused {
            "Продолжить сбор"
        } else {
            "Пауза"
        };
        let hint = if self.paused {
            "Продолжить обновление процессов, запись истории и проверку включённых правил."
        } else {
            "Приостановить обновление процессов, запись истории и проверку правил. \
             Сетевой помощник продолжит считать трафик."
        };
        if ui.button(action).on_hover_text(hint).clicked() {
            self.paused = !self.paused;
            self.collector.set_paused(self.paused);
            if self.paused {
                self.alert_toast = None;
            }
        }
    }

    fn history_status(&self, ui: &mut egui::Ui) {
        let status = &self.history_service.view().status;
        let (color, label) = if status.warning() {
            (ui::AMBER, "Ошибка истории")
        } else if !status.ready {
            (MUTED, "История запускается…")
        } else if status.protected {
            (MUTED, "Запись и очистка остановлены")
        } else if !status.enabled {
            (MUTED, "Запись выключена")
        } else if self.paused {
            (MUTED, "Запись на паузе")
        } else {
            (ACCENT, "История записывается")
        };
        ui.colored_label(color, label);
        if status.dropped_samples > 0 {
            ui.colored_label(
                ui::AMBER,
                format!("Пропущено измерений: {}", status.dropped_samples),
            );
        }
        if status.lost_intervals > 0 {
            ui.colored_label(
                ui::AMBER,
                format!("Не записано интервалов: {}", status.lost_intervals),
            );
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            self.pause_button(ui);
            ui.separator();
            if self.settings_recovery.is_some() {
                ui.colored_label(
                    ui::AMBER,
                    "Настройки недоступны. Запись и очистка остановлены.",
                );
                if ui.small_button("Восстановление").clicked() {
                    self.screen = Screen::Settings;
                    self.settings_page = SettingsPage::Storage;
                }
                return;
            }
            self.history_status(ui);
            if self.tray.is_none() {
                ui.separator();
                ui.label(egui::RichText::new("Трей недоступен").color(MUTED));
                if ui.small_button("Подробнее").clicked() {
                    self.diagnostics_open = true;
                }
            }
        });
        if let Some(error) = &self.settings_write_error {
            let retry = ui
                .horizontal_wrapped(|ui| {
                    ui.colored_label(
                        ui::AMBER,
                        "Настройки не сохранены. Проверьте доступ к папке.",
                    )
                    .on_hover_text(error);
                    self.settings_recovery.is_none()
                        && !self.settings_writer.busy()
                        && ui.small_button("Повторить").clicked()
                })
                .inner;
            if retry {
                self.persist_settings();
            }
        }
        if !self.feedback.is_empty() {
            ui.horizontal_wrapped(|ui| {
                if ui.small_button("Скрыть сообщение").clicked() {
                    self.feedback.clear();
                }
                ui.label(&self.feedback);
                if (self.last_action_error.is_some() || self.history_ui.diagnostic_error.is_some())
                    && ui.small_button("Подробнее").clicked()
                {
                    self.diagnostics_open = true;
                }
            });
        }
    }

    fn filters(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            let search = ui.add_sized(
                [(ui.available_width() - 555.).clamp(205., 520.), 34.],
                egui::TextEdit::singleline(&mut self.filters.query)
                    .hint_text("Имя, PID или путь · Ctrl+F"),
            );
            if ui.input_mut(|input| input.consume_key(egui::Modifiers::CTRL, egui::Key::F)) {
                search.request_focus();
            }
            if search.changed() {
                self.process_table.reveal = true;
            }
            for (tree, group, label) in [
                (false, false, "Список"),
                (false, true, "По имени"),
                (true, false, "Дерево"),
            ] {
                if ui::choice(
                    ui,
                    self.filters.tree == tree && (tree || self.filters.group_by_name == group),
                    label,
                )
                .clicked()
                {
                    self.filters.tree = tree;
                    self.filters.group_by_name = group;
                }
            }
            ui.menu_button("Фильтры", |ui| {
                ui.set_width(348.);
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.filters.only_active, "Только активные");
                    ui.checkbox(&mut self.filters.only_network, "С трафиком");
                    if ui.button("Сбросить").clicked() {
                        self.filters.clear_thresholds();
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("CPU не менее");
                    ui.add(
                        egui::DragValue::new(&mut self.filters.minimum_cpu)
                            .range(0.0..=100.0)
                            .suffix(" %")
                            .speed(0.5),
                    );
                    ui.add_space(10.0);
                    ui.label("RAM не менее");
                    ui.add(
                        egui::DragValue::new(&mut self.filters.minimum_ram_mb)
                            .range(0..=65536)
                            .suffix(" МиБ")
                            .speed(10),
                    );
                    ui.add_space(16.0);
                });
            });
            ui.menu_button("Столбцы", |ui| self.column_menu(ui));
        });
        self.active_filters(ui);
        ui.add_space(6.0);
    }

    fn network_controls(&mut self, ui: &mut egui::Ui, historical: bool) {
        if self.settings.should_offer_network_setup() {
            egui::Frame::group(ui.style())
                .fill(ACCENT.gamma_multiply(0.09))
                .show(ui, |ui| self.network_setup(ui));
        } else {
            ui.horizontal_wrapped(|ui| self.network_status(ui));
        }
        if historical && !self.settings.network_enabled() {
            let hint = "«—» — трафик в этом интервале не измерялся. Включение действует на новые измерения.";
            ui.label(egui::RichText::new(hint).small().color(MUTED));
        }
        ui.add_space(8.0);
    }

    fn network_setup(&mut self, ui: &mut egui::Ui) {
        ui.set_width(ui.available_width());
        ui.heading("Полный мониторинг");
        ui.label("Узнайте, какие приложения используют интернет. Сейчас доступен только общий трафик компьютера.");
        #[cfg(target_os = "windows")]
        ui.label("Нажмите «Включить» и подтвердите запрос Windows для сбора трафика.");
        #[cfg(target_os = "linux")]
        ui.label("Для сбора трафика потребуется подтверждение прав администратора.");
        ui.horizontal(|ui| {
            let enable = egui::Button::new(egui::RichText::new("Включить").strong())
                .fill(ui.visuals().selection.bg_fill)
                .stroke(egui::Stroke::new(1.0, ACCENT));
            if ui.add(enable).clicked() {
                self.set_network(true);
            }
            if ui.button("Пока пропустить").clicked() {
                self.settings.choose_network(false);
                self.save_settings();
            }
        });
    }

    fn network_status(&mut self, ui: &mut egui::Ui) {
        if !self.settings.network_enabled() {
            ui.colored_label(MUTED, "Трафик по приложениям выключен");
            if ui.small_button("Включить").clicked() {
                self.set_network(true);
            }
            return;
        }
        let (capture, fresh) = {
            let shared = self.network.shared();
            let state = shared.lock().unwrap_or_else(|error| error.into_inner());
            (state.capture, state.has_fresh_data(MAX_FRAME_AGE))
        };
        // During a pause the helper keeps running without collector repaints.
        if capture == CaptureState::Waiting {
            ui.ctx().request_repaint_after(Duration::from_millis(500));
            ui.label("Ожидаем подтверждения и первые данные трафика…");
            if ui.small_button("Отменить").clicked() {
                self.set_network(false);
            }
            return;
        }
        if self.paused && matches!(capture, CaptureState::Streaming(_)) {
            ui.ctx().request_repaint_after(Duration::from_secs(2));
        }
        if fresh {
            ui.colored_label(ACCENT, "Трафик по приложениям включён");
        } else {
            ui.colored_label(ui::AMBER, "Трафик по приложениям недоступен");
            if ui.small_button("Повторить").clicked() {
                self.set_network(true);
            }
            if ui.small_button("Подробнее").clicked() {
                self.diagnostics_open = true;
            }
        }
    }

    #[cfg(target_os = "windows")]
    fn poll_startup(&mut self) {
        if let Some(result) = self.startup.poll() {
            self.startup_error =
                reconcile_startup(&mut self.startup_current, &mut self.startup_draft, result);
        }
    }

    #[cfg(target_os = "windows")]
    fn startup_settings(&mut self, ui: &mut egui::Ui) {
        let busy = self.startup.is_busy();
        let mut enabled = self.startup_current.is_some_and(|state| state.enabled);
        if ui
            .add_enabled_ui(!busy, |ui| {
                ui::toggle(
                    ui,
                    &mut enabled,
                    "Запускать вместе с Windows",
                    if self.startup_current.is_some_and(|s| s.elevated) {
                        "Запуск с правами администратора."
                    } else {
                        "Открывать приложение при входе в систему."
                    },
                )
            })
            .inner
            .changed()
        {
            self.startup_draft = crate::autostart::State {
                enabled,
                elevated: false,
                needs_repair: false,
            };
            self.startup_apply_requested = true;
            self.startup.configure(self.startup_draft);
        }
        if busy {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(if self.startup_apply_requested {
                    if self.startup_draft.enabled {
                        "Подтверждаем включение автозапуска в Windows…"
                    } else {
                        "Подтверждаем выключение автозапуска в Windows…"
                    }
                } else {
                    "Проверяем состояние в Windows…"
                });
            });
        }
        if self.startup_error.is_some() && self.startup_current.is_some() {
            ui.label("Последнее подтверждённое состояние:");
        }
        if self.startup_error.is_some() || self.startup_current.is_none() {
            match self.startup_current {
                Some(state) if state.enabled && state.elevated => {
                    ui.label("Запуск с правами администратора включён");
                }
                Some(state) if state.enabled => {
                    ui.label("Автозапуск включён");
                }
                Some(_) => {
                    ui.label("Автозапуск выключен");
                }
                None => {
                    ui.label("Состояние автозапуска ещё не подтверждено");
                }
            }
        }
        if let Some(error) = &self.startup_error {
            ui.colored_label(
                ui::AMBER,
                error
                    .lines()
                    .next()
                    .unwrap_or("Не удалось настроить автозапуск"),
            );
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        !busy,
                        egui::Button::new(if self.startup_apply_requested {
                            "Повторить изменение"
                        } else {
                            "Повторить проверку"
                        }),
                    )
                    .clicked()
                {
                    if self.startup_apply_requested {
                        self.startup.configure(self.startup_draft);
                    } else {
                        self.startup.query();
                    }
                }
                if ui.small_button("Подробнее").clicked() {
                    self.diagnostics_open = true;
                }
            });
        }
        if let Some(actual) = self
            .startup_current
            .filter(|state| state.enabled && state.needs_repair)
        {
            ui.horizontal_wrapped(|ui| {
                ui.label("Автозапуск использует другую копию приложения");
                if ui
                    .add_enabled(!busy, egui::Button::new("Обновить автозапуск"))
                    .clicked()
                {
                    self.startup_draft = crate::autostart::State {
                        needs_repair: false,
                        ..actual
                    };
                    self.startup_apply_requested = true;
                    self.startup.configure(self.startup_draft);
                }
            });
        }
        egui::CollapsingHeader::new("Дополнительно: проверка и права запуска").show(ui, |ui| {
            if ui.add_enabled(!busy,egui::Button::new("Проверить состояние")).clicked(){
                self.startup_apply_requested=false;
                self.startup.query();
            }
            ui.label("Запуск с правами администратора: Windows установит защищённую копию приложения. Повышенные права получит всё приложение.");
            if ui.add_enabled(!busy, egui::Button::new("Настроить запуск с правами администратора…")).clicked() {
                self.startup_draft = crate::autostart::State { enabled: true, elevated: true, needs_repair: false };
                self.startup_apply_requested = true;
                self.startup.configure(self.startup_draft);
            }
        });
    }

    fn alert_windows(&mut self, ctx: &egui::Context) {
        let report = self
            .collector
            .alerts
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(event) = report.events.last()
            && self.last_alert_id != Some(event.id)
        {
            self.last_alert_id = Some(event.id);
            if self.settings.alerts.enabled && !self.paused {
                self.alert_toast = Some((Instant::now(), event.clone()));
            }
        }
        let mut show_journal = false;
        let mut dismiss = false;
        if let Some((at, event)) = &self.alert_toast
            && at.elapsed() < Duration::from_secs(8)
            && !self.paused
        {
            ctx.request_repaint_after(Duration::from_secs(8).saturating_sub(at.elapsed()));
            egui::Area::new(egui::Id::unique("resource-alert-toast"))
                .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-15.0, -50.0))
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    egui::Frame::window(ui.style()).show(ui, |ui| {
                        ui.set_max_width(480.0);
                        ui.strong(event.title());
                        ui.label(event.body());
                        ui.horizontal(|ui| {
                            if ui.button("Журнал").clicked() {
                                show_journal = true;
                            }
                            if ui.small_button("Закрыть").clicked() {
                                dismiss = true;
                            }
                        });
                    });
                });
        }
        if dismiss
            || self
                .alert_toast
                .as_ref()
                .is_some_and(|(at, _)| at.elapsed() >= Duration::from_secs(8))
        {
            self.alert_toast = None;
        }
        if show_journal {
            self.alerts_open = true;
        }
        let mut explore = None;
        egui::Window::new("События нагрузки").open(&mut self.alerts_open).default_width(760.0).default_height(420.0).show(ctx, |ui| {
            ui.small("Последние 100 событий текущего сеанса. Настройки правил — на вкладке «Настройки». Содержимое журнала не записывается в SQLite.");
            ui.label(&report.status);
            if report.events.is_empty() { ui.label("Событий пока нет. Уведомления по умолчанию выключены."); }
            egui::ScrollArea::vertical().show(ui, |ui| {
                for event in report.events.iter().rev() {
                    let local = |stamp| chrono::DateTime::from_timestamp(stamp,0).map(|t| t.with_timezone(&chrono::Local).format("%d.%m %H:%M:%S").to_string()).unwrap_or_else(|| stamp.to_string());
                    egui::CollapsingHeader::new(format!("{} · {} · {}", local(event.ended_at), event.name, event.metric.label())).id_salt(event.id).show(ui, |ui| {
                        ui.label(event.body());
                        ui.label(format!("Интервал {} — {} ({:.1} с)", local(event.started_at), local(event.ended_at), event.duration_secs));
                        ui.small(format!("Правило {}; порог {}",event.rule_index+1,event.metric.format(event.threshold)));
                        if let Some(process) = event.process { ui.label(format!("PID {}, запуск {}", process.pid, local(process.started_at as i64))); }
                        if ui.button("История нагрузки в момент события").on_hover_text("Показать соседние интервалы. Температуры и журнал в историю не записываются.").clicked(){
                            use crate::alerts::AlertMetric::*;
                            let metric=match event.metric{
                                Resident|ResidentGrowth|RamTemp|PrivateCommit=>Metric::Ram,
                                Gpu|GpuTemp=>Metric::Gpu,IoRead|DriveTemp=>Metric::Read,IoWrite=>Metric::Write,_=>Metric::Cpu,
                            };
                            explore=Some((metric,event.ended_at));
                        }
                    });
                }
            });
        });
        if let Some((metric, at)) = explore {
            self.alerts_open = false;
            self.screen = Screen::History;
            self.history_ui.explore(metric, Some(at));
        }
    }

    fn notification_settings(&mut self, ui: &mut egui::Ui) {
        let before = self.settings.alerts.clone();
        self.notification_editor
            .show(ui, &mut self.settings.alerts, &mut self.alerts_open);
        if before != self.settings.alerts {
            self.save_settings();
        }
        if self.settings.alerts.enabled && !self.notification_editor.editing() {
            let delivery = self.collector.notification_status();
            if let Some(error) = delivery.error {
                ui.colored_label(ui::AMBER,format!("Уведомления рабочего стола недоступны: {error}. События остаются в журнале."));
            }
            ui.collapsing("Состояние доставки", |ui| {
                let status = self
                    .collector
                    .alerts
                    .read()
                    .unwrap_or_else(|e| e.into_inner())
                    .status
                    .clone();
                ui.label(status);
                ui.weak(format!(
                    "Рабочий стол: принято службой {}, пропущено {}",
                    delivery.accepted, delivery.dropped
                ));
            });
        }
    }

    fn diagnostics(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        if !self.diagnostics_open {
            return;
        }
        let history = self.history_service.view();
        let backend = self.network.shared();
        let backend = backend.lock().unwrap_or_else(|error| error.into_inner());
        #[allow(unused_mut)]
        let mut report = format!(
            "PC Activity Scanner {}\nOS: {}\nExecutable: {:?}\nNetwork preference: {}\nNetwork: {}\nCollector network: {}\nNetwork error: {}\nGPU: {}\nTray: {}\nHistory: {:?}\nHistory database: {:?}\nSettings: {:?}",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::current_exe().ok(),
            self.settings.network_enabled(),
            backend.status(),
            snap.network_status,
            self.network_error.as_deref().unwrap_or("none"),
            snap.gpu_status,
            self.tray_error.as_deref().unwrap_or("available"),
            history.status,
            history.status.database_path,
            Settings::file_path()
        );
        drop(backend);
        report.push_str(&format!(
            "\nSettings recovery: {:?}",
            self.settings_recovery
        ));
        report.push_str(&format!(
            "\nSaving settings: {:?}",
            self.settings_write_error
        ));
        report.push_str(&format!(
            "\nHistory query error: {:?}\nHistory UI error: {:?}\nLast action error: {:?}",
            history.query_error, self.history_ui.diagnostic_error, self.last_action_error
        ));
        #[cfg(target_os = "windows")]
        {
            report.push_str(&format!(
                "\nStartup actual: {:?}\nStartup draft: {:?}\nStartup error: {}",
                self.startup_current,
                self.startup_draft,
                self.startup_error.as_deref().unwrap_or("none")
            ));
        }
        egui::Window::new("Диагностика")
            .open(&mut self.diagnostics_open)
            .default_width(650.0)
            .default_height(400.0)
            .show(ctx, |ui| {
                ui.label("Технические сведения для проверки работы приложения");
                if ui.button("Копировать сведения").clicked() {
                    ui.ctx().copy_text(report.clone());
                }
                egui::ScrollArea::both().show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut report)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(f32::INFINITY)
                            .interactive(false),
                    );
                });
            });
    }

    fn connection_window(&mut self, ctx: &egui::Context, snapshot: &Snapshot) {
        if !self.connections_open {
            self.connections.select(None);
            return;
        }
        let selected = self
            .selected_process
            .filter(|id| snapshot.process(*id).is_some());
        self.connections
            .select(if !self.paused { selected } else { None });
        let view = self.connections.view();
        egui::Window::new("Соединения выбранного процесса")
            .id(egui::Id::unique("process-connections"))
            .open(&mut self.connections_open)
            .default_width(820.0).default_height(320.0)
            .show(ctx, |ui| {
                let Some(identity) = selected else { ui.label("Выберите отдельный процесс на вкладке «Процессы». Завершённый процесс не заменяется новым с тем же PID."); return; };
                ui.strong(format!("PID {} · начало {}", identity.pid, ui::history::time(identity.started_at as i64, "%d.%m.%Y %H:%M:%S")));
                ui.small("TCP/UDP, IPv4/IPv6. Без DNS, содержимого пакетов и неподтверждённых скоростей соединений.");
                if self.paused { ui.label("Пауза: соединения не обновляются."); return; }
                if view.identity != Some(identity) { ui.spinner(); return; }
                ui.label(&view.status);
                if view.updated_at.is_none_or(|at| at.elapsed() > Duration::from_secs(7)) {
                    ui.label("Ожидаем свежий результат."); return;
                }
                use egui_extras::{Column, TableBuilder};
                egui::ScrollArea::horizontal().show(ui, |ui| {
                    ui.set_min_width(720.0);
                    TableBuilder::new(ui).id_salt("connection-table").striped(true)
                        .column(Column::initial(70.0)).column(Column::remainder()).column(Column::remainder()).column(Column::initial(130.0))
                        .header(26.0, |mut header| { for title in ["Протокол", "Локальный адрес", "Удалённый адрес", "TCP состояние"] { header.col(|ui| { ui.strong(title); }); } })
                        .body(|body| body.rows(25.0, view.rows.len(), |mut row| {
                            let connection = &view.rows[row.index()];
                            for text in [connection.protocol.as_str(), &connection.local, connection.remote.as_deref().unwrap_or("—"), connection.state.as_deref().unwrap_or("—")] {
                                row.col(|ui| { ui.add(egui::Label::new(text).truncate()).on_hover_text(text); });
                            }
                        }));
                });
            });
        if !self.connections_open {
            self.connections.select(None);
        }
    }

    fn process_screen(&mut self, ui: &mut egui::Ui, snapshot: &Snapshot) {
        self.network_controls(ui, false);
        self.filters(ui);
        if self.filters.tree {
            ui.small("Дерево родства. Поиск и пороги отбирают процессы; скрытый или завершившийся родитель не добавляется.");
        } else if self.filters.group_by_name {
            ui.small("Нажмите группу для раскрытия. Поиск отбирает участников; пороги относятся к сводке группы.");
        }
        if !snapshot.process_status.is_empty() {
            ui.label(&snapshot.process_status);
        }
        let rows = self.process_view.rows(snapshot, &self.filters, self.sort);
        self.process_actions(ui, &rows, snapshot.process_rows.len());
        ui.add_space(4.0);
        self.process_details(ui, snapshot, &rows);
        if snapshot.updated_at.is_none() {
            ui.spinner();
            ui.label("Собираем первое измерение ресурсов…");
        } else if rows.is_empty() {
            ui.add_space(24.0);
            if self.filters.only_network
                && !snapshot
                    .process_rows
                    .iter()
                    .any(|p| p.down_bps.is_some() || p.up_bps.is_some())
            {
                ui.heading("Трафик процессов не измерен");
                ui.label("Фильтр «С трафиком» скрывает процессы без измерений.");
                if ui.button("Настройки трафика").clicked() {
                    self.settings_page = SettingsPage::Traffic;
                    self.screen = Screen::Settings;
                }
            } else {
                ui.heading("Процессы не найдены");
                ui.label("Измените поисковый запрос или сбросьте фильтры.");
            }
            if ui.button("Очистить поиск и фильтры").clicked() {
                self.filters.clear_thresholds();
                self.filters.query.clear();
            }
        } else {
            ui::card()
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    self.process_table.show(
                        ui,
                        &rows,
                        &mut self.sort,
                        &mut self.selected_process,
                        &self.settings.process_columns,
                        &mut self.process_view,
                    );
                });
        }
    }
}

impl eframe::App for ActivityApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if std::mem::take(&mut self.hide_on_start) {
            self.hide_in_tray(ctx);
        }
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::F12)) {
            self.diagnostics_open = !self.diagnostics_open;
        }
        #[cfg(target_os = "windows")]
        {
            self.poll_startup();
            if self.startup.is_busy() {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
        self.poll_process_export();
        self.history_ui.poll_export();
        if let Some(message) = self.history_ui.feedback.take() {
            self.last_action_error = None;
            self.feedback = message;
        }
        self.poll_preferences(ctx);
        self.handle_tray(ctx);
        self.handle_close(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let live = self
            .collector
            .live
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        let snap = &live.snapshot;
        if self.exiting {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.spinner();
                ui.label("Завершаем сбор и доставку уведомлений…");
            });
            ui.ctx().request_repaint_after(Duration::from_millis(50));
            return;
        }
        if std::mem::take(&mut self.history_ui.diagnostics_requested) {
            self.diagnostics_open = true;
        }
        self.diagnostics(ui.ctx(), snap);
        self.navigation(ui, snap);
        egui::Panel::bottom("status-bar").show(ui, |ui| self.status_bar(ui));
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().panel_fill)
                    .inner_margin(egui::Margin::symmetric(28, 10)),
            )
            .show(ui, |ui| {
                if matches!(
                    self.screen,
                    Screen::History | Screen::Compare | Screen::Settings
                ) {
                    ui.add_space(if ui.available_height() > 720. {
                        22.
                    } else {
                        4.
                    });
                }
                match self.screen {
                    Screen::Overview => {
                        egui::ScrollArea::vertical().id_salt("live").show(ui, |ui| {
                            if self.settings.should_offer_network_setup() {
                                self.network_controls(ui, true);
                            }
                            let live_data = !self.paused
                                && snap
                                    .updated_at
                                    .is_some_and(|at| !self.freshness(at).is_zero());
                            match self.overview.show(
                                ui,
                                snap,
                                &live.minute,
                                self.settings.network_enabled(),
                                live_data,
                            ) {
                                Some(ui::dashboard::Jump::History(m, at)) => {
                                    self.history_ui.explore(m, at);
                                    self.screen = Screen::History;
                                }
                                Some(ui::dashboard::Jump::Processes(metric, id)) => {
                                    self.sort = SortOrder {
                                        column: metric.column(),
                                        descending: true,
                                    };
                                    self.reveal_process(snap, id);
                                    self.screen = Screen::Processes;
                                }
                                Some(ui::dashboard::Jump::TrafficSettings) => {
                                    self.settings_page = SettingsPage::Traffic;
                                    self.screen = Screen::Settings;
                                }
                                None => {}
                            }
                            ui::live_summary(ui, snap);
                            if !self.settings.should_offer_network_setup() {
                                self.network_controls(ui, true);
                            }
                        });
                    }
                    Screen::History => {
                        self.history_ui
                            .show(ui, &self.history_service, HistoryMode::Applications)
                    }
                    Screen::Compare => {
                        self.history_ui
                            .show(ui, &self.history_service, HistoryMode::Compare);
                        if std::mem::take(&mut self.history_ui.application_requested) {
                            self.screen = Screen::History;
                        }
                    }
                    Screen::Processes => self.process_screen(ui, snap),
                    Screen::Temperatures => ui::temperatures::show(ui, snap, &self.settings.alerts),
                    Screen::Settings => self.settings_screen(ui),
                }
            });
        if std::mem::take(&mut self.history_ui.save_charts) {
            self.settings.charts = self.history_ui.charts;
            self.persist_settings();
        }
        self.connection_window(ui.ctx(), snap);
        self.alert_windows(ui.ctx());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_startup_change_keeps_confirmed_state_and_retry_draft() {
        let confirmed = crate::autostart::State {
            enabled: false,
            elevated: false,
            needs_repair: false,
        };
        let requested = crate::autostart::State {
            enabled: true,
            ..confirmed
        };
        let mut actual = Some(confirmed);
        let mut draft = requested;
        let error = reconcile_startup(
            &mut actual,
            &mut draft,
            Err(crate::autostart::Error {
                message: "Cancelled".into(),
                details: "raw diagnostic".into(),
                state: None,
            }),
        );
        assert_eq!(actual, Some(confirmed));
        assert_eq!(draft, requested);
        assert!(error.is_some());
        assert!(reconcile_startup(&mut actual, &mut draft, Ok(requested)).is_none());
        assert_eq!(actual, Some(requested));
    }

    #[test]
    fn failed_startup_change_uses_requeried_state_without_losing_requested_retry() {
        let requested = crate::autostart::State {
            enabled: true,
            elevated: true,
            needs_repair: false,
        };
        let observed = crate::autostart::State {
            elevated: false,
            ..requested
        };
        let mut actual = None;
        let mut draft = requested;
        reconcile_startup(
            &mut actual,
            &mut draft,
            Err(crate::autostart::Error {
                message: "Failed".into(),
                details: String::new(),
                state: Some(observed),
            }),
        );
        assert_eq!(actual, Some(observed));
        assert_eq!(draft, requested);
    }
}
