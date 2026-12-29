//! The menus in the title bar, as in WinMon. On Windows the frame stays the one of the system, which also decides what a click
//! on this row means. On Linux, if the user wants it, the row does what the title of the desktop would do, and the app's other
//! windows get a row like it with their name.

use eframe::egui::{
    self, Color32, CursorIcon, Id, Label, Pos2, Rect, ResizeDirection, RichText, Role, Sense,
    Stroke, TextureHandle, Ui, Vec2, ViewportBuilder, ViewportCommand, ViewportId, WidgetInfo,
    pos2, vec2,
};

use crate::{lang::tr, theme};

const BUTTON: f32 = 46.0;
const BUTTONS: f32 = 3.0 * BUTTON;
/// The least height with menus in it, as in WinMon.
pub const HEIGHT: f32 = 36.0;
const ICON: f32 = 18.0;
/// The part of a window without a frame that resizes it.
const EDGE: f32 = 5.0;
/// What Windows and most programs use for closing.
const CLOSE: Color32 = Color32::from_rgb(0xC4, 0x2B, 0x1C);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Button {
    Minimize,
    Maximize,
    Close,
}

#[derive(Default)]
pub struct Title {
    icon: Option<TextureHandle>,
    /// Whether the system draws no title.
    shown: bool,
    #[cfg(windows)]
    native: Option<resourcemon_collectors::TitleBar>,
    #[cfg(windows)]
    tried: bool,
}

impl Title {
    pub fn is_shown(&self) -> bool {
        self.shown
    }

    /// As if the system drew no title.
    #[cfg(test)]
    pub fn drawn() -> Self {
        Self {
            shown: true,
            ..Self::default()
        }
    }

    /// Where a right click was that only Windows noticed, since the last call.
    pub fn take_right_click(&self, _ctx: &egui::Context) -> Option<Pos2> {
        #[cfg(windows)]
        if let Some(native) = &self.native {
            let at = native.take_right_click()?;
            return Some(Pos2::from(at.map(|at| at as f32)) / _ctx.pixels_per_point());
        }
        None
    }

    /// Takes over the title of the window, once.
    #[cfg(windows)]
    pub fn install(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if self.tried {
            return;
        }
        self.tried = true;
        let handle = frame.winit_window().and_then(|window| {
            let handle = window.window_handle().ok()?.as_raw();
            match handle {
                RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
                _ => None,
            }
        });
        let repaint = ctx.clone();
        self.native = handle.and_then(|window| {
            resourcemon_collectors::TitleBar::install(window, move || repaint.request_repaint())
        });
        self.shown = self.native.is_some();
    }

    /// Follows the preference on Linux.
    #[cfg(not(windows))]
    pub fn choose(&mut self, ctx: &egui::Context, wanted: bool) {
        ctx.data_mut(|data| data.insert_temp(others(), wanted));
        if self.shown != wanted {
            self.shown = wanted;
            ctx.send_viewport_cmd(ViewportCommand::Decorations(!wanted));
        }
    }

    /// What to take from a height for the window, because `winit` still counts the title of Windows.
    pub fn extra(&self, _ctx: &egui::Context) -> f32 {
        #[cfg(windows)]
        if let Some(native) = &self.native {
            return native.extra() as f32 / _ctx.pixels_per_point();
        }
        0.0
    }

    /// The icon, the name and the version, at the left end.
    pub fn show_name(&mut self, ui: &mut Ui) {
        if !self.shown {
            return;
        }
        self.show_icon(ui, "ResourceMon");
        let version = RichText::new(env!("CARGO_PKG_VERSION"))
            .size(12.0)
            .color(theme::palette(ui).title_weak);
        ui.add(Label::new(version).selectable(false));
        ui.add_space(4.0);
    }

