//! macOS: Quit (Cmd+Q, the application menu, the Dock) ends a program
//! without closing its window. While there are unsaved changes it is
//! refused, and the IDE asks what to do with them.

use objc2::runtime::{AnyClass, AnyObject, Sel};
use objc2::{class, msg_send, sel};
use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

type Waker = Arc<dyn Fn() + Send + Sync>;
type ShouldTerminate = extern "C" fn(&AnyObject, Sel, *mut AnyObject) -> usize;

/// `NSTerminateCancel` and `NSTerminateNow`.
const CANCEL: usize = 0;
const NOW: usize = 1;

static UNSAVED: AtomicBool = AtomicBool::new(false);
static ASKED: AtomicBool = AtomicBool::new(false);
static WAKER: Mutex<Option<Waker>> = Mutex::new(None);
static INSTALLED: OnceLock<bool> = OnceLock::new();

extern "C" {
    /// Of the Objective-C runtime; `method` is a function of the type
    /// that `types` spells out.
    fn class_addMethod(class: *const c_void, name: *const c_void, method: *const c_void, types: *const c_char) -> i8;
}

/// `applicationShouldTerminate:` of the application's delegate.
extern "C" fn should_terminate(_delegate: &AnyObject, _selector: Sel, _application: *mut AnyObject) -> usize {
    if !UNSAVED.load(Ordering::Acquire) {
        return NOW;
    }

    ASKED.store(true, Ordering::Release);

    if let Some(waker) = WAKER.lock().ok().and_then(|waker| waker.clone()) {
        waker();
    }

    CANCEL
}

/// Gives the delegate of the application the method that is asked
/// before it ends.
///
/// # Safety
/// Call on the main thread, once the application has its delegate.
unsafe fn install() -> bool {
    let application: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
    let delegate: *mut AnyObject = msg_send![application, delegate];

    if delegate.is_null() {
        return false;
    }

    let class: *const AnyClass = msg_send![delegate, class];
    // An object, the selector and one object in; an unsigned integer out.
    let (name, method) = (sel!(applicationShouldTerminate:), should_terminate as ShouldTerminate);
    class_addMethod(class.cast(), name.as_ptr().cast(), method as *const c_void, c"Q@:@".as_ptr()) != 0
}

/// Calls `waker` whenever quitting was refused.
pub fn watch(waker: Waker) {
    if let Ok(mut current) = WAKER.lock() {
        *current = Some(waker);
    }

    // SAFETY: called from the window's start hook, on the main thread,
    // when winit has set the delegate of the application.
    INSTALLED.get_or_init(|| unsafe { install() });
}

pub fn set_unsaved(unsaved: bool) {
    UNSAVED.store(unsaved, Ordering::Release);
}

/// Whether quitting was refused since the last call.
pub fn take_request() -> bool {
    ASKED.swap(false, Ordering::AcqRel)
}
