//! Cross-platform system tray with dedicated small-size artwork.
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
#[cfg(any(target_os = "linux", test))]
use std::time::{Duration, Instant};
use tray_icon::{
    Icon, MouseButton, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuId, MenuItem},
};

pub enum TrayAction {
    Show,
    Toggle,
    Quit,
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
    toggle: Arc<AtomicBool>,
    show_id: MenuId,
    quit_id: MenuId,
}

impl Tray {
    pub fn new() -> Result<Self, String> {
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
        let toggle = Arc::new(AtomicBool::new(false));
        let pending = toggle.clone();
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
                pending.fetch_xor(true, Ordering::Relaxed);
            }
        }));
        let icon = builder.build().map_err(|e| e.to_string())?;
        Ok(Self {
            _icon: icon,
            toggle,
            show_id: show.id().clone(),
            quit_id: quit.id().clone(),
        })
    }

    pub fn poll(&self) -> Option<TrayAction> {
        let mut action = self
            .toggle
            .swap(false, Ordering::Relaxed)
            .then_some(TrayAction::Toggle);
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            if event.id == self.show_id {
                action = Some(TrayAction::Show);
            } else if event.id == self.quit_id {
                return Some(TrayAction::Quit);
            }
        }
        action
    }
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
