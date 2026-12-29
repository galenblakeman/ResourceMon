//! The icon in the notification area, and the shortcut that shows or hides the window from anywhere.

use std::sync::{
    Arc,
    mpsc::{self, Receiver},
};

use crate::lang::tr;
use eframe::egui::{Context, Key, KeyboardShortcut, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState, hotkey::HotKey};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconAttributes, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem},
};

/// Not WinMon's Ctrl+Shift+M, so that both can run during the change from one to the other.
pub const DEFAULT: &str = "Ctrl+Alt+Shift+M";
/// How settings say that there is no shortcut.
pub const OFF: &str = "None";

/// What the user asked for outside the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Show,
    /// Show the window, or minimize it if it is in front already.
    Toggle,
    Exit,
    /// An item of the menus at the top of the screen.
    #[cfg(target_os = "macos")]
    Menu(crate::menu::Command),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Status {
    #[default]
    Off,
    Ready,
    /// Another program holds the combination, or this system offers none.
    Unavailable,
}

/// The default has neither an icon nor a shortcut.
#[derive(Default)]
pub struct Tray {
    icon: Option<TrayIcon>,
    /// Show and Exit.
    items: Option<[MenuItem; 2]>,
    #[cfg(target_os = "macos")]
    menu: Option<crate::menu::MacMenu>,
    #[cfg(target_os = "macos")]
    layouts: Vec<String>,
    tooltip: String,
    keys: Option<GlobalHotKeyManager>,
    wanted: Option<HotKey>,
    held: Option<HotKey>,
    /// Whether Preferences is recording a shortcut.
    paused: bool,
    events: Option<Receiver<Event>>,
    #[cfg(windows)]
    show: Option<Box<dyn Fn() + Send>>,
    #[cfg(target_os = "linux")]
    bus: Option<zbus::blocking::Connection>,
}

