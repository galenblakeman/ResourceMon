//! A window with every style of a gauge, to choose one for all gauges or for one of them.

use eframe::egui::{
    self, CentralPanel, Context, FontId, Frame, Margin, Panel, ScrollArea, Stroke, StrokeKind, Ui,
    UiBuilder, ViewportId, vec2,
};
use resourcemon_core::{History, SystemSample};
use resourcemon_monitor::{Resource, reading::Reading};

use crate::{
    dashboard::gauges_in_row,
    dialog,
    gallery::{self, Card, Outcome},
    gauges,
    lang::tr,
    resources::Devices,
    settings::{Gauges, Settings},
    tf, theme,
};

/// Six gauges fit beside each other in every style.
const SIZE: [f32; 2] = [940.0, 760.0];
const SMALLEST: [f32; 2] = [480.0, 480.0];
/// Around a gauge in its card.
const MARGIN: f32 = 10.0;

/// The made-up readings that the gauges show, and the time they cover.
pub struct Example<'a> {
    pub history: &'a History,
    pub sample: &'a SystemSample,
    pub devices: &'a Devices,
    pub seconds: f64,
}

impl Example<'_> {
    fn gauge(&self, ui: &mut Ui, gauge: (Reading, Gauges)) {
        gauges::show(
            ui,
            self.history,
            gauge,
            // The example has a sample every second.
            (self.seconds, 1.0),
            self.devices,
            self.sample,
            0.0,
        );
    }
}

pub struct Styles {
    /// The gauge to choose for, or `None` for all of them.
    pub of: Option<Reading>,
    title: String,
    chosen: Gauges,
    /// Whether the chosen style was brought into view.
    placed: bool,
}

impl Styles {
    pub fn new(of: Option<Reading>, title: String, chosen: Gauges) -> Self {
        Self {
            of,
            title,
            // What the gauge draws, where it has a style that it cannot have.
            chosen: of.map_or(chosen, |of| chosen.for_reading(of)),
            placed: false,
        }
    }

    pub fn id() -> ViewportId {
        ViewportId::from_hash_of("gauge styles")
    }

    pub fn is_for(&self, of: Option<Reading>) -> bool {
        self.of == of
    }

    /// Sets the style in the settings.
    pub fn apply(&self, style: Gauges, settings: &mut Settings) {
        let Some(of) = self.of else {
            settings.gauges = style;
            return;
        };
        let mut shown = settings.shown_gauges.iter_mut();
        // It may have been removed while the window was open.
        if let Some(gauge) = shown.find(|gauge| gauge.reading == of.key()) {
            gauge.style = style;
        }
    }

    pub fn show(
        &mut self,
        ctx: &Context,
        draft: &Settings,
        example: &Example<'_>,
    ) -> Option<Outcome<Gauges>> {
        let title = self.title.clone();
        dialog::show(ctx, Self::id(), &title, SIZE, SMALLEST, |ui| {
            self.contents(ui, draft, example)
        })
    }

