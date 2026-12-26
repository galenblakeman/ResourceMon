//! The window that shows what the computer is built from.

use std::{sync::Arc, time::SystemTime};

use eframe::egui::{
    Align, CentralPanel, Context, FontId, Frame, Key, Layout, Margin, Panel, Response, RichText,
    Role, ScrollArea, Sense, Stroke, StrokeKind, Ui, ViewportId, WidgetInfo, pos2,
    text::{LayoutJob, TextFormat, TextWrapping},
    vec2,
};
use resourcemon_core::{SystemInfo, SystemSample};
use resourcemon_monitor::{
    format,
    hardware::{self, Section},
};

use crate::{
    background::Task,
    dialog, pictures, theme,
    widgets::{chevron, drawn_button, told_to_close},
};
use crate::{lang::tr, tf};

#[derive(Default)]
pub struct HardwareWindow {
    sections: Option<Vec<Section>>,
    /// Which of them are open.
    pub open: Vec<bool>,
    read: Option<SystemTime>,
    reading: Task<Vec<Section>>,
    problem: Option<String>,
    copied: bool,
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
            Some(Ok(sections)) => {
                self.open = (0..sections.len()).map(|index| index == 0).collect();
                self.sections = Some(sections);
                self.read = Some(SystemTime::now());
            }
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
        let title = tr("ResourceMon Hardware Info");
        dialog::show(
            ctx,
            Self::id(),
            title,
            [720.0, 640.0],
            [460.0, 360.0],
            |ui| {
                let palette = theme::palette(ui);
                let mut open =
                    !ui.input(|input| input.key_pressed(Key::Escape) || told_to_close(input));
                let below = Margin::symmetric(24, 12);
                Panel::bottom("close")
                    .resizable(false)
                    .frame(Frame::new().fill(palette.surface).inner_margin(below))
                    .show(ui, |ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            open &=
                                !drawn_button(ui, true, tr("Close"), pictures::cancel).clicked();
                            let copy = if self.copied {
                                tr("Copied")
                            } else {
                                tr("Copy")
                            };
                            let copy =
                                drawn_button(ui, self.sections.is_some(), copy, pictures::copy);
                            if let Some(sections) = &self.sections
                                && copy.clicked()
                            {
                                ui.ctx().copy_text(hardware::as_text(sections));
                                self.copied = true;
                            }
                            let ready = self.sections.is_some() || self.problem.is_some();
                            if drawn_button(ui, ready, tr("Refresh"), pictures::refresh).clicked() {
                                *self = Self::default();
                            }
                        });
                    });
                let frame = Frame::new()
                    .fill(palette.surface)
                    .inner_margin(Margin::symmetric(24, 12));
                CentralPanel::default()
                    .frame(frame)
                    .show(ui, |ui| self.content(ui));
                open
            },
        )
    }

    fn content(&mut self, ui: &mut Ui) {
        ui.label(RichText::new(tr("Hardware Info")).font(theme::semibold(22.0)));
        if let Some(read) = self.read {
            let time = format::date_and_time(read);
            ui.label(RichText::new(tf!("Captured: {time}", time)).weak());
        }
        ui.add_space(10.0);
        if let Some(problem) = &self.problem {
            ui.label(problem);
        }
        let Some(sections) = &self.sections else {
            if self.problem.is_none() {
                ui.label(tr("Reading…"));
            }
            return;
        };
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (section, open) in sections.iter().zip(&mut self.open) {
                if header(ui, section, *open).clicked() {
                    *open = !*open;
                }
                if !*open {
                    continue;
                }
                let inside = Margin {
                    left: 34,
                    right: 12,
                    top: 0,
                    bottom: 14,
                };
                Frame::new().inner_margin(inside).show(ui, |ui| {
                    if section.lines.is_empty() {
                        ui.label(&section.summary);
                    }
                    for (index, (name, line)) in section.lines.iter().enumerate() {
                        if index > 0 {
                            ui.add_space(8.0);
                        }
                        ui.label(RichText::new(name).font(theme::semibold(14.0)));
                        if !line.is_empty() {
                            ui.add_space(3.0);
                            ui.label(line);
                        }
                    }
                });
            }
        });
    }
}

/// The name of a section below a line, with what it says in short while it is closed.
fn header(ui: &mut Ui, section: &Section, open: bool) -> Response {
    const BEFORE: f32 = 34.0;
    let palette = theme::palette(ui);
    let width = ui.available_width();
    let room = (width - BEFORE - 8.0).max(40.0);
    let part = if open { room } else { room / 2.0 - 6.0 };
    let painter = ui.painter();
    let title = painter.layout(
        section.title.into(),
        theme::semibold(14.0),
        palette.text,
        part,
    );
    let size = vec2(width, title.size().y + 25.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, section.title));
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_expanded(open);
        node.set_description(&*section.summary);
    });
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(rect, 0, palette.hover);
    }
    painter.hline(rect.x_range(), rect.top(), Stroke::new(1.0, palette.border));
    if response.has_focus() {
        let line = Stroke::new(1.0, palette.accent);
        painter.rect_stroke(rect, 0, line, StrokeKind::Inside);
    }
    let turned = if open { 0.0 } else { 1.0 };
    let middle = pos2(rect.left() + 15.0, rect.center().y);
    chevron(painter, middle, palette.text, turned);
    let at = pos2(rect.left() + BEFORE, rect.center().y - title.size().y / 2.0);
    painter.galley(at, title, palette.text);
    if open {
        return response;
    }
    let look = TextFormat::simple(FontId::proportional(12.0), palette.weak);
    let mut summary = LayoutJob::single_section(section.summary.clone(), look);
    summary.wrap = TextWrapping::truncate_at_width(part);
    let summary = painter.layout_job(summary);
    let at = pos2(
        rect.right() - 8.0 - summary.size().x,
        rect.center().y - summary.size().y / 2.0,
    );
    let shortened = summary.elided;
    painter.galley(at, summary, palette.weak);
    if shortened {
        response.on_hover_text(&section.summary)
    } else {
        response
    }
}
