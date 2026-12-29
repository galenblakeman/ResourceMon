//! Room for a program's own row in the title bar. The window keeps the frame of Windows, with its shadow, corners,
//! edges, snapping and animations; only the top of the contents moves up over the title.
#![allow(unsafe_code)]

use std::{
    ffi::c_void,
    sync::{Arc, Mutex, PoisonError},
};

use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::ScreenToClient,
    UI::{
        HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow, GetSystemMetricsForDpi},
        Input::KeyboardAndMouse::{TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            GWL_EXSTYLE, GWL_STYLE, GetClientRect, GetWindowLongPtrW, GetWindowRect, HTCAPTION,
            HTCLIENT, HTCLOSE, HTMAXBUTTON, HTMINBUTTON, HTTOP, IsZoomed, NCCALCSIZE_PARAMS,
            PostMessageW, SC_CLOSE, SC_MAXIMIZE, SC_MINIMIZE, SC_RESTORE, SM_CXPADDEDBORDER,
            SM_CYSIZEFRAME, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER,
            SetWindowPos, WINDOW_EX_STYLE, WINDOW_STYLE, WM_DPICHANGED, WM_NCCALCSIZE,
            WM_NCDESTROY, WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP,
            WM_NCMOUSELEAVE, WM_NCMOUSEMOVE, WM_NCRBUTTONDOWN, WM_NCRBUTTONUP, WM_SYSCOMMAND,
        },
    },
};

/// Tells this subclass from others of the same window.
const ID: usize = 0x524D;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitleButton {
    Minimize,
    Maximize,
    Close,
}

/// Where the row has what, in pixels of the contents.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TitleRow {
    pub height: i32,
    /// Between these the window can be dragged.
    pub drag: [i32; 2],
    /// The three buttons are at the right end, each this wide.
    pub button: i32,
}

#[derive(Default)]
struct State {
    row: TitleRow,
    hot: Option<TitleButton>,
    pressed: Option<TitleButton>,
    /// Where the last right click was, until the program takes it.
    clicked: Option<[i32; 2]>,
}

struct Shared {
    state: Mutex<State>,
    /// Asks for a new picture, because the program hears nothing of the mouse over the buttons.
    repaint: Box<dyn Fn() + Send + Sync>,
}

impl Shared {
    fn change(&self, change: impl FnOnce(&mut State)) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let before = (state.hot, state.pressed, state.clicked);
        change(&mut state);
        let changed = before != (state.hot, state.pressed, state.clicked);
        drop(state);
        if changed {
            (self.repaint)();
        }
    }
}

pub struct TitleBar {
    window: HWND,
    shared: Arc<Shared>,
}

impl TitleBar {
    /// Call it on the thread of the window. `None` if Windows refuses, and the window then stays as it was.
    pub fn install(window: isize, repaint: impl Fn() + Send + Sync + 'static) -> Option<Self> {
        let window = HWND(window as *mut c_void);
        let shared = Arc::new(Shared {
            state: Mutex::default(),
            repaint: Box::new(repaint),
        });
        let data = Arc::into_raw(shared.clone());
        // SAFETY: `procedure` has the right form. It gets this reference, and gives it back when the window goes.
        if !unsafe { SetWindowSubclass(window, Some(procedure), ID, data as usize) }.as_bool() {
            // SAFETY: nobody else got the reference.
            drop(unsafe { Arc::from_raw(data) });
            return None;
        }
        // The contents just became higher by the title. Its creator asked for the height without it.
        shrink(window);
        Some(Self { window, shared })
    }

    /// How much higher the contents are than what was asked of a window library that counts a title, in pixels.
    pub fn extra(&self) -> i32 {
        title_height(self.window)
    }

    pub fn set_row(&self, row: TitleRow) {
        self.shared.change(|state| state.row = row);
    }

    /// Where a right click was since the last call, in pixels of the contents. It opens no menu of Windows.
    pub fn take_right_click(&self) -> Option<[i32; 2]> {
        let state = self.shared.state.lock();
        state.unwrap_or_else(PoisonError::into_inner).clicked.take()
    }

    /// The button under the mouse, and whether it is held down.
    pub fn hot(&self) -> Option<(TitleButton, bool)> {
        let state = self.shared.state.lock();
        let state = state.unwrap_or_else(PoisonError::into_inner);
        state.hot.map(|hot| (hot, state.pressed == Some(hot)))
    }
}

