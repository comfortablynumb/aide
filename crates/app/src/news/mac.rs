//! macOS: notifications of the application bundle. macOS asks the user
//! once whether AIDE may show them, when the first one is due.
//!
//! All instances share them, and macOS tells any of them of a click: a
//! notification is named after its process, and the instance that hears
//! of the click passes it on.

use super::{News, Opened};
use crate::taskbar_mac::{string_of, text, yield_to};
use block2::{Block, RcBlock};
use objc2::runtime::{AnyClass, AnyObject, Bool, ClassBuilder, Sel};
use objc2::{class, msg_send, sel};
use std::sync::{Mutex, OnceLock};

const FRAMEWORK: &str = "/System/Library/Frameworks/UserNotifications.framework";
/// What the names of the notifications start with.
const NAME: &str = "aide.news.";
/// `UNAuthorizationOptionSound | UNAuthorizationOptionAlert`.
const ALLOW: usize = 2 | 4;
/// `UNNotificationPresentationOption`: sound, in the list, as a banner.
const PRESENT: usize = 2 | 8 | 16;

/// What to call when the notification of this process is clicked.
static OPENED: Mutex<Option<Opened>> = Mutex::new(None);

/// The name of the notification of the process `pid`, and of the request
/// to show what it is about.
fn name_of(pid: u32) -> String {
    format!("{NAME}{pid}")
}

fn opened() {
    let opened = OPENED.lock().ok().and_then(|opened| opened.clone());

    if let Some(opened) = opened {
        opened();
    }
}

/// The center that shows notifications; nil for a program outside of an
/// application bundle, for which asking for it would end the process.
///
/// # Safety
/// Call with an autorelease pool in place.
unsafe fn center() -> *mut AnyObject {
    let bundle: *mut AnyObject = msg_send![class!(NSBundle), mainBundle];
    let (path, name): (*mut AnyObject, *mut AnyObject) = (msg_send![bundle, bundlePath], msg_send![bundle, bundleIdentifier]);

    if name.is_null() || !string_of(path).is_some_and(|path| path.ends_with(".app")) {
        return std::ptr::null_mut();
    }

    // Loaded at the first notification, not at every start.
    let framework: *mut AnyObject = msg_send![class!(NSBundle), bundleWithPath: text(FRAMEWORK)];
    let loaded: bool = !framework.is_null() && msg_send![framework, load];

    match AnyClass::get("UNUserNotificationCenter").filter(|_| loaded) {
        Some(class) => msg_send![class, currentNotificationCenter],
        None => std::ptr::null_mut(),
    }
}

/// `userNotificationCenter:willPresentNotification:withCompletionHandler:`:
/// shown also while another instance is in front.
extern "C" fn present(_target: &AnyObject, _selector: Sel, _center: *mut AnyObject, _shown: *mut AnyObject, done: *mut Block<dyn Fn(usize)>) {
    // SAFETY: macOS passes a block of this type, once.
    unsafe { (*done).call((PRESENT,)) };
}

/// `userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:`:
/// a click on the notification of one of the instances.
extern "C" fn clicked(_target: &AnyObject, _selector: Sel, _center: *mut AnyObject, response: *mut AnyObject, done: *mut Block<dyn Fn()>) {
    // SAFETY: the response names the notification it is for; the block is
    // of this type and called once.
    unsafe {
        let shown: *mut AnyObject = msg_send![response, notification];
        let request: *mut AnyObject = msg_send![shown, request];
        let name: *mut AnyObject = msg_send![request, identifier];
        let _: () = msg_send![target(), performSelectorOnMainThread: sel!(passOn:), withObject: name, waitUntilDone: false];
        (*done).call(());
    }
}

/// `passOn:`: the click on the notification of this name goes to the
/// instance that showed it, which may come to the front.
extern "C" fn pass_on(_target: &AnyObject, _selector: Sel, name: *mut AnyObject) {
    // SAFETY: the name is the text of the notification's request; this
    // runs on the main thread.
    unsafe {
        let pid = string_of(name).and_then(|name| name.strip_prefix(NAME)?.parse::<u32>().ok());

        match pid {
            Some(pid) if pid == std::process::id() => opened(),
            Some(pid) => {
                yield_to(pid);
                let center: *mut AnyObject = msg_send![class!(NSDistributedNotificationCenter), defaultCenter];
                let nothing = std::ptr::null_mut::<AnyObject>();
                let _: () = msg_send![center, postNotificationName: name, object: nothing, userInfo: nothing, deliverImmediately: true];
            }
            None => {}
        }
    }
}

