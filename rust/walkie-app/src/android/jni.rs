// SPDX-License-Identifier: MIT
//! The Java <-> Rust bridge.  Deliberately trivial: Java calls these by name
//! (no JNIEnv vtable work on our side) and only passes ints, so the tiny Java
//! wrapper can handle HTTP, the clipboard, the vibrator and permissions.

use std::os::raw::c_void;

use super::ffi::jobject;
use super::glue::app;
use crate::state::{fmt_ip, ACT_NONE};

#[no_mangle]
pub extern "C" fn Java_com_hsh_walkie_MainActivity_nativePollAction(
    _env: *mut c_void,
    _class: jobject,
) -> i32 {
    match app() {
        Some(a) => a.state.take_action() as i32,
        None => ACT_NONE as i32,
    }
}

/// `local` and `public` are IPv4 addresses packed big-endian by Java; 0 means
/// "unknown, keep the old value".
#[no_mangle]
pub extern "C" fn Java_com_hsh_walkie_MainActivity_nativeSetIps(
    _env: *mut c_void,
    _class: jobject,
    local: i32,
    public: i32,
) {
    if let Some(a) = app() {
        a.state.set_ips(
            if local != 0 { Some(local as u32) } else { None },
            if public != 0 { Some(public as u32) } else { None },
        );
    }
}

/// The parsed first line of `room.txt`, or `ok = 0` when the fetch failed.
#[no_mangle]
pub extern "C" fn Java_com_hsh_walkie_MainActivity_nativeSetRoom(
    _env: *mut c_void,
    _class: jobject,
    host: i32,
    port: i32,
    ok: i32,
) {
    if let Some(a) = app() {
        if ok == 0 {
            a.state.set_room("", false);
        } else if host == 0 || port <= 0 {
            a.state.set_room("", true);
        } else {
            let line = format!("{}:{}", fmt_ip(host as u32), port);
            a.state.set_room(&line, true);
        }
    }
}

#[no_mangle]
pub extern "C" fn Java_com_hsh_walkie_MainActivity_nativeMic(
    _env: *mut c_void,
    _class: jobject,
    granted: i32,
) {
    if let Some(a) = app() {
        a.state.set_mic(granted != 0);
        if granted != 0 {
            a.state.need_mic.store(false, std::sync::atomic::Ordering::Relaxed);
            a.state.log("MIC READY");
        } else {
            a.state.log("MIC PERMISSION DENIED");
        }
        a.state.set_detail(if granted != 0 {
            a.state.detail()
        } else {
            String::from("ALLOW MICROPHONE TO TALK")
        });
    }
}

/// Called by Java when it wants the app to know a refresh cycle finished.
#[no_mangle]
pub extern "C" fn Java_com_hsh_walkie_MainActivity_nativeRefreshDone(
    _env: *mut c_void,
    _class: jobject,
    _ok: i32,
) {
}
