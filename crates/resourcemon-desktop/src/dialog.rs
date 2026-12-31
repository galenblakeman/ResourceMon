//! Opens the app's other windows in the middle of it.

use eframe::egui::{
    Context, Frame, Grid, Id, Label, Margin, Modal, Rect, RichText, ScrollArea, Ui, Vec2,
    ViewportBuilder, ViewportCommand, ViewportId, pos2, vec2,
};

use crate::{
    lang::tr,
    pictures, theme, title as title_bar,
    widgets::{default_button, drawn_button},
};

/// Where the app is. In pixels, as points differ between screens.
#[derive(Clone, Copy)]
struct Place {
    /// `None` while it is minimized or hidden.
    app: Option<Rect>,
    screen: Rect,
    /// What the title and the borders add to a window.
    frame: Vec2,
    scale: f32,
    /// Whether it stays above others, so that its windows must too.
    on_top: bool,
}

impl Place {
    /// The size that a window of so many points gets, and where its corner goes.
    fn window(&self, size: Vec2) -> (Vec2, Vec2) {
        let size = (size * self.scale + self.frame).min(self.screen.size());
        let middle = self.app.unwrap_or(self.screen).center();
        let corner = middle - size / 2.0;
        let corner = corner.clamp(self.screen.min, self.screen.max - size);
        ((size - self.frame) / self.scale, corner.to_vec2())
    }
}

/// A window that opens, with the size it wants and how often its place may still be corrected.
#[derive(Clone, Copy)]
struct Opening {
    place: Place,
    size: Vec2,
    tries: u8,
}

/// Brings a window of the app to the front, if it is open.
pub fn raise(ctx: &Context, id: ViewportId) {
    // A minimized window does not take the focus.
    for command in [ViewportCommand::Minimized(false), ViewportCommand::Focus] {
        ctx.send_viewport_cmd_to(id, command);
    }
}

/// Looks where the app is, for windows that open in this frame.
pub fn follow(ctx: &Context, frame: &eframe::Frame, shown: bool, on_top: bool) {
    let monitor = frame
        .winit_window()
        .and_then(|window| window.current_monitor());
    let Some(monitor) = monitor else { return };
    let (corner, size) = (monitor.position(), monitor.size());
    let corner = pos2(corner.x as f32, corner.y as f32);
    let screen = Rect::from_min_size(corner, vec2(size.width as f32, size.height as f32));
    #[cfg(windows)]
    let screen = {
        let corner = [monitor.position().x, monitor.position().y];
        let edges = resourcemon_collectors::work_area(corner);
        edges.map_or(screen, |edges| {
            let [left, top, right, bottom] = edges.map(|edge| edge as f32);
            Rect::from_min_max(pos2(left, top), pos2(right, bottom))
        })
    };
    let place = ctx.input(|input| {
        let (app, scale) = (input.viewport(), input.pixels_per_point());
        let frame = app.outer_rect.zip(app.inner_rect);
        let frame = frame.map_or(Vec2::ZERO, |(outer, inner)| outer.size() - inner.size());
        let visible = shown && app.minimized != Some(true);
        Place {
            app: app.outer_rect.filter(|_| visible).map(|rect| rect * scale),
            screen,
            frame: frame * scale,
            scale,
            on_top,
        }
    });
    ctx.data_mut(|data| data.insert_temp(Id::NULL, place));
}

/// A question or a note inside the window, in the color of the app's other windows.
pub fn modal(ctx: &Context, id: Id) -> Modal {
    let style = ctx.global_style();
    let palette = theme::palette_of(ctx, style.visuals.dark_mode);
    let frame = Frame::popup(&style)
        .fill(palette.surface)
        .inner_margin(Margin::symmetric(16, 10));
    Modal::new(id).frame(frame)
}

/// A line for each name with its value.
pub fn as_text<N: AsRef<str>>(rows: &[(N, String)]) -> String {
    let lines = rows.iter();
    let lines = lines.map(|(name, value)| format!("{}: {value}\n", name.as_ref()));
    lines.collect()
}

/// Fills a dialog with names and their values, and a button that copies what `copied` gives. Returns whether to close it.
pub fn properties<N: AsRef<str>>(
    ui: &mut Ui,
    title: &str,
    rows: &[(N, String)],
    copied: impl FnOnce() -> String,
) -> bool {
    ui.label(RichText::new(title).font(theme::semibold(18.0)));
    ui.add_space(8.0);
    // Command lines can be very long.
    ScrollArea::vertical().max_height(480.0).show(ui, |ui| {
        let grid = Grid::new("properties").num_columns(2).spacing([18.0, 5.0]);
        grid.show(ui, |ui| {
            for (name, value) in rows {
                ui.label(RichText::new(name.as_ref()).weak());
                ui.add(Label::new(value).wrap());
                ui.end_row();
            }
        });
    });
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        if drawn_button(ui, true, tr("Copy"), pictures::copy).clicked() {
            ui.ctx().copy_text(copied());
        }
        default_button(ui, tr("Close")).clicked()
    })
    .inner
}