/// `passedOn:`: another instance heard of the click on our notification.
extern "C" fn passed_on(_target: &AnyObject, _selector: Sel, _request: *mut AnyObject) {
    opened();
}

/// The one object that hears of the clicks; nil when its class cannot be
/// made.
fn target() -> *mut AnyObject {
    static TARGET: OnceLock<usize> = OnceLock::new();
    // SAFETY: a plain `new` of a class without state, whose methods have
    // the types macOS calls them with; the object is never released.
    let target = TARGET.get_or_init(|| unsafe {
        let Some(mut builder) = ClassBuilder::new("AideNewsTarget", class!(NSObject)) else {
            return 0;
        };
        builder.add_method(sel!(userNotificationCenter:willPresentNotification:withCompletionHandler:), present as extern "C" fn(_, _, _, _, _));
        builder.add_method(sel!(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:), clicked as extern "C" fn(_, _, _, _, _));
        builder.add_method(sel!(passOn:), pass_on as extern "C" fn(_, _, _));
        builder.add_method(sel!(passedOn:), passed_on as extern "C" fn(_, _, _));
        let target: *mut AnyObject = msg_send![builder.register(), new];
        let center: *mut AnyObject = msg_send![class!(NSDistributedNotificationCenter), defaultCenter];
        let (name, nothing) = (text(&name_of(std::process::id())), std::ptr::null_mut::<AnyObject>());
        let _: () = msg_send![center, addObserver: target, selector: sel!(passedOn:), name: name, object: nothing];
        target as usize
    });
    *target as *mut AnyObject
}

/// Hands the notification to the center, in place of the one before.
///
/// # Safety
/// `center` is the notification center; call with a pool in place.
unsafe fn add(center: *mut AnyObject, news: &News) {
    let content: *mut AnyObject = msg_send![class!(UNMutableNotificationContent), new];
    let sound: *mut AnyObject = msg_send![class!(UNNotificationSound), defaultSound];
    let _: () = msg_send![content, setTitle: text(&news.title)];
    let _: () = msg_send![content, setBody: text(&news.text)];
    let _: () = msg_send![content, setSound: sound];
    let (name, nothing) = (text(&name_of(std::process::id())), std::ptr::null_mut::<AnyObject>());
    let request: *mut AnyObject = msg_send![class!(UNNotificationRequest), requestWithIdentifier: name, content: content, trigger: nothing];
    let unheard = std::ptr::null_mut::<Block<dyn Fn(*mut AnyObject)>>();
    let _: () = msg_send![center, addNotificationRequest: request, withCompletionHandler: unheard];
    let _: () = msg_send![content, release];
}

/// Shows `news` in place of what was shown before, if the user lets AIDE
/// show notifications. Runs on the main thread.
pub(crate) fn show(news: &News, clicked: Opened) {
    if let Ok(mut current) = OPENED.lock() {
        *current = Some(clicked);
    }

    // SAFETY: plain messages to the center, which keeps the block; it
    // calls it once, on a thread with a pool of its own.
    unsafe {
        let center = center();

        if center.is_null() {
            return;
        }

        let _: () = msg_send![center, setDelegate: target()];
        let (news, shared) = (news.clone(), center as usize);
        let answered = RcBlock::new(move |allowed: Bool, _error: *mut AnyObject| {
            if allowed.as_bool() {
                add(shared as *mut AnyObject, &news);
            }
        });
        let _: () = msg_send![center, requestAuthorizationWithOptions: ALLOW, completionHandler: &*answered];
    }
}

/// Takes the notification of this process away.
pub(crate) fn withdraw() {
    // SAFETY: plain messages with texts made here.
    unsafe {
        let center = center();

        if !center.is_null() {
            let names: *mut AnyObject = msg_send![class!(NSArray), arrayWithObject: text(&name_of(std::process::id()))];
            let _: () = msg_send![center, removeDeliveredNotificationsWithIdentifiers: names];
        }
    }
}
