//! Shows the marks that models write: headings, lists, tables, code and bold text. Links are only text, because an
//! answer can be influenced by what was read.

use eframe::egui::{
    Color32, FontId, Frame, Grid, RichText, Ui,
    text::{LayoutJob, TextFormat},
};

use crate::{theme, widgets::row_lines};

pub fn show(ui: &mut Ui, text: &str) {
    let mut lines = text.lines().peekable();
    let mut index = 0;
    while let Some(line) = lines.next() {
        index += 1;
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            let mut code = Vec::new();
            for line in lines
                .by_ref()
                .take_while(|line| !line.trim().starts_with("```"))
            {
                code.push(line);
            }
            Frame::new()
                .fill(theme::palette(ui).background)
                .inner_margin(6)
                .show(ui, |ui| {
                    ui.label(RichText::new(code.join("\n")).monospace())
                });
        } else if trimmed.starts_with('|') {
            let mut rows = vec![trimmed];
            while let Some(row) = lines.next_if(|line| line.trim().starts_with('|')) {
                rows.push(row.trim());
            }
            table(ui, index, &rows);
        } else if trimmed.is_empty() {
            ui.add_space(4.0);
        } else if let Some(title) = heading(trimmed) {
            ui.label(RichText::new(title.replace("**", "")).font(theme::semibold(14.0)));
        } else if let Some(point) = point(trimmed) {
            let depth = (line.len() - line.trim_start().len()).min(8) as f32;
            ui.horizontal_top(|ui| {
                ui.add_space(4.0 + depth * 5.0);
                ui.label("•");
                ui.vertical(|ui| inline(ui, point));
            });
        } else if let Some((number, item)) = numbered(trimmed) {
            let depth = (line.len() - line.trim_start().len()).min(8) as f32;
            ui.horizontal_top(|ui| {
                let font = eframe::egui::TextStyle::Body.resolve(ui.style());
                let color = ui.visuals().text_color();
                let number = ui.painter().layout_no_wrap(number.into(), font, color);
                // Up to two digits end in the same place, so the text of all begins in the same place too.
                let before = (20.0 - number.size().x).max(0.0);
                ui.add_space(depth * 5.0 + before);
                ui.label(number);
                ui.vertical(|ui| inline(ui, item));
            });
        } else {
            inline(ui, trimmed);
        }
    }
}

fn heading(line: &str) -> Option<&str> {
    let title = line.trim_start_matches('#');
    let marks = line.len() - title.len();
    (1..=6).contains(&marks).then(|| title.strip_prefix(' '))?
}

fn point(line: &str) -> Option<&str> {
    ["- ", "* ", "• "]
        .iter()
        .find_map(|mark| line.strip_prefix(mark))
}

/// The number of a point with its mark, and the rest.
fn numbered(line: &str) -> Option<(&str, &str)> {
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let (number, rest) = line.split_at(digits);
    let has_mark = rest.starts_with(". ") || rest.starts_with(") ");
    ((1..=3).contains(&number.len()) && has_mark)
        .then(|| (&line[..=digits], line[digits + 2..].trim_start()))
}

fn table(ui: &mut Ui, index: usize, rows: &[&str]) {
    let is_line = |row: &&&str| !row.chars().all(|letter| "|-: ".contains(letter));
    let mut lines = Vec::new();
    let table = Grid::new(("table", index)).show(ui, |ui| {
        for (number, row) in rows.iter().filter(is_line).enumerate() {
            for cell in row.trim_matches('|').split('|') {
                if number == 0 {
                    ui.strong(cell.trim().replace("**", ""));
                } else {
                    inline(ui, cell.trim());
                }
            }
            lines.push(ui.min_rect().bottom());
            ui.end_row();
        }
    });
    let area = table.response.rect.expand(2.0).intersect(ui.clip_rect());
    row_lines(ui, area, &lines);
}

