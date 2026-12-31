//! ResourceMon desktop application.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod about;
mod activity;
mod agents;
mod app;
mod arranging;
mod ask;
mod background;
mod bench;
mod chart;
mod control;
mod dashboard;
mod dialog;
mod export;
mod fields;
mod finishes;
mod gallery;
mod gauges;
mod growth;
mod guide;
mod hardware;
mod history;
mod instruments;
mod keeper;
mod layouts;
mod log;
mod logs;
#[cfg(target_os = "macos")]
mod menu;
mod palettes;
mod picture;
mod pictures;
mod popout;
mod preferences;
mod processes;
mod quick;
mod rail;
mod reliability;
#[cfg(windows)]
mod service;
mod settings;
mod shortcuts;
mod styles;
mod theme;
mod title;
mod tour;
mod tray;
mod trends;
mod updates;
mod welcome;
mod widgets;

use eframe::egui;
use resourcemon_collectors::SystemCollector;
use resourcemon_core::Sampler;
use resourcemon_monitor::{captures, devices as resources, format, http, lang, tf};
use tracing_subscriber::{EnvFilter, Layer, layer::SubscriberExt, util::SubscriberInitExt};
#[cfg(windows)]
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// The same for all copies that use these settings.
#[cfg(windows)]
fn copy_name(settings: Option<&std::path::Path>) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut name = DefaultHasher::new();
    let settings = settings.map(|path| path.to_string_lossy().to_lowercase());
    settings.hash(&mut name);
    format!("{:x}", name.finish())
}

const TITLE: &str = concat!("ResourceMon ", env!("CARGO_PKG_VERSION"));

/// The window as it was the last time.
fn viewport(settings: &settings::Settings, glass: bool) -> egui::ViewportBuilder {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png"));
    let mut viewport = egui::ViewportBuilder::default()
        .with_app_id("ResourceMon")
        .with_icon(icon.unwrap_or_default())
        // Only possible when the window is created. Themes without glass paint over all of it.
        .with_transparent(glass);
    viewport = if settings.compact {
        // The first frame corrects the height.
        let theme = &theme::finish(settings.theme, false).design;
        let side = settings.gauge_side.or(theme.side);
        let width = if side.is_beside() {
            settings::COMPACT_COLUMN
        } else {
            settings.compact_width
        };
        viewport.with_inner_size([width, 150.0])
    } else {
        viewport
            .with_inner_size(settings.window)
            .with_min_inner_size(settings::MIN_WINDOW)
    };
    if cfg!(target_os = "linux") && settings.menu_in_title {
        viewport = viewport.with_decorations(false);
    }
    // Windows has the version in the row of the menus. For a Mac see `start`.
    if cfg!(target_os = "linux") {
        viewport = viewport.with_title(TITLE);
    }
    if settings.on_top {
        viewport = viewport.with_always_on_top();
    }
    viewport
}

#[cfg(windows)]
fn place(creation: &eframe::CreationContext<'_>, position: Option<[i32; 2]>) {
    if let Some(place) = position
        && let Ok(handle) = creation.window_handle()
        && let RawWindowHandle::Win32(handle) = handle.as_raw()
    {
        resourcemon_collectors::place(handle.hwnd.get(), place);
    }
}

type Failure = Box<dyn std::error::Error + Send + Sync>;

/// Begins to collect, and fills the window.
fn start(
    creation: &eframe::CreationContext<'_>,
    store: settings::Store,
    #[cfg(windows)] single: Option<resourcemon_collectors::Single>,
    glass: bool,
) -> Result<Box<dyn eframe::App>, Failure> {
    let ctx = creation.egui_ctx.clone();
    let sampler = Sampler::start(
        store.settings.monitoring.interval(),
        || SystemCollector::new().expect("this operating system is not supported"),
        // At once would mean two frames for each reading, and one shows all of it.
        move || ctx.request_repaint_after(std::time::Duration::from_millis(1)),
    )?;
    #[cfg_attr(not(windows), expect(unused_mut))]
    let mut tray = tray::Tray::new(&creation.egui_ctx, &store.settings.shortcut);
    #[cfg(windows)]
    {
        if let Some(single) = single {
            single.listen(tray.show())?;
        }
        place(creation, store.settings.position);
    }
    let ctx = &creation.egui_ctx;
    // Not when the window is created, because the app menu would get the same name.
    #[cfg(target_os = "macos")]
    ctx.send_viewport_cmd(egui::ViewportCommand::Title(TITLE.into()));
    Ok(Box::new(app::App::new(ctx, store, sampler, tray, glass)))
}

