//! ResourceMon desktop application.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod activity;
mod app;
mod ask;
mod background;
mod bench;
mod chart;
mod control;
mod dashboard;
mod export;
mod fields;
mod finishes;
mod gauges;
mod guide;
mod hardware;
mod history;
mod keeper;
mod palettes;
mod picture;
mod pictures;
mod popout;
mod preferences;
mod processes;
mod reliability;
#[cfg(windows)]
mod service;
mod settings;
mod theme;
mod title;
mod tour;
mod tray;
mod trends;
mod updates;
mod widgets;

use eframe::egui;
use resourcemon_collectors::SystemCollector;
use resourcemon_core::Sampler;
use resourcemon_monitor::{captures, devices as resources, format, http, lang, tf};
use tracing_subscriber::EnvFilter;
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

fn main() -> eframe::Result {
    if let Some(code) = resourcemon_collectors::service_helper() {
        std::process::exit(code);
    }
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()))
        .with_writer(std::io::stderr)
        .init();

    let mut store = settings::Store::open(settings::default_path());
    #[cfg(windows)]
    let single = match resourcemon_collectors::Single::claim(&copy_name(store.path())) {
        Ok(None) => return Ok(()),
        Ok(single) => single,
        Err(error) => {
            tracing::warn!("other copies cannot be found: {error}");
            None
        }
    };
    let settings = &mut store.settings;
    settings.compact = settings.starts_compact();
    settings.speak();
    let glass = theme::glass_supported();
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png"));
    let mut viewport = egui::ViewportBuilder::default()
        .with_app_id("ResourceMon")
        .with_icon(icon.unwrap_or_default())
        // Only possible when the window is created. Themes without glass paint over all of it.
        .with_transparent(glass);
    viewport = if settings.compact {
        // The first frame corrects the height.
        viewport.with_inner_size([settings.compact_width, 150.0])
    } else {
        viewport
            .with_inner_size(settings.window)
            .with_min_inner_size(settings::MIN_WINDOW)
    };
    if cfg!(target_os = "linux") && settings.menu_in_title {
        viewport = viewport.with_decorations(false);
    }
    if settings.on_top {
        viewport = viewport.with_always_on_top();
    }
    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "ResourceMon",
        options,
        Box::new(|creation| {
            let ctx = creation.egui_ctx.clone();
            let sampler = Sampler::start(
                store.settings.monitoring.interval(),
                || SystemCollector::new().expect("this operating system is not supported"),
                move || ctx.request_repaint(),
            )?;
            #[cfg_attr(not(windows), expect(unused_mut))]
            let mut tray = tray::Tray::new(&creation.egui_ctx, &store.settings.shortcut);
            #[cfg(windows)]
            {
                if let Some(single) = single {
                    single.listen(tray.show())?;
                }
                if let Some(place) = store.settings.position
                    && let Ok(handle) = creation.window_handle()
                    && let RawWindowHandle::Win32(handle) = handle.as_raw()
                {
                    resourcemon_collectors::place(handle.hwnd.get(), place);
                }
            }
            Ok(Box::new(app::App::new(
                &creation.egui_ctx,
                store,
                sampler,
                tray,
                glass,
            )))
        }),
    )
}