fn inline(ui: &mut Ui, text: &str) {
    let size = ui.text_style_height(&eframe::egui::TextStyle::Body) * 0.8;
    let color = ui.visuals().text_color();
    let format = |font: FontId, background: Color32| TextFormat {
        font_id: font,
        color,
        background,
        ..Default::default()
    };
    let mut job = LayoutJob::default();
    for (piece, style) in pieces(text) {
        let format = match style {
            Style::Plain => format(FontId::proportional(size), Color32::TRANSPARENT),
            Style::Bold => format(theme::semibold(size), Color32::TRANSPARENT),
            Style::Code => format(FontId::monospace(size), theme::palette(ui).background),
        };
        job.append(piece, 0.0, format);
    }
    ui.label(job);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Style {
    Plain,
    Bold,
    Code,
}

/// Marks without a partner are text, as they are while an answer is still coming.
fn pieces(mut text: &str) -> Vec<(&str, Style)> {
    let mut found = Vec::new();
    while let Some(start) = text.find(['*', '`']) {
        let (mark, style) = if text[start..].starts_with("**") {
            ("**", Style::Bold)
        } else if text[start..].starts_with('`') {
            ("`", Style::Code)
        } else {
            ("", Style::Plain)
        };
        let inside = &text[start + mark.len()..];
        match inside.find(mark).filter(|end| !mark.is_empty() && *end > 0) {
            Some(end) => {
                found.push((&text[..start], Style::Plain));
                found.push((&inside[..end], style));
                text = &inside[end + mark.len()..];
            }
            None => {
                let next = start + mark.len().max(1);
                found.push((&text[..next], Style::Plain));
                text = &text[next..];
            }
        }
    }
    found.push((text, Style::Plain));
    found.retain(|(text, _)| !text.is_empty());
    found
}

#[cfg(test)]
mod tests {
    use egui_kittest::{Harness, kittest::Queryable};

    use super::*;

    #[test]
    fn each_kind_of_block_is_drawn_without_its_marks() {
        const ANSWER: &str = "\
## The **cause**
First words

- near
    - far
12. twelfth
| Name | Load |
|---|---:|
| alpha | **90%** |
```rust
# not a heading
- not a point
```
After it
```
still coming";
        let harness = Harness::new_ui(|ui| {
            if ui.ctx().cumulative_pass_nr() == 0 {
                theme::install_fonts(ui.ctx());
                return;
            }
            show(ui, ANSWER);
        });
        for text in [
            "The cause",
            "First words",
            "twelfth",
            "Name",
            "Load",
            "alpha",
            "90%",
            "# not a heading\n- not a point",
            "After it",
            "still coming",
        ] {
            harness.get_by_label(text);
        }
        assert!(harness.query_by_label_contains("---").is_none());
        assert!(harness.query_by_label_contains("```").is_none());
        let left = |text| harness.get_by_label(text).rect().left();
        assert!(left("First words") < left("near"));
        assert!(left("near") < left("far"));
    }

    #[test]
    fn marks_are_found_and_lone_ones_stay() {
        use Style::{Bold, Code, Plain};
        assert_eq!(
            pieces("At **90%** for `x.exe`, 2 * 3"),
            [
                ("At ", Plain),
                ("90%", Bold),
                (" for ", Plain),
                ("x.exe", Code),
                (", 2 *", Plain),
                (" 3", Plain)
            ]
        );
        let joined = |text| {
            pieces(text)
                .iter()
                .map(|(text, _)| *text)
                .collect::<String>()
        };
        for text in ["**half", "a ` b", "****", "``", "", "é**ü**"] {
            assert!(!joined(text).contains('\0'));
        }
        assert_eq!(joined("**half"), "**half");
        assert_eq!((heading("## Two"), heading("#no")), (Some("Two"), None));
        assert_eq!(point("- one"), Some("one"));
        assert_eq!(numbered("12. twelve"), Some(("12.", "twelve")));
        assert_eq!(numbered("3) é"), Some(("3)", "é")));
        for text in ["1.5 GB", "2026. A year", ". no", "7", ""] {
            assert_eq!(numbered(text), None, "{text}");
        }
    }
}
