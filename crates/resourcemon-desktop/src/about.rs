//! About ResourceMon, and the licenses of what it is made of.

use std::path::{Path, PathBuf};

use eframe::egui::{
    Align, CentralPanel, Context, Frame, Key, Label, Layout, Margin, OpenUrl, Panel, RichText,
    ScrollArea, Ui, ViewportCommand, ViewportId, vec2,
};

use crate::{
    dialog, format,
    lang::tr,
    logs, pictures, processes, tf, theme,
    updates::Updates,
    widgets::{drawn_button, told_to_close},
};

const SOURCE: &str = "github.com/galenblakeman/ResourceMon";
/// Made by `build.rs`.
const PACKAGES: &str = include_str!(concat!(env!("OUT_DIR"), "/packages.txt"));
/// What is in the programs and not a package. `packaging/third-party.hbs` has the same.
const PARTS: [[&str; 4]; 3] = [
    [
        "Saira Semi Condensed, Exo 2, Oxanium, Antonio, Share Tech Mono",
        "SairaSemiCondensed-Regular.ttf, SairaSemiCondensed-SemiBold.ttf, Exo2.ttf, Oxanium.ttf, Antonio.ttf, ShareTechMono-Regular.ttf",
        "OFL-1.1",
        "https://openfontlicense.org",
    ],
    [
        "PawnIO modules",
        "AMDFamily17.bin, IntelMSR.bin, LpcIO.bin",
        "LGPL-2.1",
        "https://www.gnu.org/licenses/old-licenses/lgpl-2.1.html",
    ],
    [
        "LibreHardwareMonitor, adaa-superio",
        "board.rs",
        "MPL-2.0",
        "https://mozilla.org/MPL/2.0/",
    ],
];

pub fn id() -> ViewportId {
    ViewportId::from_hash_of("about")
}

fn licenses_id() -> ViewportId {
    ViewportId::from_hash_of("licenses")
}

pub struct About {
    licenses: bool,
    /// The full texts, which only the packages contain.
    texts: Option<PathBuf>,
    logs: Option<PathBuf>,
    /// Whether the folder of the logs could not be opened.
    failed: bool,
}

impl About {
    pub fn new(settings: Option<&Path>) -> Self {
        Self {
            licenses: false,
            texts: texts(),
            logs: settings.and_then(logs::folder),
            failed: false,
        }
    }

    /// Shows the windows. Returns whether the first stays open.
    pub fn show(&mut self, ctx: &Context, updates: &mut Updates, dropped: u64) -> bool {
        let title = tr("About ResourceMon");
        let open = dialog::show(ctx, id(), title, [620.0, 540.0], [420.0, 350.0], |ui| {
            window(ui, |ui| self.content(ui, updates, dropped))
        });
        if self.licenses {
            let title = tr("Third-party licenses");
            let (size, smallest) = ([680.0, 640.0], [440.0, 350.0]);
            self.licenses = dialog::show(ctx, licenses_id(), title, size, smallest, |ui| {
                window(ui, |ui| licenses(ui, self.texts.as_deref()))
            });
        }
        open
    }

    fn content(&mut self, ui: &mut Ui, updates: &mut Updates, dropped: u64) {
        let palette = theme::palette(ui);
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add_space(12.0);
                ui.label(RichText::new("ResourceMon").font(theme::semibold(28.0)));
                ui.add_space(8.0);
                ui.label(tf!("Version {version}", version = env!("CARGO_PKG_VERSION")));
                ui.add_space(16.0);
                ui.label(tr("Lightweight resource monitor"));
                ui.add_space(20.0);
                let license = tf!("{owner} · {name} License", owner = owner(), name = "MIT");
                ui.label(RichText::new(license).weak());
                ui.add_space(8.0);
                let link = RichText::new(SOURCE).color(palette.accent);
                ui.hyperlink_to(link, format!("https://{SOURCE}"))
                    .on_hover_text(tr("ResourceMon source code on GitHub"));
                ui.add_space(28.0);
            });
            ui.separator();
            ui.add_space(12.0);
            ui.label(RichText::new(tr("Updates")).font(theme::semibold(18.0)));
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| match updates.checked {
                Some(time) => {
                    ui.label(tr("Last checked"));
                    ui.label(format::date_and_time(time));
                }
                None => {
                    ui.label(tr("Not checked since ResourceMon started"));
                }
            });
            updates.show(ui);
            if dropped > 0 {
                ui.add_space(8.0);
                ui.label(tf!(
                    "{dropped} readings were skipped because the window was not responding.",
                    dropped
                ));
            }
            ui.add_space(16.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button(tr("Third-party licenses")).clicked() {
                    ui.ctx()
                        .send_viewport_cmd_to(licenses_id(), ViewportCommand::Focus);
                    self.licenses = true;
                }
                let button = drawn_button(ui, true, tr("Open logs folder"), pictures::folder);
                let help = tr("Open the folder containing ResourceMon diagnostic logs.");
                if button.on_hover_text(help).clicked() {
                    let folder = self.logs.as_deref().filter(|folder| folder.is_dir());
                    self.failed = !folder.is_some_and(processes::open);
                }
            });
            if self.failed {
                ui.label(tr(
                    "The logs folder could not be opened. Logging may be unavailable or the folder may no longer exist.",
                ));
            }
        });
    }
}