/// Reports warnings, errors and panics. They are written beside the settings for as long as the result is kept.
fn report(settings: Option<&std::path::Path>) -> Option<logs::Logs> {
    let folder = settings.and_then(logs::folder);
    let logs = folder.and_then(logs::Logs::start);
    let wanted = EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into());
    let terminal = tracing_subscriber::fmt::layer().with_writer(std::io::stderr);
    tracing_subscriber::registry()
        .with(terminal.with_filter(wanted))
        .with(logs.as_ref().map(logs::Logs::layer))
        .init();
    // A released copy has no console. What the message says stays out of the log, because it can quote any text.
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        if let Some(place) = panic.location() {
            tracing::error!("failed at {place}");
        }
        usual(panic);
    }));
    logs
}

#[cfg(target_os = "macos")]
fn prepare_menu() {
    // The app menu says "About", "Hide" and "Quit" with this name, not with the one of the package.
    objc2_foundation::NSProcessInfo::processInfo()
        .setProcessName(&objc2_foundation::NSString::from_str("ResourceMon"));
    // The system would otherwise put items for tabs into the menu View.
    if let Some(main) = objc2_foundation::MainThreadMarker::new() {
        objc2_app_kit::NSWindow::setAllowsAutomaticWindowTabbing(false, main);
    }
}

fn main() -> eframe::Result {
    if let Some(code) = resourcemon_collectors::service_helper() {
        std::process::exit(code);
    }
    let path = settings::default_path();
    let _logs = report(path.as_deref());
    let mut store = settings::Store::open(path);
    #[cfg(windows)]
    let single = match resourcemon_collectors::Single::claim(&copy_name(store.path())) {
        Ok(None) => return Ok(()),
        Ok(single) => single,
        Err(error) => {
            tracing::warn!("other copies cannot be found: {error}");
            None
        }
    };
    #[cfg(not(windows))]
    store.claim();
    let settings = &mut store.settings;
    settings.compact = settings.starts_compact();
    settings.speak();
    let glass = theme::glass_supported();
    #[cfg(target_os = "macos")]
    prepare_menu();
    let options = eframe::NativeOptions {
        viewport: viewport(settings, glass),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "ResourceMon",
        options,
        Box::new(move |creation| {
            start(
                creation,
                store,
                #[cfg(windows)]
                single,
                glass,
            )
        }),
    )
    .inspect_err(|error| tracing::error!("the window did not open: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_opens_as_it_was() {
        let mut settings = settings::Settings {
            window: [900.0, 700.0],
            compact_width: 640.0,
            ..Default::default()
        };
        let full = viewport(&settings, true);
        assert_eq!(full.inner_size, Some(egui::vec2(900.0, 700.0)));
        assert_eq!(full.min_inner_size, Some(settings::MIN_WINDOW.into()));
        assert_eq!((full.transparent, full.window_level), (Some(true), None));
        assert!(full.icon.is_some_and(|icon| !icon.is_empty()));
        let version = |title: String| title.ends_with(env!("CARGO_PKG_VERSION"));
        assert_eq!(full.title.is_some_and(version), cfg!(target_os = "linux"));
        settings.compact = true;
        settings.on_top = true;
        let compact = viewport(&settings, false);
        assert_eq!(compact.inner_size.map(|size| size.x), Some(640.0));
        assert_eq!(compact.min_inner_size, None);
        settings.theme = settings::Theme::Helix;
        let column = viewport(&settings, false);
        assert_eq!(column.inner_size.map(|size| size.x), Some(200.0));
        assert_eq!(compact.window_level, Some(egui::WindowLevel::AlwaysOnTop));
    }
}
