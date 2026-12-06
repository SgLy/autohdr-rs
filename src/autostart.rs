use std::ffi::c_void;
use std::mem::size_of_val;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::null_mut;

use windows_sys::Win32::Globalization::{CompareStringOrdinal, CSTR_EQUAL};
use windows_sys::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ,
};

use crate::win::wide;

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const VALUE_NAME: &str = "AutoHDR";
const REG_SZ: u32 = 1;
const ERROR_FILE_NOT_FOUND: u32 = 2;

fn command(exe: &Path) -> Vec<u16> {
    let mut value = vec!['"' as u16];
    value.extend(exe.as_os_str().encode_wide());
    value.push('"' as u16);
    value
}

fn same_value(left: &[u16], right: &[u16]) -> bool {
    unsafe {
        CompareStringOrdinal(
            left.as_ptr(),
            left.len() as i32,
            right.as_ptr(),
            right.len() as i32,
            1,
        ) == CSTR_EQUAL
    }
}

pub fn is_enabled(exe: &Path) -> Result<bool, u32> {
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * size_of_val(&buf[0])) as u32;
    let code = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(RUN_KEY).as_ptr(),
            wide(VALUE_NAME).as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buf.as_mut_ptr() as *mut c_void,
            &mut size,
        )
    };
    if code != 0 {
        return if code == ERROR_FILE_NOT_FOUND {
            Ok(false)
        } else {
            Err(code)
        };
    }
    let expected = command(exe);
    let units = (size as usize) / size_of_val(&buf[0]);
    let value = &buf[..units.min(buf.len())];
    let end = value.iter().position(|&unit| unit == 0).unwrap_or(value.len());
    Ok(same_value(&value[..end], &expected))
}

pub fn set_enabled(exe: &Path, enabled: bool) -> Result<(), u32> {
    let code = if enabled {
        let mut value = command(exe);
        value.push(0);
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                wide(RUN_KEY).as_ptr(),
                wide(VALUE_NAME).as_ptr(),
                REG_SZ,
                value.as_ptr() as *const c_void,
                (value.len() * size_of_val(&value[0])) as u32,
            )
        }
    } else {
        unsafe {
            RegDeleteKeyValueW(
                HKEY_CURRENT_USER,
                wide(RUN_KEY).as_ptr(),
                wide(VALUE_NAME).as_ptr(),
            )
        }
    };

    if code == 0 || code == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        Err(code)
    }
}
