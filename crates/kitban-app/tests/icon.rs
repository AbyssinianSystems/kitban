//! The built `kitban.exe` carries the app icon.
#![cfg(windows)]

use std::iter;
use std::os::windows::ffi::OsStrExt as _;
use std::ptr;

use windows_sys::Win32::Foundation::FreeLibrary;
use windows_sys::Win32::System::LibraryLoader::{
    FindResourceW, LOAD_LIBRARY_AS_DATAFILE, LoadLibraryExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::RT_GROUP_ICON;

#[test]
fn the_app_has_an_icon_with_id_1() {
    let path: Vec<u16> = std::ffi::OsStr::new(env!("CARGO_BIN_EXE_kitban"))
        .encode_wide()
        .chain(iter::once(0))
        .collect();
    // SAFETY: `path` ends in a zero, and loading as data runs none of the file.
    let module =
        unsafe { LoadLibraryExW(path.as_ptr(), ptr::null_mut(), LOAD_LIBRARY_AS_DATAFILE) };
    assert!(!module.is_null(), "could not open kitban.exe");
    // SAFETY: `module` is open, and a number as a name stands for a resource ID.
    let icon = unsafe { FindResourceW(module, ptr::without_provenance(1), RT_GROUP_ICON) };
    // SAFETY: `module` is open and not used again.
    unsafe { FreeLibrary(module) };
    assert!(!icon.is_null(), "kitban.exe has no icon resource with ID 1");
}
