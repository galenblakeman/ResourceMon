//! The window with the guide. Its text is a file that people can also read without the app.

use eframe::egui::{
    CentralPanel, CollapsingHeader, Context, Frame, Key, RichText, ScrollArea, Ui, ViewportBuilder,
    ViewportId,
};

use crate::lang::tr;
use crate::{theme, widgets::told_to_close};

const TEXT: &str = include_str!("../../../docs/guide.md");

pub fn id() -> ViewportId {
    ViewportId::from_hash_of("guide")
}

/// Shows the window. Returns whether it stays open.
pub fn show(ctx: &Context) -> bool {
    let builder = ViewportBuilder::default()
        .with_app_id("ResourceMon")
        .with_title(tr("ResourceMon Guide"))
        .with_inner_size([620.0, 640.0])
        .with_min_inner_size([360.0, 300.0]);
    ctx.show_viewport_immediate(id(), builder, |ui, _| {
        let frame = Frame::new().fill(theme::palette(ui).card).inner_margin(14);
        CentralPanel::default().frame(frame).show(ui, |ui| {
            ui.label(RichText::new(tr("Guide")).font(theme::semibold(20.0)));
            ui.add_space(6.0);
            ScrollArea::vertical().auto_shrink(false).show(ui, content);
        });
        !ui.input(|input| input.key_pressed(Key::Escape) || told_to_close(input))
    })
}

fn content(ui: &mut Ui) {
    for (index, (title, paragraphs)) in sections(TEXT).into_iter().enumerate() {
        CollapsingHeader::new(RichText::new(&title).font(theme::semibold(14.0)))
            .default_open(index == 0)
            .show(ui, |ui| {
                for paragraph in paragraphs {
                    match paragraph.strip_prefix("- ") {
                        Some(point) => ui.label(format!("  •  {point}")),
                        None => ui.label(paragraph),
                    };
                    ui.add_space(4.0);
                }
            });
        ui.add_space(4.0);
    }
}

/// The titles and paragraphs of the file. It uses no other marks than "## ", "- " and those around commands.
fn sections(text: &str) -> Vec<(String, Vec<String>)> {
    let mut sections: Vec<(String, Vec<String>)> = Vec::new();
    let mut goes_on = false;
    for line in text.lines().map(str::trim) {
        if let Some(title) = line.strip_prefix("## ") {
            sections.push((title.to_owned(), Vec::new()));
        } else if let Some((_, paragraphs)) = sections.last_mut() {
            let line = line.replace('`', "");
            match paragraphs.last_mut() {
                Some(last) if goes_on && !line.is_empty() && !line.starts_with("- ") => {
                    *last += " ";
                    *last += &line;
                }
                _ if line.is_empty() => {}
                _ => paragraphs.push(line.clone()),
            }
            goes_on = !line.is_empty();
        }
    }
    sections
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraphs_and_points_are_told_apart() {
        let text = "# Title\n\nLeft out.\n\n## One\n\nA `b`\nc.\n\n- d\n  e\n- f\n\n## Two\n";
        let one = ["A b c.", "- d e", "- f"].map(String::from).to_vec();
        assert_eq!(
            sections(text),
            [("One".into(), one), ("Two".into(), vec![])]
        );
        assert_eq!(sections(&text.replace('\n', "\r\n")).len(), 2);
    }

    #[test]
    fn the_guide_has_no_marks_that_would_show() {
        let sections = sections(TEXT);
        assert!(sections.len() > 5);
        for (title, paragraphs) in sections {
            assert!(!paragraphs.is_empty(), "{title}");
            for text in paragraphs {
                assert!(!text.contains(['*', '#', '[', '|']), "{text}");
            }
        }
    }
}