impl Tray {
    /// Call this once, on the thread of the window, after its event loop has started.
    pub fn new(ctx: &Context, shortcut: &str) -> Self {
        let (sender, events) = mpsc::channel();
        let send = {
            let ctx = ctx.clone();
            move |event| {
                // Fails only while the program ends.
                let _ = sender.send(event);
                ctx.request_repaint();
            }
        };
        let menu = Menu::new();
        let (show, exit) = (
            MenuItem::new(tr("Show ResourceMon"), true, None),
            MenuItem::new(tr("Exit"), true, None),
        );
        let icon = menu
            .append_items(&[&show, &exit])
            .map_err(|error| error.to_string())
            .and_then(|()| build(menu));
        if let Err(error) = &icon {
            tracing::warn!("no icon in the notification area: {error}");
        }
        let (chosen, leaving) = (send.clone(), exit.id().clone());
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            // Both kinds of menus send their events to the same place.
            #[cfg(target_os = "macos")]
            if let Some(command) = crate::menu::Command::find(&event.id) {
                chosen(Event::Menu(command));
                return;
            }
            chosen(if event.id == leaving {
                Event::Exit
            } else {
                Event::Show
            });
        })));
        let clicked = send.clone();
        #[cfg(windows)]
        let another = send.clone();
        TrayIconEvent::set_event_handler(Some(move |event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
                && !cfg!(target_os = "macos")
            {
                clicked(Event::Show);
            }
        }));
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            if event.state == HotKeyState::Pressed {
                send(Event::Toggle);
            }
        }));
        // The library only knows X11. Under Wayland it would work in front of a few old programs and nowhere else.
        let supported = !cfg!(target_os = "linux") || std::env::var_os("WAYLAND_DISPLAY").is_none();
        let keys = supported.then(GlobalHotKeyManager::new);
        let mut tray = Self {
            icon: icon.ok(),
            items: Some([show, exit]),
            #[cfg(target_os = "macos")]
            menu: install_menu(&[]),
            keys: keys.and_then(Result::ok),
            events: Some(events),
            #[cfg(windows)]
            show: Some(Box::new(move || another(Event::Show))),
            #[cfg(target_os = "linux")]
            bus: zbus::blocking::Connection::session().ok(),
            ..Default::default()
        };
        tray.set_shortcut(shortcut);
        tray
    }

    /// Shows the menu in the language of this thread.
    pub fn translate(&mut self) {
        if let Some([show, exit]) = &self.items {
            show.set_text(tr("Show ResourceMon"));
            exit.set_text(tr("Exit"));
        }
        #[cfg(target_os = "macos")]
        if self.menu.is_some() {
            self.menu = install_menu(&self.layouts);
        }
    }

    /// Lists the saved layouts in the menus at the top of the screen.
    pub fn show_layouts(&mut self, _layouts: &[crate::layouts::SavedLayout]) {
        #[cfg(target_os = "macos")]
        {
            self.layouts = _layouts.iter().map(|one| one.name.clone()).collect();
            if self.menu.is_some() {
                self.menu = install_menu(&self.layouts);
            }
        }
    }

    /// Whether the menus are at the top of the screen instead of in the window. Also puts their marks right.
    pub fn shows_menus(&self, _compact: bool, _on_top: bool, _previous: bool) -> bool {
        #[cfg(target_os = "macos")]
        if let Some(menu) = &self.menu {
            menu.follow(_compact, _on_top, _previous);
            return true;
        }
        false
    }

    /// Whether a hidden window could be brought back by the icon.
    pub fn has_icon(&self) -> bool {
        // The library makes an icon on every Linux desktop, also where nothing shows it.
        #[cfg(target_os = "linux")]
        if !self.bus.as_ref().is_some_and(shows_icons) {
            return false;
        }
        self.icon.is_some()
    }

    pub fn events(&self) -> Vec<Event> {
        let events = self.events.iter();
        events.flat_map(Receiver::try_iter).collect()
    }

    /// Does the same as Show in the menu, from any thread. Only the first call gets it.
    #[cfg(windows)]
    pub fn show(&mut self) -> impl Fn() + Send + 'static {
        self.show.take().unwrap_or_else(|| Box::new(|| ()))
    }

    pub fn describe(&mut self, text: String) {
        if let Some(icon) = &self.icon
            && text != self.tooltip
        {
            // Fails when the taskbar restarts; the next reading tries again.
            if icon.set_tooltip(Some(&text)).is_ok() {
                self.tooltip = text;
            }
        }
    }

    /// Shows a message of the system. Returns false where there is none.
    pub fn announce(&self, _text: &str) -> bool {
        #[cfg(windows)]
        if let Some(icon) = &self.icon {
            // The library numbers its icons from one, and this is the only one.
            let window = icon.window_handle() as isize;
            let taken = resourcemon_collectors::notify(window, 1, "ResourceMon", _text);
            if !taken {
                tracing::warn!("Windows refused a notification");
            }
            return taken;
        }
        false
    }

    pub fn status(&self) -> Status {
        match (self.wanted, self.held) {
            (None, _) => Status::Off,
            (Some(_), Some(_)) => Status::Ready,
            (Some(_), None) => Status::Unavailable,
        }
    }

    /// Whether a shortcut that is not in use here is free. Without a way to ask, it is.
    pub fn is_free(&self, text: &str) -> bool {
        let (Some(keys), Ok(wanted)) = (&self.keys, text.parse()) else {
            return true;
        };
        keys.register(wanted).is_ok() && keys.unregister(wanted).is_ok()
    }

    /// Uses the shortcut from settings instead of the present one.
    pub fn set_shortcut(&mut self, text: &str) {
        self.wanted = parse(text).and_then(|_| text.parse().ok());
        self.pause(true);
        self.pause(false);
    }

    /// Lets go of the shortcut, so that Preferences can record it, or takes it again.
    pub fn pause(&mut self, pause: bool) {
        // Asked for every frame, so a shortcut that another program has must not be tried each time.
        if pause == self.paused {
            return;
        }
        self.paused = pause;
        let Some(keys) = &self.keys else { return };
        if pause {
            if let Some(held) = self.held.take()
                && let Err(error) = keys.unregister(held)
            {
                tracing::warn!("shortcut not released: {error}");
            }
        } else if self.held.is_none()
            && let Some(wanted) = self.wanted
        {
            match keys.register(wanted) {
                Ok(()) => self.held = Some(wanted),
                Err(error) => tracing::warn!("shortcut not available: {error}"),
            }
        }
    }
}