    fn contents(
        &mut self,
        ui: &mut Ui,
        draft: &Settings,
        example: &Example<'_>,
    ) -> Option<Outcome<Gauges>> {
        let own = theme::finish(draft.theme, ui.visuals().dark_mode)
            .design
            .gauges;
        // What a gauge has that no style was chosen for.
        let general = match self.of {
            Some(_) => draft.gauges.or(own),
            None => own,
        };
        let general_name = match self.of {
            Some(_) => tf!("{name} (as the others)", name = tr(general.name())),
            None => tf!("{name} (theme default)", name = tr(general.name())),
        };
        let name = |style: Gauges| match style {
            Gauges::Theme => general_name.as_str(),
            style => tr(style.name()),
        };
        let about = about_style(self.chosen.or(general));
        let texts = [name(self.chosen), about, tr("Use this style")];
        let groups = Gauges::groups_for(self.of);
        let mut outcome = gallery::footer(ui, self.chosen, texts);

        let palette = theme::palette(ui);
        let frame = Frame::new()
            .fill(palette.surface)
            .inner_margin(Margin::symmetric(20, 12));
        let mut preview = draft.clone();
        self.apply(self.chosen, &mut preview);
        let shown = preview.gauges(example.devices);
        Panel::top("your gauges")
            .resizable(false)
            .frame(frame)
            .show(ui, |ui| {
                // The same room for every style, so that the cards stay where they are.
                ui.spacing_mut().item_spacing.x = 18.0;
                let least = gauges::NARROW + ui.spacing().item_spacing.x;
                let columns = gauges_in_row(shown.len(), ui.available_width(), Some(least));
                for row in shown.chunks(columns) {
                    ui.columns(columns, |columns| {
                        for (column, (reading, style)) in columns.iter_mut().zip(row) {
                            column.set_min_height(gauges::RINGS);
                            example.gauge(column, (*reading, style.or(own)));
                        }
                    });
                }
            });

        let frame = frame.inner_margin(Margin::symmetric(20, 4));
        CentralPanel::default().frame(frame).show(ui, |ui| {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let least = gauges::NARROW + 2.0 * MARGIN;
                let mut draw = |ui: &mut Ui, style: Gauges, width| {
                    let card = Card {
                        name: name(style),
                        selected: self.chosen == style,
                        in_use: false,
                    };
                    let size = vec2(width, gauges::RINGS + 2.0 * MARGIN);
                    let (place, response) = card.place(ui, size, &mut self.placed);
                    if response.clicked() {
                        self.chosen = style;
                    }
                    let resolved = style.or(general);
                    let fallback = self.of.map_or(
                        matches!(resolved, Gauges::CoreMap | Gauges::Mirror),
                        |reading| resolved.for_reading(reading) != resolved,
                    );
                    if response.double_clicked() && !fallback {
                        outcome = Some(Outcome::Chosen(style));
                    }
                    if !ui.is_rect_visible(response.rect) {
                        return;
                    }
                    let line = Stroke::NONE;
                    let inside = StrokeKind::Inside;
                    ui.painter().rect(place, 0, palette.card, line, inside);
                    let gauge = (self.reading(resolved, example), resolved);
                    let high = vec2(width - 2.0 * MARGIN, gauges::height(resolved));
                    let area = egui::Rect::from_center_size(place.center(), high);
                    ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
                        ui.shrink_clip_rect(place);
                        // Text that can be selected would take the clicks.
                        ui.style_mut().interaction.selectable_labels = false;
                        example.gauge(ui, gauge);
                    });
                    card.finish(ui, &response, FontId::proportional(13.0));
                    if fallback {
                        response.on_hover_text(about_style(resolved));
                    }
                };
                gallery::rows(ui, &[Gauges::Theme], least, &mut draw);
                for (section, styles) in groups {
                    ui.add_space(7.0);
                    ui.heading(tr(section));
                    ui.push_id(section, |ui| gallery::rows(ui, &styles, least, &mut draw));
                }
            });
        });
        outcome
    }

    /// What a card shows: the gauge to choose for, or else one that the style can draw.
    fn reading(&self, style: Gauges, example: &Example<'_>) -> Reading {
        let there = |of: &Reading| example.devices.shown().any(|one| one == of.resource());
        match self.of {
            // A third and a fourth disk have no example of their own.
            Some(of) if !there(&of) => Reading::Whole(Resource::Disk(0)),
            Some(of) => of,
            None if style == Gauges::Mirror => Reading::Whole(Resource::Network),
            None if style == Gauges::Thermometer => {
                Reading::find("cpu_temperature_celsius").unwrap_or(Reading::Whole(Resource::Cpu))
            }
            None if style == Gauges::Turbine => {
                Reading::find("cpu_fan_rpm").unwrap_or(Reading::Whole(Resource::Cpu))
            }
            None => Reading::Whole(Resource::Cpu),
        }
    }
}

fn about_style(style: Gauges) -> &'static str {
    match style {
        Gauges::CoreMap => tr("Only for the CPU. Other gauges have Honeycomb instead."),
        Gauges::Mirror => {
            tr("Only for a network or a disk. Other gauges have History bars instead.")
        }
        _ => tr("Example readings"),
    }
}
