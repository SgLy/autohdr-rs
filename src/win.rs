use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{GetLastError, SetLastError};
use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;

const ERROR_INSUFFICIENT_BUFFER: u32 = 122;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn from_wide(buf: &[u16]) -> OsString {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    OsString::from_wide(&buf[..end])
}

pub fn exe_path() -> Result<PathBuf, u32> {
    let mut buf = vec![0u16; 4096];
    loop {
        if buf.len() > u32::MAX as usize {
            return Err(ERROR_INSUFFICIENT_BUFFER);
        }
        unsafe { SetLastError(0) };
        let len = unsafe { GetModuleFileNameW(null_mut(), buf.as_mut_ptr(), buf.len() as u32) }
            as usize;
        if len == 0 {
            return Err(unsafe { GetLastError() });
        }
        if len < buf.len() {
            return Ok(PathBuf::from(OsString::from_wide(&buf[..len])));
        }
        buf.resize(buf.len() * 2, 0);
    }
}