/// Without them, the window shows its own.
#[cfg(target_os = "macos")]
fn install_menu(layouts: &[String]) -> Option<crate::menu::MacMenu> {
    crate::menu::MacMenu::install(layouts)
        .inspect_err(|error| tracing::warn!("no menus at the top of the screen: {error}"))
        .ok()
}

#[cfg(target_os = "linux")]
fn shows_icons(bus: &zbus::blocking::Connection) -> bool {
    let name = zbus::names::BusName::from_static_str("org.kde.StatusNotifierWatcher");
    let bus = zbus::blocking::fdo::DBusProxy::new(bus);
    let (Ok(bus), Ok(name)) = (bus, name) else {
        return false;
    };
    bus.name_has_owner(name).unwrap_or(false)
}

/// Hides a minimized window of X11. Its window manager has unmapped it already, so that hiding it changes nothing that the
/// manager could see, and the taskbar would keep it. For this case ICCCM 4.1.4 asks for a message to the root window.
#[cfg(target_os = "linux")]
pub fn withdraw(window: &winit::window::Window) -> Result<(), Box<dyn std::error::Error>> {
    use winit::raw_window_handle::HasWindowHandle;

    let Some(id) = x11_id(window.window_handle()?.as_raw())? else {
        return Ok(());
    };
    window.set_visible(false);
    tell_unmapped(id)
}

/// Nothing for a window of Wayland.
#[cfg(target_os = "linux")]
fn x11_id(
    window: winit::raw_window_handle::RawWindowHandle,
) -> Result<Option<u32>, std::num::TryFromIntError> {
    use winit::raw_window_handle::RawWindowHandle;
    match window {
        RawWindowHandle::Xlib(handle) => u32::try_from(handle.window).map(Some),
        RawWindowHandle::Xcb(handle) => Ok(Some(handle.window.get())),
        _ => Ok(None),
    }
}

#[cfg(target_os = "linux")]
fn tell_unmapped(window: u32) -> Result<(), Box<dyn std::error::Error>> {
    use x11rb::{
        connection::Connection,
        protocol::xproto::{ConnectionExt, EventMask, UNMAP_NOTIFY_EVENT, UnmapNotifyEvent},
    };

    let (server, screen) = x11rb::connect(None)?;
    let root = server.setup().roots[screen].root;
    let message = UnmapNotifyEvent {
        response_type: UNMAP_NOTIFY_EVENT,
        sequence: 0,
        event: root,
        window,
        from_configure: false,
    };
    let to = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
    server.send_event(false, root, to, message)?.check()?;
    Ok(())
}

fn build(menu: Menu) -> Result<TrayIcon, String> {
    let picture = image::load_from_memory(include_bytes!("../assets/icon.png"));
    let picture = picture.map_err(|error| error.to_string())?;
    // Large enough for every scale of the taskbar.
    let picture = picture.thumbnail(64, 64).into_rgba8();
    let (width, height) = picture.dimensions();
    let icon = Icon::from_rgba(picture.into_raw(), width, height);
    let attributes = TrayIconAttributes {
        icon: Some(icon.map_err(|error| error.to_string())?),
        tooltip: Some("ResourceMon".into()),
        menu: Some(Box::new(menu)),
        // A click opens the menu on a Mac, and the window elsewhere.
        menu_on_left_click: cfg!(target_os = "macos"),
        ..Default::default()
    };
    // Not with the builder, which takes a number for an ID, so that the icon would not be the first. See `announce`.
    TrayIcon::with_id("resourcemon", attributes).map_err(|error| error.to_string())
}

/// The form that settings store, such as `Ctrl+Shift+M`.
pub fn text(shortcut: KeyboardShortcut) -> String {
    let KeyboardShortcut {
        modifiers,
        logical_key,
    } = shortcut;
    let names = [
        (modifiers.ctrl, "Ctrl+"),
        (modifiers.alt, "Alt+"),
        (modifiers.shift, "Shift+"),
    ];
    let names = names.iter().filter(|(pressed, _)| *pressed);
    let mut text: String = names.map(|(_, name)| *name).collect();
    text.push_str(logical_key.name());
    text
}

