use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HWND, INVALID_HANDLE_VALUE, LPARAM};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetForegroundWindow, GetWindow, GetWindowLongW, GetWindowTextLengthW,
    GetWindowThreadProcessId, IsWindowVisible, GWL_EXSTYLE, GW_OWNER, WS_EX_TOOLWINDOW,
};

use crate::win::from_wide;

const EXE_SUFFIX: [u16; 4] = [b'.' as u16, b'E' as u16, b'X' as u16, b'E' as u16];

fn names_by_pid() -> Result<HashMap<u32, OsString>, u32> {
    let mut names = HashMap::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(GetLastError());
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snapshot, &mut entry) != 0 {
            loop {
                names.insert(entry.th32ProcessID, from_wide(&entry.szExeFile));
                if Process32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snapshot);
    }
    Ok(names)
}

pub fn running_names() -> Result<HashSet<OsString>, u32> {
    Ok(names_by_pid()?
        .into_values()
        .map(|name| key(&name))
        .collect())
}

pub fn windowed_names() -> Result<Vec<OsString>, u32> {
    let names = names_by_pid()?;
    let own = std::process::id();

    let mut pids: HashSet<u32> = HashSet::new();
    unsafe { EnumWindows(Some(collect_windowed), &mut pids as *mut HashSet<u32> as LPARAM) };

    let mut listed: Vec<OsString> = Vec::new();
    let mut seen: HashSet<OsString> = HashSet::new();
    for pid in pids {
        if pid == own {
            continue;
        }
        if let Some(name) = names.get(&pid) {
            let name = stem(name);
            if !name.is_empty() && seen.insert(key(&name)) {
                listed.push(name);
            }
        }
    }
    listed.sort_by_cached_key(|name| key(name));

    let foreground = unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
        names.get(&pid).map(|name| key(name))
    };
    if let Some(foreground) = foreground
        && let Some(index) = listed.iter().position(|name| key(name) == foreground)
    {
        let name = listed.remove(index);
        listed.insert(0, name);
    }
    Ok(listed)
}

unsafe extern "system" fn collect_windowed(window: HWND, lparam: LPARAM) -> i32 {
    unsafe {
        if IsWindowVisible(window) == 0
            || GetWindowTextLengthW(window) == 0
            || GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0
            || !GetWindow(window, GW_OWNER).is_null()
        {
            return 1;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(window, &mut pid);
        if pid != 0 {
            (*(lparam as *mut HashSet<u32>)).insert(pid);
        }
    }
    1
}

pub fn stem(name: &OsStr) -> OsString {
    normalize(name, false)
}

pub fn key(name: &OsStr) -> OsString {
    normalize(name, true)
}

fn normalize(name: &OsStr, uppercase: bool) -> OsString {
    let wide: Vec<u16> = name.encode_wide().collect();
    let trimmed = trim_wide(&wide);
    let end = if ends_with_exe(trimmed) {
        trimmed.len() - EXE_SUFFIX.len()
    } else {
        trimmed.len()
    };
    let stem = &trimmed[..end];
    if uppercase {
        OsString::from_wide(&fold_upper(stem))
    } else {
        OsString::from_wide(stem)
    }
}

fn trim_wide(wide: &[u16]) -> &[u16] {
    let is_space = |&unit: &u16| char::from_u32(unit as u32).is_some_and(char::is_whitespace);
    let start = wide
        .iter()
        .position(|unit| !is_space(unit))
        .unwrap_or(wide.len());
    let end = wide
        .iter()
        .rposition(|unit| !is_space(unit))
        .map_or(start, |index| index + 1);
    &wide[start..end]
}

fn ends_with_exe(wide: &[u16]) -> bool {
    wide.len() >= EXE_SUFFIX.len()
        && wide[wide.len() - EXE_SUFFIX.len()..]
            .iter()
            .zip(EXE_SUFFIX)
            .all(|(&unit, expected)| {
                u8::try_from(unit).is_ok_and(|byte| byte.to_ascii_uppercase() as u16 == expected)
            })
}

fn fold_upper(wide: &[u16]) -> Vec<u16> {
    let mut folded = Vec::with_capacity(wide.len());
    for &unit in wide {
        match char::from_u32(unit as u32) {
            Some(character) => {
                let mut buffer = [0u16; 2];
                for upper in character.to_uppercase() {
                    let encoded = upper.encode_utf16(&mut buffer);
                    folded.extend_from_slice(encoded);
                }
            }
            None => folded.push(unit),
        }
    }
    folded
}
