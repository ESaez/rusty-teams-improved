//! What GPUI leaves at AppKit's default on a window.

use gpui_kit::Window;
use objc2::msg_send;
use objc2::runtime::AnyObject;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// AppKit draws a shadow round the window's frame. A transparent window that does not fill
/// its frame (the side notch) shows it as an outline round the empty corners.
pub fn remove_window_shadow(window: &Window) {
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return;
    };
    let view = handle.ns_view.as_ptr().cast::<AnyObject>();
    // SAFETY: GPUI hands out its live NSView, and windows are only touched on the main thread.
    unsafe {
        let native: *mut AnyObject = msg_send![view, window];
        if !native.is_null() {
            let _: () = msg_send![native, setHasShadow: false];
        }
    }
}