/// The contents above a line, and a button that closes. Returns whether the window stays open.
fn window(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) -> bool {
    let fill = theme::palette(ui).surface;
    let mut open = !ui.input(|input| input.key_pressed(Key::Escape) || told_to_close(input));
    Panel::bottom("close")
        .resizable(false)
        .frame(
            Frame::new()
                .fill(fill)
                .inner_margin(Margin::symmetric(24, 12)),
        )
        .show(ui, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                open &= !drawn_button(ui, true, tr("Close"), pictures::cancel).clicked();
            });
        });
    let frame = Frame::new()
        .fill(fill)
        .inner_margin(Margin::symmetric(24, 12));
    CentralPanel::default().frame(frame).show(ui, contents);
    open
}

fn licenses(ui: &mut Ui, texts: Option<&Path>) {
    let palette = theme::palette(ui);
    ui.add_space(8.0);
    ui.label(RichText::new(tr("Third-party licenses")).font(theme::semibold(24.0)));
    ui.add_space(6.0);
    let muted = |text: &str| RichText::new(text).weak();
    ui.label(muted(tr(
        "Components used by ResourceMon retain their own licenses.",
    )));
    match texts {
        Some(file) => {
            if ui.button(tr("Open the full license texts")).clicked() {
                processes::open(file);
            }
        }
        None => {
            ui.label(muted(tr(
                "This copy was built from source, without the full license texts. The links open them online.",
            )));
        }
    }
    ui.add_space(8.0);
    let packages: Vec<_> = PACKAGES.lines().collect();
    let height = 52.0;
    ui.spacing_mut().item_spacing.y = 0.0;
    let area = ScrollArea::vertical().auto_shrink(false);
    area.show_rows(ui, height, PARTS.len() + packages.len(), |ui, rows| {
        for row in rows {
            let entry = match PARTS.get(row) {
                Some(part) => Some((part[0], part[1], part[2], part[3].to_owned())),
                None => package(packages[row - PARTS.len()]),
            };
            let Some((name, version, license, page)) = entry else {
                continue;
            };
            let size = vec2(ui.available_width(), height);
            let layout = Layout::right_to_left(Align::Center);
            let row = ui.allocate_ui_with_layout(size, layout, |ui| {
                ui.set_min_size(size);
                ui.add_space(8.0);
                let link = ui.link(RichText::new(tr("View license")).color(palette.accent));
                link.widget_info(|| {
                    let label = tf!("View license for {name}", name);
                    eframe::egui::WidgetInfo::labeled(eframe::egui::Role::Link, true, label)
                });
                if link.on_hover_text(&page).clicked() {
                    ui.ctx().open_url(OpenUrl::new_tab(page));
                }
                ui.add_space(16.0);
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.add_space(8.0);
                    let name = RichText::new(name).font(theme::semibold(14.0));
                    ui.add(Label::new(name).truncate());
                    let below = muted(&format!("{version} · {license}"));
                    ui.add(Label::new(below).truncate());
                });
            });
            let line = ui.visuals().widgets.noninteractive.bg_stroke;
            let area = row.response.rect;
            ui.painter().hline(area.x_range(), area.bottom(), line);
        }
    });
}

/// The name, the version, the license and a page with its text.
fn package(line: &str) -> Option<(&str, &str, &str, String)> {
    let [name, version, license] = line.split('|').collect::<Vec<_>>().try_into().ok()?;
    // The files of this very version, of which most contain the license with the names of its authors.
    let page = format!("https://docs.rs/crate/{name}/{version}/source/");
    Some((name, version, license, page))
}

/// The line of the license that says whose it is.
fn owner() -> String {
    let mut lines = include_str!("../../../LICENSE").lines();
    lines
        .find(|line| line.starts_with("Copyright"))
        .unwrap_or_default()
        .replace("(c)", "©")
}

/// Where the packages put it: beside the program, in the resources of a Mac app, or with the documents of Linux.
fn texts() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    let folder = program.parent()?;
    let places = [
        folder.to_owned(),
        folder.join("../Resources"),
        "/usr/share/doc/resourcemon".into(),
    ];
    let mut files = places.iter().map(|place| place.join("THIRD-PARTY.html"));
    files.find(|file| file.is_file())
}

#[cfg(test)]
mod tests {
    use egui_kittest::{Harness, kittest::Queryable};

    use super::*;

    #[test]
    fn every_package_and_part_is_listed_with_a_license() {
        let packages: Vec<_> = PACKAGES
            .lines()
            .map(|line| package(line).unwrap())
            .collect();
        assert!(packages.len() > 100);
        for (name, version, license, _) in &packages {
            assert!(!license.is_empty(), "{name}");
            assert!(version.starts_with(|c: char| c.is_ascii_digit()), "{name}");
        }
        for name in ["eframe", "rmcp", "clap", "rusqlite"] {
            assert!(packages.iter().any(|package| package.0 == name), "{name}");
        }
        assert!(owner().contains("Galen Blakeman"));
        let html = include_str!("../../../packaging/third-party.hbs");
        for [_, files, _, page] in PARTS {
            assert!(files.split(", ").all(|file| html.contains(file)));
            assert!(html.contains(page));
        }
    }

    #[test]
    fn the_licenses_say_when_the_texts_are_missing() {
        let list = |texts: Option<&'static str>| {
            let mut ready = false;
            let mut harness = Harness::new_ui(move |ui| {
                // Fonts are there from the next frame.
                if std::mem::replace(&mut ready, true) {
                    licenses(ui, texts.map(Path::new));
                } else {
                    theme::install_fonts(ui.ctx());
                }
            });
            harness.run();
            harness
        };
        let harness = list(None);
        harness.get_by_label_contains("This copy was built from source");
        harness.get_by_label("PawnIO modules");
        harness.get_by_label("View license for PawnIO modules");
        let harness = list(Some("THIRD-PARTY.html"));
        harness.get_by_label("Open the full license texts");
        assert!(harness.query_by_label_contains("from source").is_none());
    }
}
