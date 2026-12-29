//! The menus at the top of the screen on a Mac. Elsewhere, and in the tests, the window draws them itself.

use eframe::egui::KeyboardShortcut;
use tray_icon::menu::{
    CheckMenuItem, IsMenuItem, Menu, MenuId, MenuItem, PredefinedMenuItem, Result, Submenu,
    accelerator::Accelerator,
};

use crate::{
    app::{EXPORT, GUIDE, HARDWARE, HISTORY, OPEN, PREFERENCES},
    lang::tr,
    layouts::{self, MAX_LAYOUTS},
    tour::Topic,
};

/// What an item asks for. The system does the others itself, such as Hide.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    About,
    CheckForUpdates,
    Preferences,
    Quit,
    OpenIncident,
    Export,
    Full,
    Compact,
    Arrange,
    OnTop,
    SaveLayout,
    /// By its place in the list.
    ApplyLayout(usize),
    PreviousLayout,
    ManageLayouts,
    ResetLayout,
    History,
    Hardware,
    Tests,
    Tour(Topic),
    Guide,
    Shortcuts,
}

impl Command {
    fn all() -> impl Iterator<Item = Self> {
        let topics = Topic::ALL.iter().map(|(topic, _)| Self::Tour(*topic));
        [
            Self::About,
            Self::CheckForUpdates,
            Self::Preferences,
            Self::Quit,
            Self::OpenIncident,
            Self::Export,
            Self::Full,
            Self::Compact,
            Self::Arrange,
            Self::OnTop,
            Self::SaveLayout,
            Self::PreviousLayout,
            Self::ManageLayouts,
            Self::ResetLayout,
            Self::History,
            Self::Hardware,
            Self::Tests,
            Self::Guide,
            Self::Shortcuts,
        ]
        .into_iter()
        .chain(topics)
        .chain((0..MAX_LAYOUTS).map(Self::ApplyLayout))
    }

    fn id(self) -> MenuId {
        MenuId::new(format!("{self:?}"))
    }

    /// `None` for items of other menus.
    pub fn find(id: &MenuId) -> Option<Self> {
        Self::all().find(|command| command.id() == *id)
    }

    fn item(self, text: &str, shortcut: Option<KeyboardShortcut>) -> MenuItem {
        MenuItem::with_id(self.id(), text, true, shortcut.and_then(accelerator))
    }

    fn check(self, text: &str) -> CheckMenuItem {
        CheckMenuItem::with_id(self.id(), text, true, false, None)
    }
}

fn accelerator(shortcut: KeyboardShortcut) -> Option<Accelerator> {
    let modifiers = shortcut.modifiers;
    let command = if modifiers.command { "Cmd+" } else { "" };
    let shift = if modifiers.shift { "Shift+" } else { "" };
    let key = shortcut.logical_key.name();
    format!("{command}{shift}{key}").parse().ok()
}

pub struct MacMenu {
    /// The system shows it only as long as it exists.
    _menu: Menu,
    full: CheckMenuItem,
    compact: CheckMenuItem,
    on_top: CheckMenuItem,
    previous: MenuItem,
}

impl MacMenu {
    /// Replaces the menus of the app, in the language of this thread. Call it on the thread of the window.
    pub fn install(layouts: &[String]) -> Result<Self> {
        let view = View::new(layouts)?;
        let menus = [
            app_menu(),
            file_menu(),
            Ok(view.menu),
            tools_menu(),
            window_menu(),
            help_menu(),
        ];
        let menus: Vec<Submenu> = menus.into_iter().collect::<Result<_>>()?;
        let items: Vec<&dyn IsMenuItem> = menus.iter().map(|one| one as _).collect();
        let menu = Menu::with_items(&items)?;
        menu.init_for_nsapp();
        // The system adds the list of windows to one, and a search to the other.
        if let [.., window, help] = &*menus {
            window.set_as_windows_menu_for_nsapp();
            help.set_as_help_menu_for_nsapp();
        }
        Ok(Self {
            _menu: menu,
            full: view.full,
            compact: view.compact,
            on_top: view.on_top,
            previous: view.previous,
        })
    }

    /// Checks what is so now. A click changes the mark of its item by itself, also of one that was chosen already.
    pub fn follow(&self, compact: bool, on_top: bool, previous: bool) {
        if self.previous.is_enabled() != previous {
            self.previous.set_enabled(previous);
        }
        for (item, checked) in [
            (&self.full, !compact),
            (&self.compact, compact),
            (&self.on_top, on_top),
        ] {
            if item.is_checked() != checked {
                item.set_checked(checked);
            }
        }
    }
}