    fn show_icon(&mut self, ui: &mut Ui, name: &str) {
        let icon = self.icon.get_or_insert_with(|| load_icon(ui.ctx()));
        ui.add_space(6.0);
        ui.image((icon.id(), Vec2::splat(ICON)));
        ui.spacing_mut().item_spacing.x = 6.0;
        let name = RichText::new(name).font(theme::semibold(14.0));
        ui.add(Label::new(name).selectable(false).truncate());
    }

    /// Keeps the right end of the row free for the buttons.
    pub fn reserve(&self, ui: &mut Ui) {
        if self.shown {
            ui.add_space(BUTTONS);
        }
    }

    /// Draws the buttons in `row`. `free` is the part between the menus, where the window can be dragged.
    pub fn show(&mut self, ui: &mut Ui, row: Rect, free: [f32; 2]) {
        if !self.shown {
            return;
        }
        let (maximized, focused) = ui.input(|input| {
            let viewport = input.viewport();
            (
                viewport.maximized == Some(true),
                viewport.focused != Some(false),
            )
        });
        // A click beside an open menu must reach the menu, which then closes.
        let free = if egui::Popup::is_any_open(ui.ctx()) {
            [0.0; 2]
        } else {
            free
        };
        #[cfg(windows)]
        let hot = self.native.as_ref().and_then(|native| {
            let pixels = |points: f32| (points * ui.pixels_per_point()).round() as i32;
            native.set_row(resourcemon_collectors::TitleRow {
                height: pixels(row.height()),
                drag: free.map(pixels),
                button: pixels(BUTTON),
            });
            native.hot()
        });
        #[cfg(not(windows))]
        {
            drag(ui, row, free, maximized);
            if !maximized {
                paint_border(ui);
            }
        }
        for (place, button) in [Button::Close, Button::Maximize, Button::Minimize]
            .into_iter()
            .enumerate()
        {
            let right = row.right() - place as f32 * BUTTON;
            let area =
                Rect::from_min_max(pos2(right - BUTTON, row.top()), pos2(right, row.bottom()));
            let name = match button {
                Button::Minimize => tr("Minimize"),
                Button::Maximize if maximized => tr("Restore size"),
                Button::Maximize => tr("Maximize"),
                Button::Close => tr("Close"),
            };
            // On Windows the mouse never gets here, but screen readers do.
            let response = ui.interact(area, Id::unique(("title", place)), Sense::click());
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
            if response.clicked() {
                ui.ctx().send_viewport_cmd(match button {
                    Button::Minimize => ViewportCommand::Minimized(true),
                    Button::Maximize => ViewportCommand::Maximized(!maximized),
                    Button::Close => ViewportCommand::Close,
                });
            }
            #[cfg(windows)]
            let (hovered, held) = {
                use resourcemon_collectors::TitleButton;
                let native = match button {
                    Button::Minimize => TitleButton::Minimize,
                    Button::Maximize => TitleButton::Maximize,
                    Button::Close => TitleButton::Close,
                };
                let hot = hot.filter(|(hot, _)| *hot == native);
                (hot.is_some(), hot.is_some_and(|(_, held)| held))
            };
            #[cfg(not(windows))]
            let (hovered, held) = (response.hovered(), response.is_pointer_button_down_on());
            paint(ui, area, button, maximized, focused, hovered, held);
        }
    }
}

/// Where the context keeps whether the app's other windows have a title of the app too.
fn others() -> Id {
    Id::unique("own titles")
}

/// What the title of the app adds to the height of its other windows. Nothing where the system draws it.
pub fn height(ctx: &egui::Context) -> f32 {
    let own = ctx.data(|data| data.get_temp(others()));
    if own == Some(true) { HEIGHT } else { 0.0 }
}

/// Shows another window of the app, with the same title and border as the first one.
pub fn show_window<T>(
    ctx: &egui::Context,
    id: ViewportId,
    name: &str,
    mut builder: ViewportBuilder,
    mut contents: impl FnMut(&mut Ui) -> T,
) -> T {
    let own = height(ctx) > 0.0;
    builder = builder.with_title(name);
    if cfg!(target_os = "linux") {
        builder = builder.with_decorations(!own);
    }
    ctx.show_viewport_immediate(id, builder, |ui, class| {
        // Inside another window, as in the tests, egui draws a title.
        if own && class != egui::ViewportClass::EmbeddedWindow {
            show_row(ui, name);
        }
        contents(ui)
    })
}

