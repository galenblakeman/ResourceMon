//! The window that shows what the computer is built from.

use std::sync::Arc;

use eframe::egui::{
    Align, Button, CentralPanel, CollapsingHeader, Context, Frame, Key, Layout, Panel, RichText,
    ScrollArea, Ui, ViewportBuilder, ViewportId, vec2,
};
use resourcemon_core::{SystemInfo, SystemSample};
use resourcemon_monitor::hardware::{self, Section};

use crate::lang::tr;
use crate::{background::Task, theme, widgets::told_to_close};

#[derive(Default)]
pub struct HardwareWindow {
    sections: Option<Vec<Section>>,
    reading: Task<Vec<Section>>,
    problem: Option<String>,
}

impl HardwareWindow {
    pub fn id() -> ViewportId {
        ViewportId::from_hash_of("hardware")
    }

    /// Shows the window. Returns whether it stays open.
    pub fn show(
        &mut self,
        ctx: &Context,
        info: &Arc<SystemInfo>,
        sample: Option<&SystemSample>,
    ) -> bool {
        match self.reading.take() {
            Some(Ok(sections)) => self.sections = Some(sections),
            Some(Err(problem)) => self.problem = Some(problem),
            None => {}
        }
        // The graphics adapters and volumes come from the readings, so there must be one.
        if self.sections.is_none()
            && self.problem.is_none()
            && !self.reading.running()
            && let Some(sample) = sample
        {
            let (info, sample) = (info.clone(), sample.clone());
            self.reading.start(ctx, move || {
                let hardware = resourcemon_collectors::hardware();
                Ok(hardware::sections(&hardware::answer(
                    &hardware, &info, &sample,
                )))
            });
        }
        let builder = ViewportBuilder::default()
            .with_app_id("ResourceMon")
            .with_title(tr("ResourceMon Hardware Info"))
            .with_inner_size([720.0, 640.0])
            .with_min_inner_size([460.0, 360.0]);
        ctx.show_viewport_immediate(Self::id(), builder, |ui, _| {
            let palette = theme::palette(ui);
            let mut open =
                !ui.input(|input| input.key_pressed(Key::Escape) || told_to_close(input));
            Panel::bottom("close")
                .resizable(false)
                .frame(Frame::new().fill(palette.header).inner_margin(10))
                .show(ui, |ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let button = |text| Button::new(text).min_size(vec2(96.0, 28.0));
                        open &= !ui.add(button(tr("Close"))).clicked();
                        let ready = self.sections.is_some();
                        if ui.add_enabled(ready, button(tr("Refresh"))).clicked() {
                            *self = Self::default();
                        }
                        let copy = ui.add_enabled(ready, button(tr("Copy report")));
                        if let Some(sections) = &self.sections
                            && copy.clicked()
                        {
                            ui.ctx().copy_text(hardware::as_text(sections));
                        }
                    });
                });
            let frame = Frame::new().fill(palette.card).inner_margin(14);
            CentralPanel::default()
                .frame(frame)
                .show(ui, |ui| self.content(ui));
            open
        })
    }

    fn content(&self, ui: &mut Ui) {
        ui.label(RichText::new(tr("Hardware Info")).font(theme::semibold(20.0)));
        ui.add_space(6.0);
        if let Some(problem) = &self.problem {
            ui.label(problem);
        }
        let Some(sections) = &self.sections else {
            ui.label(tr("Reading…"));
            return;
        };
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for section in sections {
                let title = format!("{}: {}", section.title, section.summary);
                let title = RichText::new(title).font(theme::semibold(14.0));
                CollapsingHeader::new(title)
                    .id_salt(section.title)
                    .default_open(true)
                    .show(ui, |ui| {
                        for (name, line) in &section.lines {
                            ui.label(name);
                            if !line.is_empty() {
                                ui.label(RichText::new(line).small().weak());
                            }
                            ui.add_space(4.0);
                        }
                    });
                ui.add_space(4.0);
            }
        });
    }
}