fn app_menu() -> Result<Submenu> {
    let line = PredefinedMenuItem::separator;
    // The system shows the name of the app instead of this one.
    Submenu::with_items(
        "ResourceMon",
        true,
        &[
            &Command::About.item(tr("About ResourceMon"), None),
            &Command::CheckForUpdates.item(tr("Check for updates"), None),
            &line(),
            &Command::Preferences.item(tr("Preferences…"), Some(PREFERENCES)),
            &line(),
            &PredefinedMenuItem::services(Some(tr("Services"))),
            &line(),
            &PredefinedMenuItem::hide(Some(tr("Hide ResourceMon"))),
            &PredefinedMenuItem::hide_others(Some(tr("Hide others"))),
            &PredefinedMenuItem::show_all(Some(tr("Show all"))),
            &line(),
            // Not the system's own, which would not let the app ask first.
            &MenuItem::with_id(
                Command::Quit.id(),
                tr("Quit ResourceMon"),
                true,
                "Cmd+Q".parse().ok(),
            ),
        ],
    )
}

fn file_menu() -> Result<Submenu> {
    let line = PredefinedMenuItem::separator;
    Submenu::with_items(
        tr("File"),
        true,
        &[
            &Command::OpenIncident.item(tr("Open incident…"), Some(OPEN)),
            &Command::Export.item(tr("Export CSV…"), Some(EXPORT)),
            &line(),
            // Here too, as in MacMon. The menu of the app has the key, because only one item can.
            &Command::Preferences.item(tr("Preferences…"), None),
            &line(),
            &PredefinedMenuItem::close_window(Some(tr("Close window"))),
        ],
    )
}

/// The menu View, and its items that change later.
struct View {
    menu: Submenu,
    full: CheckMenuItem,
    compact: CheckMenuItem,
    on_top: CheckMenuItem,
    previous: MenuItem,
}

impl View {
    fn new(layouts: &[String]) -> Result<Self> {
        let line = PredefinedMenuItem::separator;
        let apply = saved_layouts(layouts)?;
        let full = Command::Full.check(tr("Full view"));
        let compact = Command::Compact.check(tr("Compact view"));
        let arrange = Command::Arrange.item(tr("Arrange gauges"), None);
        let on_top = Command::OnTop.check(tr("Keep on top"));
        let previous = Command::PreviousLayout.item(tr("Previous layout"), None);
        apply.append(&previous)?;
        let history = Command::History.item(tr("History"), Some(HISTORY));
        let menu = Submenu::with_items(
            tr("View"),
            true,
            &[
                &full,
                &compact,
                &line(),
                &arrange,
                &on_top,
                &line(),
                &Command::SaveLayout.item(tr("Save layout…"), None),
                &apply,
                &Command::ManageLayouts.item(tr("Manage layouts…"), None),
                &Command::ResetLayout.item(tr("Reset layout"), None),
                &line(),
                &history,
            ],
        )?;
        Ok(Self {
            menu,
            full,
            compact,
            on_top,
            previous,
        })
    }
}

fn saved_layouts(layouts: &[String]) -> Result<Submenu> {
    let menu = Submenu::new(tr("Apply layout"), true);
    for (at, name) in layouts.iter().enumerate().take(MAX_LAYOUTS) {
        // One alone would mark the next letter as a key.
        let name = name.replace('&', "&&");
        menu.append(&Command::ApplyLayout(at).item(&name, Some(layouts::shortcut(at))))?;
    }
    if !layouts.is_empty() {
        menu.append(&PredefinedMenuItem::separator())?;
    }
    Ok(menu)
}

fn tools_menu() -> Result<Submenu> {
    Submenu::with_items(
        tr("Tools"),
        true,
        &[
            &Command::Hardware.item(tr("Hardware Info"), Some(HARDWARE)),
            &Command::Tests.item(tr("Performance tests"), None),
        ],
    )
}

fn window_menu() -> Result<Submenu> {
    Submenu::with_items(
        tr("Window"),
        true,
        &[
            &PredefinedMenuItem::minimize(Some(tr("Minimize"))),
            &PredefinedMenuItem::maximize(Some(tr("Zoom"))),
        ],
    )
}

fn tours() -> Result<Submenu> {
    let menu = Submenu::new(tr("Guided tour"), true);
    for (topic, name) in Topic::ALL {
        menu.append(&Command::Tour(topic).item(tr(name), None))?;
        if topic == Topic::Basics {
            menu.append(&PredefinedMenuItem::separator())?;
        }
    }
    Ok(menu)
}

fn help_menu() -> Result<Submenu> {
    let line = PredefinedMenuItem::separator;
    Submenu::with_items(
        tr("Help"),
        true,
        &[
            &tours()?,
            &line(),
            &Command::Guide.item(tr("Guide"), Some(GUIDE)),
            &Command::Shortcuts.item(tr("Keyboard shortcuts"), None),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_item_is_found_again_and_every_key_is_understood() {
        for command in Command::all() {
            assert_eq!(Command::find(&command.id()), Some(command));
        }
        assert_eq!(Command::find(&MenuId::new("7")), None);
        for shortcut in [EXPORT, GUIDE, HARDWARE, HISTORY, OPEN, PREFERENCES] {
            assert!(accelerator(shortcut).is_some(), "{shortcut:?}");
        }
        for at in 0..MAX_LAYOUTS {
            assert!(accelerator(layouts::shortcut(at)).is_some(), "{at}");
        }
    }
}
