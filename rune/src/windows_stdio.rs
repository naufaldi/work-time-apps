//! Release Windows builds use the GUI subsystem so no console window opens. Explorer
//! launches then have no standard handles, and Rune prints GPU diagnostics through stderr;
//! point only missing handles at NUL so Rust's print macros do not panic while redirected
//! handles keep working.

use std::fs::{File, OpenOptions};
use std::mem::forget;
use std::os::windows::io::AsRawHandle;
use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Console::{
    GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle,
};

fn missing(handle: HANDLE) -> bool {
    handle.is_null() || handle == INVALID_HANDLE_VALUE
}

fn null_device(write: bool) -> Option<File> {
    let mut options = OpenOptions::new();
    if write {
        options.write(true);
    } else {
        options.read(true);
    }
    options.open("NUL").ok()
}

#[expect(
    unsafe_code,
    reason = "Windows GUI subsystem has no safe std handle API"
)]
pub fn bind_missing_handles_to_nul() {
    for (slot, write) in [
        (STD_INPUT_HANDLE, false),
        (STD_OUTPUT_HANDLE, true),
        (STD_ERROR_HANDLE, true),
    ] {
        // SAFETY: GetStdHandle only reads the process standard-handle entry for `slot`.
        let current = unsafe { GetStdHandle(slot) };
        if !missing(current) {
            continue;
        }
        let Some(file) = null_device(write) else {
            continue;
        };
        let handle: HANDLE = file.as_raw_handle();
        // SAFETY: `handle` is a live handle owned by `file`. On success the process
        // standard-handle table stores it, and the file is forgotten to stay open.
        if unsafe { SetStdHandle(slot, handle) } != 0 {
            forget(file);
        }
    }
}