/// The title of another window, above its contents.
fn show_row(ui: &mut Ui, name: &str) {
    let key = Id::unique("title icon");
    let mut title = Title {
        shown: true,
        ..Title::default()
    };
    title.icon = ui.data(|data| data.get_temp(key));
    egui::Panel::top("window title")
        .exact_size(HEIGHT)
        .resizable(false)
        .show_separator_line(false)
        .frame(egui::Frame::new())
        .show(ui, |ui| {
            let row = ui.max_rect();
            theme::palette(ui).paint_title(&ui.painter().with_clip_rect(row), row);
            let end = (row.right() - BUTTONS).max(row.left());
            let left = Rect::from_min_max(row.min, pos2(end, row.bottom()));
            // The row of the first window has this margin.
            let inside = left.with_min_x(row.left() + 4.0);
            let layout = egui::Layout::left_to_right(egui::Align::Center);
            let left_part = egui::UiBuilder::new().max_rect(inside).layout(layout);
            ui.scope_builder(left_part, |ui| title.show_icon(ui, name));
            title.show(ui, row, [left.left(), left.right()]);
        });
    if let Some(icon) = title.icon {
        ui.data_mut(|data| data.insert_temp(key, icon));
    }
}

fn load_icon(ctx: &egui::Context) -> TextureHandle {
    let bytes = include_bytes!("../assets/icon.png");
    let image = image::load_from_memory(bytes).map_or_else(
        |_| egui::ColorImage::filled([1, 1], Color32::TRANSPARENT),
        |image| {
            let small = image.thumbnail(64, 64).to_rgba8();
            let size = [small.width() as usize, small.height() as usize];
            egui::ColorImage::from_rgba_unmultiplied(size, &small)
        },
    );
    ctx.load_texture("icon", image, egui::TextureOptions::LINEAR)
}

fn paint(
    ui: &Ui,
    area: Rect,
    button: Button,
    maximized: bool,
    focused: bool,
    hovered: bool,
    held: bool,
) {
    let palette = theme::palette(ui);
    let painter = ui.painter();
    let mut color = if focused || hovered {
        palette.text
    } else {
        palette.weak
    };
    if hovered && button == Button::Close {
        painter.rect_filled(
            area,
            0,
            if held {
                CLOSE.gamma_multiply(0.8)
            } else {
                CLOSE
            },
        );
        color = Color32::WHITE;
    } else if hovered {
        painter.rect_filled(
            area,
            0,
            palette.text.gamma_multiply(if held { 0.06 } else { 0.1 }),
        );
    }
    let stroke = Stroke::new(1.0, color);
    let sign = Rect::from_center_size(area.center(), Vec2::splat(10.0));
    let line = |from: Pos2, to: Pos2| painter.line_segment([from, to], stroke);
    let square = |rect: Rect| painter.rect_stroke(rect, 1, stroke, egui::StrokeKind::Middle);
    match button {
        Button::Minimize => {
            line(sign.left_center(), sign.right_center());
        }
        Button::Maximize if maximized => {
            let front = Rect::from_min_max(sign.min + vec2(0.0, 2.0), sign.max - vec2(2.0, 0.0));
            square(front);
            // What the other window behind it shows.
            painter.line(
                vec![
                    pos2(sign.left() + 2.0, sign.top()),
                    sign.right_top(),
                    pos2(sign.right(), sign.bottom() - 2.0),
                ],
                stroke,
            );
        }
        Button::Maximize => {
            square(sign);
        }
        Button::Close => {
            line(sign.left_top(), sign.right_bottom());
            line(sign.right_top(), sign.left_bottom());
        }
    }
}

