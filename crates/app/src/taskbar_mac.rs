//! macOS: the menu of the Dock icon (a right click or a long press on
//! it) lists the open and the recent projects, and other running
//! instances are found and brought to the front as applications.
//!
//! The menu is built each time it opens. Choosing a project starts the
//! app on it; for a project that already has a window, the instance
//! that just started asks the one with the window to come to the front.
//! It asks with a notification between processes, because macOS lets an
//! application bring itself forward but not always another one.
//!
//! A click on the icon calls the instance that started first. It hands
//! over to the one that was worked with last.

use crate::taskbar::{LastUsed, ProjectLists, ProjectSource};
use objc2::runtime::{AnyClass, AnyObject, ClassBuilder, Sel};
use objc2::{class, msg_send, sel};
use std::ffi::{c_char, c_void, CStr};
use std::sync::{Mutex, OnceLock};

/// `NSUTF8StringEncoding`.
const UTF8: usize = 4;
/// `NSApplicationActivateAllWindows | NSApplicationActivateIgnoringOtherApps`.
const ACTIVATE: usize = 3;
/// What the menu asks for the projects, and whether it is installed.
static SOURCE: Mutex<Option<ProjectSource>> = Mutex::new(None);
static INSTALLED: OnceLock<bool> = OnceLock::new();
/// What a click on the icon asks for the instance to show.
static LAST_USED: Mutex<Option<LastUsed>> = Mutex::new(None);
/// `kCoreEventClass` and `kAEReopenApplication`: the event of a click on
/// the icon of a running application.
const CORE_EVENT: u32 = u32::from_be_bytes(*b"aevt");
const REOPEN: u32 = u32::from_be_bytes(*b"rapp");

type DockMenu = extern "C" fn(&AnyObject, Sel, *mut AnyObject) -> *mut AnyObject;

extern "C" {
    /// Of the Objective-C runtime; `method` is a function of the type
    /// that `types` spells out.
    fn class_addMethod(class: *const c_void, name: *const c_void, method: *const c_void, types: *const c_char) -> i8;
}

/// # Safety
/// Call with an autorelease pool in place, as on the main thread.
pub(crate) unsafe fn text(value: &str) -> *mut AnyObject {
    let string: *mut AnyObject = msg_send![class!(NSString), alloc];
    let string: *mut AnyObject = msg_send![string, initWithBytes: value.as_ptr().cast::<c_void>(), length: value.len(), encoding: UTF8];
    msg_send![string, autorelease]
}

/// The text of an `NSString`; `None` for nil.
///
/// # Safety
/// `string` is nil or an `NSString`; its bytes are copied before it can
/// go away.
pub(crate) unsafe fn string_of(string: *mut AnyObject) -> Option<String> {
    let bytes: *const c_char = if string.is_null() { std::ptr::null() } else { msg_send![string, UTF8String] };
    (!bytes.is_null()).then(|| CStr::from_ptr(bytes).to_string_lossy().into_owned())
}

/// Adds a row to `menu`: a heading when it has no `folder`, else an
/// entry that opens the project in that folder.
///
/// # Safety
/// Call on the main thread; `menu` is an `NSMenu`, `target` the object
/// that answers `openProject:`.
unsafe fn add_row(menu: *mut AnyObject, target: *mut AnyObject, (title, folder): (&str, Option<&str>)) {
    let action = folder.map(|_| sel!(openProject:));
    let item: *mut AnyObject = msg_send![class!(NSMenuItem), alloc];
    let item: *mut AnyObject = msg_send![item, initWithTitle: text(title), action: action, keyEquivalent: text("")];

    if let Some(folder) = folder {
        let _: () = msg_send![item, setTarget: target];
        let _: () = msg_send![item, setRepresentedObject: text(folder)];

        if !folder.is_empty() {
            let _: () = msg_send![item, setToolTip: text(folder)];
        }
    } else {
        let _: () = msg_send![item, setEnabled: false];
    }

    let _: () = msg_send![menu, addItem: item];
    let _: () = msg_send![item, release];
}

