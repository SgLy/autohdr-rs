use std::collections::BTreeMap;
use std::mem::{size_of, zeroed};

use windows_sys::Win32::Devices::Display::{
    DisplayConfigGetDeviceInfo, DisplayConfigSetDeviceInfo, GetDisplayConfigBufferSizes,
    QueryDisplayConfig, DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_MODE_INFO,
    DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_TARGET_DEVICE_NAME,
};
use windows_sys::Win32::Foundation::LUID;

use crate::win::from_wide;

const QDC_ONLY_ACTIVE_PATHS: u32 = 2;
const ERROR_SUCCESS: u32 = 0;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;

const GET_TARGET_NAME: i32 = 2;
const GET_ADVANCED_COLOR_INFO: i32 = 9;
const SET_ADVANCED_COLOR_STATE: i32 = 10;
const GET_ADVANCED_COLOR_INFO_2: i32 = 15;
const SET_HDR_STATE: i32 = 16;

const COLOR_MODE_HDR: i32 = 2;

const NEW_HDR_SUPPORTED: u32 = 1 << 4;
const LEGACY_SUPPORTED: u32 = 1 << 0;
const LEGACY_ENABLED: u32 = 1 << 1;
const LEGACY_WIDE_COLOR_ENFORCED: u32 = 1 << 2;

#[repr(C)]
struct AdvancedColorInfo2 {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    flags: u32,
    color_encoding: i32,
    bits_per_color: u32,
    active_color_mode: i32,
}

#[repr(C)]
struct AdvancedColorInfo {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    flags: u32,
    color_encoding: i32,
    bits_per_color: u32,
}

#[repr(C)]
struct ColorState {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    flags: u32,
}

pub struct Target {
    pub uid: u64,
    pub name: String,
    adapter: LUID,
    id: u32,
    pub supported: bool,
    pub enabled: bool,
}

fn display_uid(adapter: LUID, id: u32) -> u64 {
    const OFFSET: u64 = 0xcbf29ce484222325;
    const PRIME: u64 = 0x100000001b3;
    let mut hash = OFFSET;
    for part in [adapter.HighPart as u32, adapter.LowPart, id] {
        hash ^= u64::from(part);
        hash = hash.wrapping_mul(PRIME);
    }
    if hash == 0 {
        1
    } else {
        hash
    }
}

fn header(kind: i32, size: usize, adapter: LUID, id: u32) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
    DISPLAYCONFIG_DEVICE_INFO_HEADER {
        r#type: kind,
        size: size as u32,
        adapterId: adapter,
        id,
    }
}

fn active_paths() -> Result<Vec<DISPLAYCONFIG_PATH_INFO>, u32> {
    loop {
        let mut path_count = 0u32;
        let mut mode_count = 0u32;
        let code = unsafe {
            GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count)
        };
        if code != ERROR_SUCCESS {
            return Err(code);
        }
        let mut paths: Vec<DISPLAYCONFIG_PATH_INFO> =
            vec![unsafe { zeroed() }; path_count as usize];
        let mut modes: Vec<DISPLAYCONFIG_MODE_INFO> = vec![unsafe { zeroed() }; mode_count as usize];
        let code = unsafe {
            QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut path_count,
                paths.as_mut_ptr(),
                &mut mode_count,
                modes.as_mut_ptr(),
                std::ptr::null_mut(),
            )
        };
        if code == ERROR_SUCCESS {
            paths.truncate(path_count as usize);
            return Ok(paths);
        }
        if code != ERROR_INSUFFICIENT_BUFFER {
            return Err(code);
        }
    }
}

fn target_name(adapter: LUID, id: u32) -> String {
    let mut info: DISPLAYCONFIG_TARGET_DEVICE_NAME = unsafe { zeroed() };
    info.header = header(
        GET_TARGET_NAME,
        size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>(),
        adapter,
        id,
    );
    if unsafe { DisplayConfigGetDeviceInfo(&mut info.header) } == ERROR_SUCCESS as i32 {
        let name = from_wide(&info.monitorFriendlyDeviceName);
        if !name.is_empty() {
            return name.to_string_lossy().into_owned();
        }
    }
    format!("display {id}")
}

