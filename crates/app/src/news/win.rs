//! Windows: a notification is shown for an icon beside the clock. The
//! icon stays until the user is back in the window, and with it the
//! notification. A thread of its own hears of the clicks on them.

use super::{News, Opened};
use std::os::windows::ffi::OsStrExt;
use std::sync::{Mutex, MutexGuard, PoisonError};
use windows_sys::core::w;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    ExtractIconExW, Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_LARGE_ICON, NIIF_USER, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow, DispatchMessageW, GetMessageW, PostMessageW, PostQuitMessage, RegisterClassW, HICON,
    HWND_MESSAGE, MSG, WM_APP, WM_CLOSE, WM_DESTROY, WM_LBUTTONUP, WM_USER, WNDCLASSW,
};

/// What the icon sends its window when the mouse does something with it.
const TOUCHED: u32 = WM_APP + 1;
/// `NIN_BALLOONUSERCLICK`: a click on the notification.
const CLICKED: u32 = WM_USER + 5;
/// The number of the icon in its window.
const ICON: u32 = 1;

/// The notification that is shown.
struct Shown {
    /// The window that hears of the clicks.
    window: isize,
    opened: Opened,
}

struct State {
    shown: Option<Shown>,
    /// Counts what was taken away: a thread that comes late shows nothing.
    turn: u64,
}

static STATE: Mutex<State> = Mutex::new(State { shown: None, turn: 0 });

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Copies what fits of `text` into a field that ends with a zero.
fn fill(field: &mut [u16], text: &str) {
    let room = field.len() - 1;
    let mut used = 0;

    for c in text.chars() {
        let mut units = [0; 2];
        let units = c.encode_utf16(&mut units);

        if used + units.len() > room {
            break;
        }

        field[used..used + units.len()].copy_from_slice(units);
        used += units.len();
    }
}

/// The icon beside the clock that belongs to `window`.
fn icon_of(window: HWND) -> NOTIFYICONDATAW {
    // SAFETY: numbers, null pointers and empty texts are valid here.
    let empty: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: window, uID: ICON, ..empty }
}

/// The icons of the program, large and small; null without one.
fn own_icons() -> (HICON, HICON) {
    let program = std::env::current_exe().unwrap_or_default();
    let program: Vec<u16> = program.as_os_str().encode_wide().chain([0]).collect();
    let (mut large, mut small) = (std::ptr::null_mut(), std::ptr::null_mut());
    // SAFETY: the path ends with a zero, and both places hold one icon.
    unsafe { ExtractIconExW(program.as_ptr(), 0, &mut large, &mut small, 1) };
    (large, small)
}

/// What happens to the icon and its window.
unsafe extern "system" fn hear(window: HWND, message: u32, first: WPARAM, second: LPARAM) -> LRESULT {
    match message {
        TOUCHED if matches!(second as u32, CLICKED | WM_LBUTTONUP) => {
            let opened = state().shown.as_ref().map(|shown| shown.opened.clone());

            if let Some(opened) = opened {
                opened();
            }

            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(window, message, first, second),
    }
}

/// A window that is never seen, only sent messages.
fn hidden_window() -> HWND {
    // SAFETY: the texts are constants, `hear` has the type asked for, and
    // registering the class a second time only fails.
    unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        let class = WNDCLASSW { lpfnWndProc: Some(hear), hInstance: module, lpszClassName: w!("AideNotification"), ..std::mem::zeroed() };
        RegisterClassW(&class);
        let nothing = std::ptr::null_mut();
        CreateWindowExW(0, w!("AideNotification"), w!(""), 0, 0, 0, 0, 0, HWND_MESSAGE, nothing, module, std::ptr::null())
    }
}

fn add_icon(window: HWND, news: &News, (large, small): (HICON, HICON)) -> bool {
    let mut icon = icon_of(window);
    icon.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_INFO;
    icon.dwInfoFlags = NIIF_USER | NIIF_LARGE_ICON;
    (icon.uCallbackMessage, icon.hIcon, icon.hBalloonIcon) = (TOUCHED, small, large);
    fill(&mut icon.szTip, &format!("AIDE: {}", news.title));
    fill(&mut icon.szInfoTitle, &news.title);
    // Without a text there is no notification.
    fill(&mut icon.szInfo, if news.text.is_empty() { " " } else { &news.text });
    // SAFETY: the structure is complete and outlives the call.
    unsafe { Shell_NotifyIconW(NIM_ADD, &icon) != 0 }
}

/// Makes `window` the one of the notification of this `turn`; false when
/// that was taken away already.
fn claim(window: HWND, opened: Opened, turn: u64) -> bool {
    let mut state = state();

    if state.turn == turn {
        state.shown = Some(Shown { window: window as isize, opened });
    }

    state.turn == turn
}

/// Shows the notification and hears of clicks until it is taken away.
fn run(news: &News, opened: Opened, turn: u64) {
    let window = hidden_window();
    let icons = own_icons();
    let stays = claim(window, opened, turn) && add_icon(window, news, icons) && state().turn == turn;

    // SAFETY: the window and the icons were made by this thread, and the
    // message is written before it is read.
    unsafe {
        if !stays {
            Shell_NotifyIconW(NIM_DELETE, &icon_of(window));
            DestroyWindow(window);
        }

        let mut message: MSG = std::mem::zeroed();

        while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
            DispatchMessageW(&message);
        }

        DestroyIcon(icons.0);
        DestroyIcon(icons.1);
    }
}

/// Shows `news` in place of what was shown before.
pub(crate) fn show(news: &News, opened: Opened) {
    withdraw();
    let (news, turn) = (news.clone(), state().turn);
    std::thread::spawn(move || run(&news, opened, turn));
}

/// Takes the notification and its icon away.
pub(crate) fn withdraw() {
    let shown = {
        let mut state = state();
        state.turn += 1;
        state.shown.take()
    };

    if let Some(shown) = shown {
        let window = shown.window as HWND;
        // SAFETY: both calls only fail when the window is gone.
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &icon_of(window));
            PostMessageW(window, WM_CLOSE, 0, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fill;

    #[test]
    fn a_text_is_cut_to_its_field_between_characters() {
        let mut field = [0u16; 6];
        fill(&mut field, "abc");
        assert_eq!(field, [97, 98, 99, 0, 0, 0]);
        let mut field = [0u16; 6];
        fill(&mut field, "abcd\u{1F600}");
        assert_eq!(field, [97, 98, 99, 100, 0, 0], "half a character is none");
        let mut field = [0u16; 6];
        fill(&mut field, "abcdefgh");
        assert_eq!(field[4..], [101, 0]);
    }
}
