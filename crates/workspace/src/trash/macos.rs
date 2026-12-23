//! The Trash of macOS.

use objc2::rc::autoreleasepool;
use objc2::runtime::{AnyObject, Bool};
use objc2::{class, msg_send};
use std::ffi::{c_void, CStr};

/// `NSUTF8StringEncoding`.
const UTF8: usize = 4;

#[link(name = "Foundation", kind = "framework")]
extern "C" {}

/// What an `NSError` says, or a sentence of our own.
///
/// # Safety
/// `error` is null or an `NSError`.
unsafe fn reason(error: *mut AnyObject) -> String {
    let own = "the Trash did not take it".to_string();

    if error.is_null() {
        return own;
    }

    let text: *mut AnyObject = msg_send![error, localizedDescription];
    let bytes: *const std::ffi::c_char = if text.is_null() { std::ptr::null() } else { msg_send![text, UTF8String] };

    if bytes.is_null() {
        own
    } else {
        CStr::from_ptr(bytes).to_string_lossy().into_owned()
    }
}

pub(super) fn move_to_trash(path: &str) -> Result<(), String> {
    // SAFETY: the messages are sent with the types these classes declare;
    // every object is used inside the pool that keeps it.
    autoreleasepool(|_| unsafe {
        let name: *mut AnyObject = msg_send![class!(NSString), alloc];
        let name: *mut AnyObject = msg_send![name, initWithBytes: path.as_ptr().cast::<c_void>(), length: path.len(), encoding: UTF8];
        let name: *mut AnyObject = msg_send![name, autorelease];
        let url: *mut AnyObject = msg_send![class!(NSURL), fileURLWithPath: name];
        let manager: *mut AnyObject = msg_send![class!(NSFileManager), defaultManager];
        let mut error: *mut AnyObject = std::ptr::null_mut();
        let kept: *mut *mut AnyObject = std::ptr::null_mut();
        let done: Bool = msg_send![manager, trashItemAtURL: url, resultingItemURL: kept, error: &mut error as *mut *mut AnyObject];

        if done.as_bool() {
            Ok(())
        } else {
            Err(reason(error))
        }
    })
}
