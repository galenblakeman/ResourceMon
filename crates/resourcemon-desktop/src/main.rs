//! ResourceMon desktop application.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod chart;
mod dashboard;
mod finishes;
mod format;
mod gauges;
mod preferences;
mod processes;
mod resources;
mod settings;
mod theme;
mod widgets;

use eframe::egui;
use resourcemon_collectors::SystemCollector;
use resourcemon_core::Sampler;
use tracing_subscriber::EnvFilter;

fn main() -> eframe::Result {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()))
        .with_writer(std::io::stderr)
        .init();

    let store = settings::Store::open(settings::default_path());
    let glass = theme::glass_supported();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("ResourceMon")
            .with_inner_size(store.settings.window)
            .with_min_inner_size(settings::MIN_WINDOW)
            // Only possible when the window is created. Themes without glass paint over all of it.
            .with_transparent(glass),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "ResourceMon",
        options,
        Box::new(|creation| {
            let ctx = creation.egui_ctx.clone();
            let sampler = Sampler::start(
                store.settings.interval(),
                || SystemCollector::new().expect("this operating system is not supported"),
                move || ctx.request_repaint(),
            )?;
            Ok(Box::new(app::App::new(
                &creation.egui_ctx,
                store,
                sampler,
                glass,
            )))
        }),
    )
}
