//! How many names an open file has, on Windows. Rust's standard library has no
//! stable call for it. Only `build.files` of the compiler asks, and no built
//! program carries this.
use std::{fs::File, os::windows::io::AsRawHandle};

/// `BY_HANDLE_FILE_INFORMATION`: attributes, three times of two numbers each,
/// volume, size in two, links and index in two. All have 32 bits.
type Information = [u32; 13];
const LINKS: usize = 10;

unsafe extern "system" {
    fn GetFileInformationByHandle(file: *mut std::ffi::c_void, to: *mut Information) -> i32;
}

/// `None` when the system does not say.
pub fn links(file: &File) -> Option<u32> {
    let mut information: Information = [0; 13];
    // SAFETY: `file` is borrowed, so its handle stays open during the call.
    // The call writes one structure of 13 numbers of 32 bits without gaps, which
    // `information` has room and alignment for, and keeps no pointer to it.
    let done = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut information) };
    (done != 0).then_some(information[LINKS])
}