/// The window manager gets the end of a drag that it does, so for egui the button would stay down.
pub fn hand_over(ctx: &egui::Context, command: ViewportCommand) {
    ctx.send_viewport_cmd(command);
    ctx.stop_dragging();
    ctx.input_mut(|input| input.pointer = Default::default());
}

/// The line around the window that the frame of the desktop would draw, over everything in it.
#[cfg(not(windows))]
fn paint_border(ui: &Ui) {
    let layer = egui::LayerId::new(egui::Order::Foreground, Id::unique("window border"));
    let line = Stroke::new(1.0, theme::palette(ui).border);
    let window = ui.ctx().content_rect();
    let painter = ui.ctx().layer_painter(layer);
    painter.rect_stroke(window, 0, line, egui::StrokeKind::Inside);
}

/// What the desktop does with its own title.
#[cfg(any(not(windows), test))]
fn drag(ui: &Ui, row: Rect, free: [f32; 2], maximized: bool) {
    let area = Rect::from_x_y_ranges(free[0]..=free[1].max(free[0]), row.y_range());
    let response = ui.interact(area, Id::unique("title drag"), Sense::click_and_drag());
    if response.double_clicked() {
        ui.ctx()
            .send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    } else if response.drag_started_by(egui::PointerButton::Primary) {
        hand_over(ui.ctx(), ViewportCommand::StartDrag);
    }
    if maximized {
        return;
    }
    let (window, at, pressed) = ui.input(|input| {
        let pointer = &input.pointer;
        (
            input.content_rect(),
            pointer.latest_pos(),
            pointer.primary_pressed(),
        )
    });
    if let Some(direction) = at.and_then(|at| edge(window, at)) {
        ui.ctx().set_cursor_icon(cursor(direction));
        if pressed {
            hand_over(ui.ctx(), ViewportCommand::BeginResize(direction));
        }
    }
}

/// The edge or corner of a window at a point.
#[cfg_attr(windows, allow(dead_code))]
fn edge(window: Rect, at: Pos2) -> Option<ResizeDirection> {
    use ResizeDirection::{East, North, NorthEast, NorthWest, South, SouthEast, SouthWest, West};
    let near = |distance: f32| distance < EDGE;
    let (left, right) = (near(at.x - window.left()), near(window.right() - at.x));
    let (top, bottom) = (near(at.y - window.top()), near(window.bottom() - at.y));
    match (left, right, top, bottom) {
        (true, _, true, _) => Some(NorthWest),
        (_, true, true, _) => Some(NorthEast),
        (true, _, _, true) => Some(SouthWest),
        (_, true, _, true) => Some(SouthEast),
        (true, ..) => Some(West),
        (_, true, ..) => Some(East),
        (_, _, true, _) => Some(North),
        (.., true) => Some(South),
        _ => None,
    }
}

#[cfg_attr(windows, allow(dead_code))]
fn cursor(direction: ResizeDirection) -> CursorIcon {
    match direction {
        ResizeDirection::North => CursorIcon::ResizeNorth,
        ResizeDirection::South => CursorIcon::ResizeSouth,
        ResizeDirection::East => CursorIcon::ResizeEast,
        ResizeDirection::West => CursorIcon::ResizeWest,
        ResizeDirection::NorthEast => CursorIcon::ResizeNorthEast,
        ResizeDirection::SouthEast => CursorIcon::ResizeSouthEast,
        ResizeDirection::NorthWest => CursorIcon::ResizeNorthWest,
        ResizeDirection::SouthWest => CursorIcon::ResizeSouthWest,
    }
}

#[cfg(test)]
mod tests {
    use egui_kittest::{Harness, kittest::Queryable};

    use super::*;