/// # Safety
/// Call on the main thread.
unsafe fn build_menu(lists: &ProjectLists, target: *mut AnyObject) -> *mut AnyObject {
    let menu: *mut AnyObject = msg_send![class!(NSMenu), alloc];
    let menu: *mut AnyObject = msg_send![menu, init];
    // Headings stay grey: the rows are enabled by hand, not by AppKit.
    let _: () = msg_send![menu, setAutoenablesItems: false];

    for (heading, folders) in [("Open Projects", &lists.open), ("Recent Projects", &lists.recent)] {
        if folders.is_empty() {
            continue;
        }

        add_row(menu, target, (heading, None));

        for folder in folders {
            add_row(menu, target, (aide_workspace::file_name_of(folder), Some(folder)));
        }
    }

    // No folder: a window without a project, to open one from.
    add_row(menu, target, ("New Window", Some("")));

    msg_send![menu, autorelease]
}

/// `applicationDockMenu:` of the application's delegate.
extern "C" fn dock_menu(_delegate: &AnyObject, _selector: Sel, _application: *mut AnyObject) -> *mut AnyObject {
    let source = SOURCE.lock().ok().and_then(|source| source.clone());
    let lists = source.map(|source| source()).unwrap_or_default();
    // SAFETY: AppKit asks for the menu on the main thread; the target is
    // an object of the class registered in `install`, kept for good.
    unsafe {
        let target: *mut AnyObject = msg_send![class!(AideDockTarget), shared];
        build_menu(&lists, target)
    }
}

/// `openProject:` of the menu's target: starts the app on the folder
/// the chosen row stands for.
extern "C" fn open_project(_target: &AnyObject, _selector: Sel, sender: *mut AnyObject) {
    // SAFETY: the sender is the menu item, whose represented object is
    // the `NSString` put there by `add_row`.
    let folder = unsafe { string_of(msg_send![sender, representedObject]) };

    if let Some((folder, program)) = folder.zip(std::env::current_exe().ok()) {
        use std::process::{Command, Stdio};
        let mut command = Command::new(program);

        if !folder.is_empty() {
            command.arg(folder);
        }

        let _ = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    }
}

/// The name of the notification that asks the instance `pid` to come
/// to the front.
///
/// # Safety
/// Call with an autorelease pool in place, as on the main thread.
unsafe fn raise_request(pid: u32) -> *mut AnyObject {
    text(&format!("aide.instance.raise.{pid}"))
}

/// `raise:` of the menu's target: another instance asked this one to
/// come to the front. Windows in the Dock are taken out of it first.
extern "C" fn raise(_target: &AnyObject, _selector: Sel, _notification: *mut AnyObject) {
    come_forward();
}

/// `reopen:withReply:` of the menu's target: a click on the icon in the
/// Dock called this instance.
extern "C" fn reopen(_target: &AnyObject, _selector: Sel, _event: *mut AnyObject, _reply: *mut AnyObject) {
    let last_used = LAST_USED.lock().ok().and_then(|last_used| last_used.clone());
    let handed_over = last_used.and_then(|last_used| last_used()).is_some_and(|pid| {
        yield_to(pid);
        show_window(pid)
    });

    if !handed_over {
        come_forward();
    }
}

/// Lets the instance `pid` take the place in front, which macOS 14 and
/// later want to be told.
pub(crate) fn yield_to(pid: u32) {
    // SAFETY: called on the main thread; the message is sent only to a
    // system that knows it.
    unsafe {
        let own: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let other = application(pid);
        let knows: bool = msg_send![own, respondsToSelector: sel!(yieldActivationToApplication:)];

        if knows && !other.is_null() {
            let _: () = msg_send![own, yieldActivationToApplication: other];
        }
    }
}

fn come_forward() {
    // SAFETY: notifications and events are delivered on the main thread,
    // where these are plain messages to the application and its windows.
    unsafe {
        let application: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let windows: *mut AnyObject = msg_send![application, windows];
        let count: usize = msg_send![windows, count];

        for index in 0..count {
            let window: *mut AnyObject = msg_send![windows, objectAtIndex: index];
            let minimised: bool = msg_send![window, isMiniaturized];

            if minimised {
                let _: () = msg_send![window, deminiaturize: std::ptr::null_mut::<AnyObject>()];
            }
        }

        let _: () = msg_send![application, activateIgnoringOtherApps: true];
    }
}

/// Makes the menu's target hear the requests to come to the front that
/// are meant for this process.
///
/// # Safety
/// Call on the main thread, after the class of the target is registered.
unsafe fn listen_for_raise() {
    let center: *mut AnyObject = msg_send![class!(NSDistributedNotificationCenter), defaultCenter];
    let target: *mut AnyObject = msg_send![class!(AideDockTarget), shared];
    let name = raise_request(std::process::id());
    let _: () = msg_send![center, addObserver: target, selector: sel!(raise:), name: name, object: std::ptr::null_mut::<AnyObject>()];
}