/// The height of the frame of Windows above the contents of a usual window.
fn title_height(window: HWND) -> i32 {
    let mut frame = RECT::default();
    // SAFETY: these only read the window, whose handle Windows checks, and write to `frame`.
    let done = unsafe {
        let style = WINDOW_STYLE(GetWindowLongPtrW(window, GWL_STYLE) as u32);
        let extended = WINDOW_EX_STYLE(GetWindowLongPtrW(window, GWL_EXSTYLE) as u32);
        AdjustWindowRectExForDpi(&mut frame, style, false, extended, GetDpiForWindow(window))
    };
    done.map_or(0, |()| -frame.top)
}

/// The width of the edge that resizes a window.
fn edge(window: HWND) -> i32 {
    // SAFETY: these take and return plain numbers.
    unsafe {
        let dpi = GetDpiForWindow(window);
        GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    }
}

fn is_maximized(window: HWND) -> bool {
    // SAFETY: Windows checks the handle.
    unsafe { IsZoomed(window) }.as_bool()
}

/// Takes the height of the title from the window, and makes Windows work out its frame again.
fn shrink(window: HWND) {
    let mut place = RECT::default();
    // SAFETY: Windows checks the handle and writes to `place`.
    if is_maximized(window) || unsafe { GetWindowRect(window, &mut place) }.is_err() {
        return;
    }
    let size = [
        place.right - place.left,
        place.bottom - place.top - title_height(window),
    ];
    let flags = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED;
    // SAFETY: Windows checks the handle. A refusal leaves the size as it was.
    let _ = unsafe { SetWindowPos(window, None, 0, 0, size[0], size[1], flags) };
}

fn button(hit: usize) -> Option<TitleButton> {
    match hit as u32 {
        HTMINBUTTON => Some(TitleButton::Minimize),
        HTMAXBUTTON => Some(TitleButton::Maximize),
        HTCLOSE => Some(TitleButton::Close),
        _ => None,
    }
}

/// What a point of the contents is to Windows. `edge` is zero for a maximized window.
fn hit(row: TitleRow, width: i32, edge: i32, x: i32, y: i32) -> u32 {
    let from_right = width - 1 - x;
    if y < 0 || y >= row.height.max(edge) || from_right < 0 {
        HTCLIENT
    } else if y < edge {
        HTTOP
    } else if row.button > 0 && from_right < 3 * row.button {
        [HTCLOSE, HTMAXBUTTON, HTMINBUTTON][(from_right / row.button) as usize]
    } else if y < row.height && (row.drag[0]..row.drag[1]).contains(&x) {
        HTCAPTION
    } else {
        HTCLIENT
    }
}

/// The place of a message about the mouse, in pixels of the contents.
fn place(window: HWND, lparam: LPARAM) -> Option<POINT> {
    let mut point = POINT {
        x: i32::from(lparam.0 as i16),
        y: i32::from((lparam.0 >> 16) as i16),
    };
    // SAFETY: Windows checks the handle and writes to `point`.
    let known = unsafe { ScreenToClient(window, &mut point) }.as_bool();
    known.then_some(point)
}