    #[test]
    fn edges_and_corners_resize() {
        let window = Rect::from_min_size(Pos2::ZERO, vec2(600.0, 400.0));
        let at = |x, y| edge(window, pos2(x, y));
        assert_eq!(at(300.0, 200.0), None);
        assert_eq!(at(1.0, 200.0), Some(ResizeDirection::West));
        assert_eq!(at(599.0, 1.0), Some(ResizeDirection::NorthEast));
        assert_eq!(at(300.0, 399.0), Some(ResizeDirection::South));
        for (x, y, expected) in [
            (300.0, 1.0, CursorIcon::ResizeNorth),
            (300.0, 399.0, CursorIcon::ResizeSouth),
            (599.0, 200.0, CursorIcon::ResizeEast),
            (1.0, 200.0, CursorIcon::ResizeWest),
            (599.0, 1.0, CursorIcon::ResizeNorthEast),
            (599.0, 399.0, CursorIcon::ResizeSouthEast),
            (1.0, 1.0, CursorIcon::ResizeNorthWest),
            (1.0, 399.0, CursorIcon::ResizeSouthWest),
        ] {
            assert_eq!(at(x, y).map(cursor), Some(expected), "{x}, {y}");
        }
    }

    #[test]
    fn the_title_can_be_dragged_again_without_a_release() {
        let row = Rect::from_min_size(Pos2::ZERO, vec2(600.0, HEIGHT));
        let mut harness = Harness::builder()
            .with_size(row.size())
            .build_ui(|ui| drag(ui, row, [0.0, 600.0], false));
        let press = |pos| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        };
        for round in 0..3 {
            let from = pos2(200.0, 18.0);
            harness.event(egui::Event::PointerMoved(from));
            harness.event(press(from));
            harness.step();
            harness.event(egui::Event::PointerMoved(from + vec2(30.0, 0.0)));
            let mut sent = Vec::new();
            for _ in 0..3 {
                harness.step();
                let output = &harness.output().viewport_output[&egui::ViewportId::ROOT];
                sent.extend(output.commands.clone());
            }
            let drags = sent
                .iter()
                .filter(|sent| **sent == ViewportCommand::StartDrag);
            assert_eq!(drags.count(), 1, "{round}: {sent:?}");
        }
    }

    #[test]
    fn the_buttons_close_and_minimize_the_window() {
        let title = Title {
            shown: true,
            ..Title::default()
        };
        let mut harness = Harness::builder()
            .with_size([600.0, HEIGHT])
            .build_ui_state(
                |ui, title: &mut Title| {
                    let row = ui.ctx().content_rect();
                    title.show(ui, row, [200.0, 300.0]);
                },
                title,
            );
        for (name, command) in [
            ("Minimize", ViewportCommand::Minimized(true)),
            ("Maximize", ViewportCommand::Maximized(true)),
            ("Close", ViewportCommand::Close),
        ] {
            harness.get_by_label(name).click();
            harness.step();
            let sent = &harness.output().viewport_output[&egui::ViewportId::ROOT].commands;
            assert!(sent.contains(&command), "{name}: {sent:?}");
        }
    }

    #[test]
    fn another_window_has_its_name_and_buttons_above_its_contents() {
        let mut themed = false;
        let mut harness = Harness::builder()
            .with_size([600.0, 400.0])
            .build_ui(move |ui| {
                if std::mem::replace(&mut themed, true) {
                    show_row(ui, "History");
                    ui.label("Contents");
                } else {
                    // They are there from the next frame.
                    theme::install_fonts(ui.ctx());
                }
            });
        harness.get_by_label("History");
        assert!(harness.get_by_label("Contents").rect().top() >= HEIGHT);
        harness.get_by_label("Close").click();
        harness.step();
        let sent = &harness.output().viewport_output[&ViewportId::ROOT].commands;
        assert!(sent.contains(&ViewportCommand::Close), "{sent:?}");
    }

    #[test]
    fn other_windows_follow_the_preference() {
        let ctx = egui::Context::default();
        assert_eq!(height(&ctx), 0.0);
        for (own, expected) in [(true, HEIGHT), (false, 0.0)] {
            ctx.data_mut(|data| data.insert_temp(others(), own));
            assert_eq!(height(&ctx), expected);
        }
    }
}