/// Makes the menu's target answer clicks on the icon, in place of AppKit.
///
/// # Safety
/// Call on the main thread, after the class of the target is registered.
unsafe fn listen_for_clicks() {
    let events: *mut AnyObject = msg_send![class!(NSAppleEventManager), sharedAppleEventManager];
    let target: *mut AnyObject = msg_send![class!(AideDockTarget), shared];
    let _: () = msg_send![events, setEventHandler: target, andSelector: sel!(reopen:withReply:), forEventClass: CORE_EVENT, andEventID: REOPEN];
}

/// `+shared` of the menu's target: the one object of the class.
extern "C" fn shared(class: &AnyClass, _selector: Sel) -> *mut AnyObject {
    static OBJECT: OnceLock<usize> = OnceLock::new();
    // SAFETY: a plain `new` of a class without state; the object is
    // never released.
    let object = OBJECT.get_or_init(|| unsafe {
        let object: *mut AnyObject = msg_send![class, new];
        object as usize
    });
    *object as *mut AnyObject
}

/// Registers the class of the menu's target and gives the delegate of
/// the application the method the Dock asks for its menu.
///
/// # Safety
/// Call on the main thread, once the application has its delegate.
unsafe fn install() -> bool {
    let Some(mut builder) = ClassBuilder::new("AideDockTarget", class!(NSObject)) else {
        return false;
    };
    builder.add_method(sel!(openProject:), open_project as extern "C" fn(_, _, _));
    builder.add_method(sel!(raise:), raise as extern "C" fn(_, _, _));
    builder.add_method(sel!(reopen:withReply:), reopen as extern "C" fn(_, _, _, _));
    builder.add_class_method(sel!(shared), shared as extern "C" fn(_, _) -> _);
    builder.register();
    listen_for_raise();
    listen_for_clicks();
    let application: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
    let delegate: *mut AnyObject = msg_send![application, delegate];

    if delegate.is_null() {
        return false;
    }

    let class: *const AnyClass = msg_send![delegate, class];
    // An object, the selector and one object in; an object out.
    let (name, method) = (sel!(applicationDockMenu:), dock_menu as DockMenu);
    class_addMethod(class.cast(), name.as_ptr().cast(), method as *const c_void, c"@@:@".as_ptr()) != 0
}

/// Asks `last_used` at a click on the icon which instance to show.
pub fn watch_icon(last_used: LastUsed) {
    if let Ok(mut current) = LAST_USED.lock() {
        *current = Some(last_used);
    }
}

/// Lists the projects `source` gives in the menu of the Dock icon.
pub fn watch_projects(source: ProjectSource) {
    if let Ok(mut current) = SOURCE.lock() {
        *current = Some(source);
    }

    // SAFETY: called from the window's start hook, on the main thread,
    // when winit has set the delegate of the application.
    INSTALLED.get_or_init(|| unsafe { install() });
}

/// The running application with the process id `pid`; nil when there
/// is none.
///
/// # Safety
/// Plain messages to AppKit that answer nil for an unknown process.
unsafe fn application(pid: u32) -> *mut AnyObject {
    msg_send![class!(NSRunningApplication), runningApplicationWithProcessIdentifier: pid as i32]
}

pub fn has_window(pid: u32) -> bool {
    // SAFETY: see `application`.
    unsafe { !application(pid).is_null() }
}

/// Brings the windows of the instance `pid` to the front: asks it to
/// do so itself, at once even while it is in the background, and also
/// asks the system, which older versions of macOS obey.
pub fn show_window(pid: u32) -> bool {
    // SAFETY: see `application`; the rest are plain messages, sent
    // inside a pool of their own because this runs before the
    // application has one.
    unsafe {
        let application = application(pid);

        if application.is_null() {
            return false;
        }

        let pool: *mut AnyObject = msg_send![class!(NSAutoreleasePool), new];
        let center: *mut AnyObject = msg_send![class!(NSDistributedNotificationCenter), defaultCenter];
        let nothing = std::ptr::null_mut::<AnyObject>();
        let _: () = msg_send![center, postNotificationName: raise_request(pid), object: nothing, userInfo: nothing, deliverImmediately: true];
        let _: bool = msg_send![application, activateWithOptions: ACTIVATE];
        let _: () = msg_send![pool, drain];
        true
    }
}