fn place(ctx: &Context) -> Option<Place> {
    ctx.data(|data| data.get_temp(Id::NULL))
}

/// Whether the main window stays above others, so that its windows must too.
pub fn is_on_top(ctx: &Context) -> bool {
    place(ctx).is_some_and(|place| place.on_top)
}

/// Shows a window with this size in points and the smallest one. It is placed only when it opens.
pub fn show<T>(
    ctx: &Context,
    id: ViewportId,
    title: &str,
    size: [f32; 2],
    smallest: [f32; 2],
    mut contents: impl FnMut(&mut Ui) -> T,
) -> T {
    let above = title_bar::height(ctx);
    let [size, smallest] = [size, smallest].map(|[width, height]| [width, height + above]);
    let mut builder = ViewportBuilder::default()
        .with_app_id("ResourceMon")
        .with_min_inner_size(smallest);
    let place = place(ctx);
    if is_on_top(ctx) {
        builder = builder.with_always_on_top();
    }
    let key = Id::unique(("opening", id));
    if !ctx.input(|input| input.raw.viewports.contains_key(&id)) {
        builder = builder.with_inner_size(size);
        if let Some(place) = place {
            let opening = Opening {
                place,
                size: size.into(),
                tries: 3,
            };
            ctx.data_mut(|data| data.insert_temp(key, Some(opening)));
            let (size, corner) = place.window(opening.size);
            builder = builder
                .with_inner_size(size)
                .with_position((corner / place.scale).to_pos2());
        }
    }
    title_bar::show_window(ctx, id, title, builder, |ui| {
        let result = contents(ui);
        settle(ui.ctx(), key);
        result
    })
}

/// The first place was a guess: the window's own title, borders and scaling are known only once it is there. This
/// corrects it in the first frames, before the user can move the window.
fn settle(ctx: &Context, key: Id) {
    let Some(opening) = ctx.data(|data| data.get_temp::<Option<Opening>>(key).flatten()) else {
        return;
    };
    let scale = ctx.pixels_per_point();
    let now = ctx.input(|input| input.viewport().outer_rect.zip(input.viewport().inner_rect));
    let command = now.and_then(|(outer, inner)| {
        let place = Place {
            frame: (outer.size() - inner.size()) * scale,
            scale,
            ..opening.place
        };
        let (size, corner) = place.window(opening.size);
        if (inner.size() - size).abs().max_elem() * scale > 2.0 {
            return Some(ViewportCommand::InnerSize(size));
        }
        let off = (outer.min.to_vec2() * scale - corner).abs().max_elem() > 2.0;
        off.then(|| ViewportCommand::OuterPosition((corner / scale).to_pos2()))
    });
    let next = command.filter(|_| opening.tries > 0).map(|command| {
        ctx.send_viewport_cmd(command);
        ctx.request_repaint();
        Opening {
            tries: opening.tries - 1,
            ..opening
        }
    });
    ctx.data_mut(|data| data.insert_temp(key, next));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_opens_over_the_app_and_stays_on_its_screen() {
        // Left of the main screen, with larger points and borders.
        let screen = Rect::from_min_max(pos2(-2_000.0, 0.0), pos2(0.0, 1_000.0));
        let place = |app| Place {
            app,
            screen,
            frame: vec2(20.0, 40.0),
            scale: 2.0,
            on_top: false,
        };
        let app = |x, y, width, height| Some(Rect::from_min_size(pos2(x, y), vec2(width, height)));
        let window = |app| place(app).window(vec2(190.0, 80.0));
        let size = vec2(190.0, 80.0);
        for (app, corner) in [
            (app(-1_500.0, 300.0, 800.0, 400.0), vec2(-1_300.0, 400.0)),
            // Smaller than the window, and partly outside.
            (app(-100.0, -20.0, 300.0, 50.0), vec2(-400.0, 0.0)),
            (app(-2_100.0, 950.0, 300.0, 100.0), vec2(-2_000.0, 800.0)),
            // Hidden.
            (None, vec2(-1_200.0, 400.0)),
        ] {
            assert_eq!(window(app), (size, corner), "{app:?}");
        }
        // Larger than the screen.
        let (size, corner) = place(None).window(vec2(3_000.0, 90.0));
        assert_eq!((size, corner), (vec2(990.0, 90.0), vec2(-2_000.0, 390.0)));
    }
}