/// A usable shortcut, or `None` for "None" and for anything else that is not one.
pub fn parse(text: &str) -> Option<KeyboardShortcut> {
    let (names, key) = text.rsplit_once('+')?;
    let mut modifiers = Modifiers::NONE;
    for name in names.split('+') {
        match name.trim() {
            "Ctrl" => modifiers.ctrl = true,
            "Alt" => modifiers.alt = true,
            "Shift" => modifiers.shift = true,
            _ => return None,
        }
    }
    let shortcut = KeyboardShortcut::new(modifiers, Key::from_name(key.trim())?);
    problem(shortcut).is_none().then_some(shortcut)
}

/// Why a combination cannot be used everywhere.
pub fn problem(shortcut: KeyboardShortcut) -> Option<&'static str> {
    let KeyboardShortcut {
        modifiers,
        logical_key: key,
    } = shortcut;
    let name = key.name().as_bytes();
    let function = name.len() > 1 && name[0] == b'F' && name[1..].iter().all(u8::is_ascii_digit);
    let one = name.len() == 1 && name[0].is_ascii_alphanumeric();
    let moves = matches!(
        key,
        Key::PageUp
            | Key::PageDown
            | Key::End
            | Key::Home
            | Key::ArrowLeft
            | Key::ArrowUp
            | Key::ArrowRight
            | Key::ArrowDown
            | Key::Insert
            | Key::Delete
    );
    if !(function || one || moves) {
        return Some(tr(
            "Use a letter, a digit, a function key or a navigation key.",
        ));
    }
    let count = [modifiers.ctrl, modifiers.alt, modifiers.shift];
    let count = count.iter().filter(|pressed| **pressed).count();
    // One alone would take over shortcuts such as Ctrl+C in every program.
    if count < 2 {
        return Some(tr("Use at least two of Ctrl, Alt and Shift."));
    }
    if key == Key::Delete && modifiers.ctrl && modifiers.alt {
        return Some(tr("The system keeps this one for itself."));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(target_os = "linux")]
    fn only_windows_of_x11_have_an_id() {
        use winit::raw_window_handle::{RawWindowHandle, XlibWindowHandle};
        let xlib = |id| x11_id(RawWindowHandle::Xlib(XlibWindowHandle::new(id)));
        assert_eq!(xlib(7), Ok(Some(7)));
        assert!(xlib(u64::MAX).is_err());
        let surface = std::ptr::NonNull::dangling();
        let wayland = winit::raw_window_handle::WaylandWindowHandle::new(surface);
        assert_eq!(x11_id(RawWindowHandle::Wayland(wayland)), Ok(None));
    }

    #[test]
    fn every_usable_key_survives_settings_and_means_something_to_the_system() {
        let modifiers = Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::NONE
        };
        let mut usable = 0;
        for key in Key::ALL {
            let shortcut = KeyboardShortcut::new(modifiers, *key);
            if problem(shortcut).is_some() {
                continue;
            }
            usable += 1;
            let text = text(shortcut);
            assert_eq!(parse(&text), Some(shortcut), "{text}");
            let known: Result<HotKey, _> = text.parse();
            assert!(known.is_ok() || text.contains('F'), "{text}");
        }
        assert!(usable >= 26 + 10 + 12 + 10, "{usable}");
        assert!(parse(DEFAULT).is_some() && DEFAULT.parse::<HotKey>().is_ok());
    }

    #[test]
    fn combinations_that_would_disturb_other_programs_are_refused() {
        for text in [
            OFF,
            "",
            "M",
            "Ctrl+C",
            "Shift+F5",
            "Ctrl+Alt+Delete",
            "Ctrl+Shift+Escape",
            "Win+Alt+M",
            "Ctrl+Shift+",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    #[test]
    fn without_an_icon_nothing_happens() {
        let mut tray = Tray::default();
        tray.set_shortcut(DEFAULT);
        assert_eq!(tray.status(), Status::Unavailable);
        tray.set_shortcut(OFF);
        assert_eq!(tray.status(), Status::Off);
        assert!(tray.events().is_empty() && !tray.has_icon());
    }
}