fn hit_test(shared: &Shared, window: HWND, lparam: LPARAM) -> u32 {
    let mut contents = RECT::default();
    // SAFETY: Windows checks the handle and writes to `contents`.
    let known = unsafe { GetClientRect(window, &mut contents) }.is_ok();
    let Some(point) = place(window, lparam).filter(|_| known) else {
        return HTCLIENT;
    };
    let row = shared
        .state
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .row;
    let edge = if is_maximized(window) {
        0
    } else {
        edge(window)
    };
    hit(row, contents.right, edge, point.x, point.y)
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    data: usize,
) -> LRESULT {
    let data = data as *const Shared;
    // SAFETY: `install` made the pointer from an `Arc`, which lives until `WM_NCDESTROY`, the last message.
    let shared = unsafe { &*data };
    // SAFETY: this passes on what Windows gave.
    let default = || unsafe { DefSubclassProc(window, message, wparam, lparam) };
    match message {
        WM_NCCALCSIZE if wparam.0 != 0 => {
            let sizes = lparam.0 as *mut NCCALCSIZE_PARAMS;
            // SAFETY: with this message and a `wparam` that is not zero, Windows passes such a structure.
            let top = unsafe { (*sizes).rgrc[0].top };
            let result = default();
            // A maximized window is larger than the screen by its edges.
            let hidden = if is_maximized(window) {
                edge(window)
            } else {
                0
            };
            // SAFETY: as above.
            unsafe { (*sizes).rgrc[0].top = top + hidden };
            return result;
        }
        WM_NCHITTEST => {
            let result = default();
            if result.0 == HTCLIENT as isize {
                return LRESULT(hit_test(shared, window, lparam) as isize);
            }
            return result;
        }
        WM_NCMOUSEMOVE => {
            shared.change(|state| state.hot = button(wparam.0));
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE | TME_NONCLIENT,
                hwndTrack: window,
                dwHoverTime: 0,
            };
            // SAFETY: the structure is complete. Without the message, a button only stays lit longer.
            let _ = unsafe { TrackMouseEvent(&mut track) };
        }
        WM_NCMOUSELEAVE => shared.change(|state| (state.hot, state.pressed) = (None, None)),
        // Windows would draw its old buttons.
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if button(wparam.0).is_some() => {
            shared.change(|state| state.pressed = button(wparam.0));
            return LRESULT(0);
        }
        WM_NCLBUTTONUP if button(wparam.0).is_some() => {
            let released = button(wparam.0);
            let mut pressed = None;
            shared.change(|state| pressed = state.pressed.take());
            if let Some(chosen) = pressed.filter(|_| pressed == released) {
                let command = match chosen {
                    TitleButton::Minimize => SC_MINIMIZE,
                    TitleButton::Maximize if is_maximized(window) => SC_RESTORE,
                    TitleButton::Maximize => SC_MAXIMIZE,
                    TitleButton::Close => SC_CLOSE,
                };
                let command = WPARAM(command as usize);
                // SAFETY: Windows checks the handle. The message has no pointers.
                let _ = unsafe { PostMessageW(Some(window), WM_SYSCOMMAND, command, LPARAM(0)) };
            }
            return LRESULT(0);
        }
        // The program has a menu of its own there. That of Windows still opens with Alt+Space.
        WM_NCRBUTTONDOWN if wparam.0 == HTCAPTION as usize => return LRESULT(0),
        WM_NCRBUTTONUP if wparam.0 == HTCAPTION as usize => {
            if let Some(point) = place(window, lparam) {
                shared.change(|state| state.clicked = Some([point.x, point.y]));
            }
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            let result = default();
            // The window library counted the title again.
            shrink(window);
            return result;
        }
        WM_NCDESTROY => {
            let result = default();
            // SAFETY: this is the last message of the window, so the reference of `install` is given back once.
            unsafe {
                let _ = RemoveWindowSubclass(window, Some(procedure), ID);
                drop(Arc::from_raw(data));
            }
            return result;
        }
        _ => {}
    }
    default()
}

