//! Windows: the Jump List of the taskbar button (the menu of a right
//! click on it), and finding the window of another running instance.

use crate::taskbar::ProjectLists;
use std::mem::ManuallyDrop;
use windows::core::{Interface, Result, BOOL, GUID, HSTRING, PWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, PROPERTYKEY};
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::Win32::UI::Shell::Common::{IObjectArray, IObjectCollection};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{DestinationList, EnumerableObjectCollection, ICustomDestinationList, IShellLinkW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE};

/// The property that holds the text an entry of the list is shown by.
const TITLE: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xf29f85e0_4ff9_1068_ab91_08002b27b3d9), pid: 2 };
/// What the title of every main window of the app ends with.
const WINDOW_TITLE_END: &str = "AIDE";

/// # Safety
/// COM must be initialised on the calling thread.
unsafe fn set_title(link: &IShellLinkW, title: &str) -> Result<()> {
    let mut text: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    let inner =
        PROPVARIANT_0_0 { vt: VT_LPWSTR, wReserved1: 0, wReserved2: 0, wReserved3: 0, Anonymous: PROPVARIANT_0_0_0 { pwszVal: PWSTR(text.as_mut_ptr()) } };
    // Never dropped: the text is ours, and the store takes a copy of it.
    let value = ManuallyDrop::new(PROPVARIANT { Anonymous: PROPVARIANT_0 { Anonymous: ManuallyDrop::new(inner) } });
    let store: IPropertyStore = link.cast()?;
    store.SetValue(&TITLE, &*value)?;
    store.Commit()
}

/// An entry that starts the app on the project in `folder`.
///
/// # Safety
/// COM must be initialised on the calling thread.
unsafe fn entry(program: &HSTRING, folder: &str) -> Result<IShellLinkW> {
    let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
    link.SetPath(program)?;
    link.SetArguments(&HSTRING::from(format!("\"{folder}\"")))?;
    link.SetIconLocation(program, 0)?;
    link.SetDescription(&HSTRING::from(folder))?;
    set_title(&link, aide_workspace::file_name_of(folder))?;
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

/// Puts the projects in the Jump List. On a thread of its own, waited
/// for, so that it does not depend on how the caller uses COM.
pub fn list_projects(lists: &ProjectLists) {
    let lists = lists.clone();
    let writer = std::thread::spawn(move || {
        // SAFETY: COM is initialised for this thread before the list is
        // written and released after; nothing of it leaves the thread.
        unsafe {
            if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() {
                let _ = write_list(&lists);
                CoUninitialize();
            }
        }
    });
    let _ = writer.join();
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
