//! Cross-platform system tray with dedicated small-size artwork.
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};
#[cfg(any(target_os = "linux", test))]
use std::time::{Duration, Instant};
use tray_icon::{
    Icon, MouseButton, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TrayAction {
    Show = 1,
    Toggle = 2,
    Quit = 4,
}

#[derive(Default)]
struct Pending(AtomicU8);

impl Pending {
    fn push(&self, action: TrayAction) {
        if action == TrayAction::Toggle {
            self.0.fetch_xor(action as u8, Ordering::Relaxed);
        } else {
            self.0.fetch_or(action as u8, Ordering::Relaxed);
        }
    }

    fn take(&self) -> Option<TrayAction> {
        let bits = self.0.swap(0, Ordering::Relaxed);
        [TrayAction::Quit, TrayAction::Show, TrayAction::Toggle]
            .into_iter()
            .find(|action| bits & *action as u8 != 0)
    }
}

#[cfg(any(target_os = "linux", test))]
fn activation_pair(previous: &mut Option<Instant>, now: Instant) -> bool {
    if previous
        .take()
        .is_some_and(|last| now.duration_since(last) <= Duration::from_millis(500))
    {
        true
    } else {
        *previous = Some(now);
        false
    }
}

pub struct Tray {
    _icon: TrayIcon,
    pending: Arc<Pending>,
}

impl Tray {
    pub fn new(ctx: &eframe::egui::Context) -> Result<Self, String> {
        let menu = Menu::new();
        let show = MenuItem::new("Открыть монитор", true, None);
        let quit = MenuItem::new("Завершить программу", true, None);
        menu.append(&show).map_err(|e| e.to_string())?;
        menu.append(&quit).map_err(|e| e.to_string())?;
        let builder = TrayIconBuilder::new()
            .with_tooltip("PC Activity Scanner · монитор ресурсов")
            .with_icon(make_icon()?)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false);
        let id = builder.id().clone();
        let pending = Arc::new(Pending::default());
        let menu_actions = Arc::clone(&pending);
        let show_id = show.id().clone();
        let quit_id = quit.id().clone();
        let menu_ctx = ctx.clone();
        // eframe runs logic-only passes on repaint requests while hidden.
        // Never mutate viewport state from a native menu callback.
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            if event.id == show_id {
                menu_actions.push(TrayAction::Show);
            } else if event.id == quit_id {
                menu_actions.push(TrayAction::Quit);
            } else {
                return;
            }
            menu_ctx.request_repaint();
        })));
        let clicks = Arc::clone(&pending);
        let click_ctx = ctx.clone();
        #[cfg(target_os = "linux")]
        let previous = std::sync::Mutex::new(None);
        // Timestamp at delivery: hidden windows poll too slowly to time clicks.
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if event.id() != &id {
                return;
            }
            let double_click = match event {
                #[cfg(target_os = "windows")]
                TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                } => true,
                #[cfg(target_os = "linux")]
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: tray_icon::MouseButtonState::Up,
                    ..
                } => activation_pair(
                    &mut previous.lock().unwrap_or_else(|e| e.into_inner()),
                    Instant::now(),
                ),
                _ => false,
            };
            if double_click {
                clicks.push(TrayAction::Toggle);
                click_ctx.request_repaint();
            }
        }));
        let icon = builder.build().map_err(|e| e.to_string())?;
        Ok(Self {
            _icon: icon,
            pending,
        })
    }

    pub fn poll(&self) -> Option<TrayAction> {
        self.pending.take()
    }
}

#[test]
fn menu_commands_take_priority_and_toggle_pairs_cancel() {
    use TrayAction::*;
    let pending = Pending::default();
    pending.push(Toggle);
    pending.push(Toggle);
    assert_eq!(pending.take(), None);
    pending.push(Toggle);
    assert_eq!(pending.take(), Some(Toggle));
    pending.push(Toggle);
    pending.push(Show);
    assert_eq!(pending.take(), Some(Show));
    pending.push(Quit);
    pending.push(Toggle);
    pending.push(Show);
    assert_eq!(pending.take(), Some(Quit));
    assert_eq!(pending.take(), None);
}

#[test]
fn slow_activations_do_not_toggle_and_pairs_do_not_overlap() {
    let mut previous = None;
    let start = Instant::now();
    let clicks = [0, 501, 1001, 1100, 1250]
        .map(|ms| activation_pair(&mut previous, start + Duration::from_millis(ms)));
    assert_eq!(clicks, [false, false, true, false, true]);
}

fn make_icon() -> Result<Icon, String> {
    let icon = crate::icon::tray();
    Icon::from_rgba(icon.rgba, icon.width, icon.height).map_err(|e| e.to_string())
}
