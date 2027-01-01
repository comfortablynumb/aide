//! Windows: the Jump List of the taskbar button (the menu of a right
//! click on it), and finding the window of another running instance.

use crate::shortcut_win::{new_link, set_text, with_com, TITLE};
use crate::taskbar::ProjectLists;
use windows::core::{Result, BOOL, HSTRING};
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Shell::Common::{IObjectArray, IObjectCollection};
use windows::Win32::UI::Shell::{DestinationList, EnumerableObjectCollection, ICustomDestinationList, IShellLinkW};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE};

/// What the title of every main window of the app ends with.
const WINDOW_TITLE_END: &str = "AIDE";

/// An entry that starts the app on the project in `folder`.
///
/// # Safety
/// COM must be initialised on the calling thread.
unsafe fn entry(program: &HSTRING, folder: &str) -> Result<IShellLinkW> {
    let link = new_link(program)?;
    link.SetArguments(&HSTRING::from(format!("\"{folder}\"")))?;
    link.SetDescription(&HSTRING::from(folder))?;
    set_text(&link, &TITLE, aide_workspace::file_name_of(folder))?;
    Ok(link)
}

/// The folders of the entries the user took out of the list; Windows
/// refuses a category that brings one of them back.
///
/// # Safety
/// COM must be initialised on the calling thread.
unsafe fn removed_folders(removed: &IObjectArray) -> Vec<String> {
    let links = (0..removed.GetCount().unwrap_or(0)).filter_map(|index| removed.GetAt::<IShellLinkW>(index).ok());
    let folder = |link: IShellLinkW| {
        let mut arguments = [0u16; 1024];
        link.GetArguments(&mut arguments).ok()?;
        let length = arguments.iter().position(|unit| *unit == 0).unwrap_or(arguments.len());
        Some(String::from_utf16_lossy(&arguments[..length]).trim_matches('"').to_string())
    };
    links.filter_map(folder).collect()
}

/// # Safety
/// COM must be initialised on the calling thread.
unsafe fn add_category(list: &ICustomDestinationList, (name, folders): (&str, &[&String]), program: &HSTRING) -> Result<()> {
    if folders.is_empty() {
        return Ok(());
    }

    let entries: IObjectCollection = CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER)?;

    for folder in folders {
        entries.AddObject(&entry(program, folder)?)?;
    }

    list.AppendCategory(&HSTRING::from(name), &entries)
}

/// # Safety
/// COM must be initialised on the calling thread.
unsafe fn write_list(lists: &ProjectLists) -> Result<()> {
    let program = HSTRING::from(std::env::current_exe()?.as_os_str());
    let list: ICustomDestinationList = CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER)?;
    list.SetAppID(&HSTRING::from(crate::platform::APP_ID))?;
    let mut slots = 0u32;
    let removed: IObjectArray = list.BeginList(&mut slots)?;
    let removed = removed_folders(&removed);

    // A category Windows refuses is left out; the others still show.
    for (name, folders) in [("Open projects", &lists.open), ("Recent projects", &lists.recent)] {
        let kept: Vec<&String> = folders.iter().filter(|folder| !removed.contains(folder)).collect();
        let _ = add_category(&list, (name, &kept), &program);
    }

    list.CommitList()
}

/// Puts the projects in the Jump List.
pub fn list_projects(lists: &ProjectLists) {
    let lists = lists.clone();
    // SAFETY: `with_com` has initialised COM on the thread it runs this on.
    let _ = with_com(move || unsafe { write_list(&lists) });
}

/// What is looked for among the windows, and the one found.
struct Search {
    pid: u32,
    found: Option<HWND>,
}

/// Called for every top-level window; stops at the main window of the
/// instance looked for.
unsafe extern "system" fn visit(window: HWND, param: LPARAM) -> BOOL {
    // SAFETY: `param` is the `Search` that `window_of` keeps alive for
    // the whole enumeration.
    let search = unsafe { &mut *(param.0 as *mut Search) };
    let (mut owner, mut title) = (0u32, [0u16; 256]);
    // SAFETY: both calls only read window state into buffers of ours.
    let length = unsafe {
        GetWindowThreadProcessId(window, Some(&mut owner));
        GetWindowTextW(window, &mut title)
    };

    if owner == search.pid && String::from_utf16_lossy(&title[..length.max(0) as usize]).ends_with(WINDOW_TITLE_END) {
        search.found = Some(window);
        return BOOL(0);
    }

    BOOL(1)
}

fn window_of(pid: u32) -> Option<HWND> {
    let mut search = Search { pid, found: None };
    // SAFETY: `search` outlives the call, which runs `visit` only while
    // it lasts. It reports stopping early as an error; that is the find.
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(&mut search as *mut Search as isize)) };
    search.found
}

pub fn has_window(pid: u32) -> bool {
    window_of(pid).is_some()
}

/// Brings the main window of the instance `pid` to the front, out of
/// the taskbar when it is minimised.
pub fn show_window(pid: u32) -> bool {
    let Some(window) = window_of(pid) else {
        return false;
    };
    // SAFETY: the calls act on a window handle the system just gave us;
    // a window closed meanwhile makes them fail without harm.
    unsafe {
        if IsIconic(window).as_bool() {
            let _ = ShowWindow(window, SW_RESTORE);
        }

        let _ = SetForegroundWindow(window);
    }
    true
}