#[cfg(test)]
mod tests {
    use windows::{
        Win32::{
            System::LibraryLoader::GetModuleHandleW,
            UI::WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, MSG, PM_REMOVE, PeekMessageW, SendMessageW,
                WS_OVERLAPPEDWINDOW,
            },
        },
        core::w,
    };

    use super::*;

    const ROW: TitleRow = TitleRow {
        height: 40,
        drag: [200, 300],
        button: 46,
    };

    #[test]
    fn the_row_has_buttons_room_to_drag_and_an_edge() {
        let at = |x, y| hit(ROW, 600, 8, x, y);
        assert_eq!(at(599, 20), HTCLOSE);
        assert_eq!(at(553, 20), HTMAXBUTTON);
        assert_eq!(at(462, 20), HTMINBUTTON);
        // Menus and other buttons of the program.
        assert_eq!(at(461, 20), HTCLIENT);
        assert_eq!(at(100, 20), HTCLIENT);
        assert_eq!(at(200, 39), HTCAPTION);
        assert_eq!(at(200, 40), HTCLIENT);
        assert_eq!(at(599, 40), HTCLIENT);
        assert_eq!(at(250, 3), HTTOP);
        // The corner of a maximized window closes it.
        assert_eq!(hit(ROW, 600, 0, 599, 0), HTCLOSE);
        // Before the first picture there is only the edge.
        assert_eq!(hit(TitleRow::default(), 600, 8, 599, 3), HTTOP);
        assert_eq!(hit(TitleRow::default(), 600, 8, 599, 9), HTCLIENT);
    }

    #[test]
    fn a_window_keeps_its_frame_and_gives_its_title() {
        // SAFETY: a hidden window of the class of dialogs. It is destroyed on the same thread below.
        let window = unsafe {
            let module = GetModuleHandleW(None).unwrap();
            let (class, style) = (w!("#32770"), WS_OVERLAPPEDWINDOW);
            CreateWindowExW(
                Default::default(),
                class,
                w!("test"),
                style,
                100,
                100,
                700,
                500,
                None,
                None,
                Some(module.into()),
                None,
            )
        }
        .unwrap();
        let measure = || {
            let (mut outer, mut inner, mut origin) =
                (RECT::default(), RECT::default(), POINT::default());
            // SAFETY: the window exists, and the variables outlive the calls.
            unsafe {
                GetWindowRect(window, &mut outer).unwrap();
                GetClientRect(window, &mut inner).unwrap();
                assert!(
                    windows::Win32::Graphics::Gdi::ClientToScreen(window, &mut origin).as_bool()
                );
            }
            (outer, inner, origin)
        };
        let (_, before, _) = measure();
        let bar = TitleBar::install(window.0 as isize, || {}).unwrap();
        let (outer, inner, origin) = measure();
        // The contents are as large as before, start at the top, and have the edges of Windows at the sides.
        assert_eq!((inner.right, inner.bottom), (before.right, before.bottom));
        assert_eq!(origin.y, outer.top);
        assert!(origin.x > outer.left);
        assert!(bar.extra() > 20);

        bar.set_row(ROW);
        let send = |message, wparam, x: i32, y: i32| {
            let (x, y) = (origin.x + x, origin.y + y);
            let point = LPARAM(((y << 16) | (x & 0xFFFF)) as isize);
            // SAFETY: the window belongs to this thread, and these messages have no pointers.
            unsafe { SendMessageW(window, message, Some(WPARAM(wparam)), Some(point)) }.0
        };
        assert_eq!(send(WM_NCHITTEST, 0, 250, 20), HTCAPTION as isize);
        assert_eq!(send(WM_NCHITTEST, 0, 100, 200), HTCLIENT as isize);
        let close = inner.right - 5;
        assert_eq!(send(WM_NCHITTEST, 0, close, 20), HTCLOSE as isize);

        send(WM_NCMOUSEMOVE, HTCLOSE as usize, close, 20);
        assert_eq!(bar.hot(), Some((TitleButton::Close, false)));
        send(WM_NCLBUTTONDOWN, HTCLOSE as usize, close, 20);
        assert_eq!(bar.hot(), Some((TitleButton::Close, true)));
        send(WM_NCMOUSELEAVE, 0, 0, 0);
        assert_eq!(bar.hot(), None);

        // What the window is asked for when a button is let go. Taking the message keeps it from being done.
        let asked = || {
            let mut message = MSG::default();
            let (kind, take) = (WM_SYSCOMMAND, PM_REMOVE);
            // SAFETY: the window belongs to this thread, and the message outlives the call.
            let found = unsafe { PeekMessageW(&mut message, Some(window), kind, kind, take) };
            found.as_bool().then_some(message.wParam.0 as u32)
        };
        for (button, command) in [
            (HTMINBUTTON, SC_MINIMIZE),
            (HTMAXBUTTON, SC_MAXIMIZE),
            (HTCLOSE, SC_CLOSE),
        ] {
            send(WM_NCLBUTTONDOWN, button as usize, close, 20);
            send(WM_NCLBUTTONUP, button as usize, close, 20);
            assert_eq!(asked(), Some(command));
        }
        send(WM_NCLBUTTONDOWN, HTCLOSE as usize, close, 20);
        send(WM_NCLBUTTONUP, HTMINBUTTON as usize, close, 20);
        assert_eq!(asked(), None, "it was let go over another button");

        send(WM_NCRBUTTONDOWN, HTCAPTION as usize, 250, 20);
        assert_eq!(bar.take_right_click(), None);
        send(WM_NCRBUTTONUP, HTCAPTION as usize, 250, 20);
        assert_eq!(bar.take_right_click(), Some([250, 20]));
        assert_eq!(bar.take_right_click(), None, "only once");

        // SAFETY: the window belongs to this thread.
        unsafe { DestroyWindow(window) }.unwrap();
        assert_eq!(Arc::strong_count(&bar.shared), 1);
    }
}