fn hdr_state(adapter: LUID, id: u32) -> (bool, bool) {
    let mut info: AdvancedColorInfo2 = unsafe { zeroed() };
    info.header = header(
        GET_ADVANCED_COLOR_INFO_2,
        size_of::<AdvancedColorInfo2>(),
        adapter,
        id,
    );
    if unsafe { DisplayConfigGetDeviceInfo(&mut info.header) } == ERROR_SUCCESS as i32 {
        return (
            info.flags & NEW_HDR_SUPPORTED != 0,
            info.active_color_mode == COLOR_MODE_HDR,
        );
    }

    let mut legacy: AdvancedColorInfo = unsafe { zeroed() };
    legacy.header = header(
        GET_ADVANCED_COLOR_INFO,
        size_of::<AdvancedColorInfo>(),
        adapter,
        id,
    );
    if unsafe { DisplayConfigGetDeviceInfo(&mut legacy.header) } == ERROR_SUCCESS as i32 {
        let supported = legacy.flags & LEGACY_SUPPORTED != 0
            && legacy.flags & LEGACY_WIDE_COLOR_ENFORCED == 0;
        return (supported, supported && legacy.flags & LEGACY_ENABLED != 0);
    }

    (false, false)
}

fn set_hdr(adapter: LUID, id: u32, enable: bool) -> Result<(), i32> {
    let mut state: ColorState = unsafe { zeroed() };
    state.header = header(SET_HDR_STATE, size_of::<ColorState>(), adapter, id);
    state.flags = enable as u32;
    let code = unsafe { DisplayConfigSetDeviceInfo(&state.header) };
    if code == ERROR_SUCCESS as i32 {
        return Ok(());
    }

    let mut legacy: ColorState = unsafe { zeroed() };
    legacy.header = header(SET_ADVANCED_COLOR_STATE, size_of::<ColorState>(), adapter, id);
    legacy.flags = enable as u32;
    let code = unsafe { DisplayConfigSetDeviceInfo(&legacy.header) };
    if code == ERROR_SUCCESS as i32 {
        Ok(())
    } else {
        Err(code)
    }
}

pub fn targets() -> Result<Vec<Target>, u32> {
    let paths = active_paths()?;
    let mut targets: BTreeMap<u64, Target> = BTreeMap::new();
    for path in &paths {
        let id = path.targetInfo.id;
        if path.targetInfo.targetAvailable == 0 || id == 0 {
            continue;
        }
        let adapter = path.targetInfo.adapterId;
        let uid = display_uid(adapter, id);
        let (supported, enabled) = hdr_state(adapter, id);
        targets.entry(uid).or_insert(Target {
            uid,
            name: target_name(adapter, id),
            adapter,
            id,
            supported,
            enabled,
        });
    }
    Ok(targets.into_values().collect())
}

pub fn apply(select: Option<u64>, enable: bool) -> Vec<String> {
    let mut errors = Vec::new();
    let targets = match targets() {
        Ok(targets) => targets,
        Err(code) => {
            errors.push(format!("enumerating displays failed: error {code}"));
            return errors;
        }
    };

    let mut hit = false;
    for target in targets.iter().filter(|t| select.is_none_or(|uid| uid == t.uid)) {
        hit = true;
        if enable && !target.supported {
            continue;
        }
        if let Err(code) = set_hdr(target.adapter, target.id, enable) {
            errors.push(format!(
                "{}: turning hdr {} failed: error {code}",
                target.name,
                if enable { "on" } else { "off" }
            ));
        }
    }
    if !hit && let Some(uid) = select {
        errors.push(format!("display {uid} is not connected"));
    }
    errors
}

pub fn listing() -> Vec<String> {
    match targets() {
        Ok(targets) if targets.is_empty() => vec!["(none)".to_string()],
        Ok(targets) => targets
            .iter()
            .map(|target| format!("{} - {}", target.uid, target.name))
            .collect(),
        Err(code) => vec![format!("(enumeration failed, error {code})")],
    }
}
