//! Windows: links to programs, as the Jump List and the Start menu hold
//! them.

use std::mem::ManuallyDrop;
use windows::core::{Interface, Result, GUID, HSTRING, PWSTR};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

/// The property that holds the text an entry of the Jump List is shown by.
pub(crate) const TITLE: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xf29f85e0_4ff9_1068_ab91_08002b27b3d9), pid: 2 };
/// The property that says which application a link belongs to. Without it
/// a pinned link and the windows it opens get two taskbar buttons.
const APPLICATION: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3), pid: 5 };

/// Does `work` with COM, on a thread of its own, waited for, so that it
/// does not depend on how the caller uses COM.
pub(crate) fn with_com(work: impl FnOnce() -> Result<()> + Send + 'static) -> Result<()> {
    let worker = std::thread::spawn(move || {
        // SAFETY: COM is initialised for this thread before the work and
        // released after; nothing of it leaves the thread.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let done = work();
            CoUninitialize();
            done
        }
    });
    worker.join().unwrap_or_else(|_| Err(windows::core::Error::empty()))
}

/// # Safety
/// COM must be initialised on the calling thread.
pub(crate) unsafe fn new_link(program: &HSTRING) -> Result<IShellLinkW> {
    let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
    link.SetPath(program)?;
    link.SetIconLocation(program, 0)?;
    Ok(link)
}

/// # Safety
/// COM must be initialised on the calling thread.
pub(crate) unsafe fn set_text(link: &IShellLinkW, property: &PROPERTYKEY, text: &str) -> Result<()> {
    let mut text: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let inner =
        PROPVARIANT_0_0 { vt: VT_LPWSTR, wReserved1: 0, wReserved2: 0, wReserved3: 0, Anonymous: PROPVARIANT_0_0_0 { pwszVal: PWSTR(text.as_mut_ptr()) } };
    // Never dropped: the text is ours, and the store takes a copy of it.
    let value = ManuallyDrop::new(PROPVARIANT { Anonymous: PROPVARIANT_0 { Anonymous: ManuallyDrop::new(inner) } });
    let store: IPropertyStore = link.cast()?;
    store.SetValue(property, &*value)?;
    store.Commit()
}

/// Writes a link to `program` into `file`, as AIDE's own.
pub(crate) fn save(file: &str, program: &str) -> std::result::Result<(), String> {
    let [file, program] = [file, program].map(|path| HSTRING::from(path.replace('/', "\\")));
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    let saved = with_com(move || {
        // SAFETY: `with_com` has initialised COM on this thread.
        unsafe {
            let link = new_link(&program)?;
            link.SetWorkingDirectory(&HSTRING::from(home))?;
            link.SetDescription(&HSTRING::from("Native IDE for Rust, Go and C"))?;
            set_text(&link, &APPLICATION, crate::platform::APP_ID)?;
            link.cast::<IPersistFile>()?.Save(&file, true)
        }
    });
    saved.map_err(|error| format!("the shortcut was not written: {}", error.message()))
}
