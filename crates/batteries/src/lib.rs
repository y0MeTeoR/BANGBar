//! Asks every wireless device for its battery, with the drivers of BatteryHub.
//!
//! They talk to hardware of all sorts, so this belongs in a process of its own: see `bar_platform::hub`.
use std::ffi::{c_char, c_void};

extern "C" {
    fn bar_batteries_poll(out: extern "C" fn(*const c_char, usize, *mut c_void), to: *mut c_void);
    fn bar_batteries_list(out: extern "C" fn(*const c_char, usize, *mut c_void), to: *mut c_void);
    fn bar_batteries_end();
}

extern "C" fn take(text: *const c_char, len: usize, to: *mut c_void) {
    // Called once, before the function that was given `to` comes back.
    unsafe { *(to as *mut String) = String::from_utf8_lossy(std::slice::from_raw_parts(text as *const u8, len)).into_owned() }
}

/// One look at everything, as a line of JSON. Takes a second or two.
pub fn poll() -> String {
    let mut out = String::new();
    unsafe { bar_batteries_poll(take, &mut out as *mut String as _) };
    out
}
/// What is connected, by its numbers: what somebody needs who wants to add a device.
pub fn list() -> String {
    let mut out = String::new();
    unsafe { bar_batteries_list(take, &mut out as *mut String as _) };
    out
}
/// Let go of the connections some drivers keep.
pub fn end() {
    unsafe { bar_batteries_end() }
}
