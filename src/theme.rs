//! Follow the system light/dark theme for native Win32 menus.
//!
//! Ported from tao 0.37.1's `src/platform_impl/windows/dark_mode.rs`
//! (Apache-2.0, Copyright 2021-2023 Tauri Programme within The Commons Conservancy,
//! <https://github.com/tauri-apps/tao>).
//!
//! Classic popup menu colors depend on undocumented exports from uxtheme.

use std::ffi::c_void;
use std::mem::{size_of, transmute_copy};
use std::ptr::null_mut;
use std::sync::LazyLock;

use windows_sys::Win32::Foundation::{ERROR_SUCCESS, HMODULE, HWND, LPARAM};
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Threading::GetCurrentProcess;
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows_sys::Win32::UI::Accessibility::{HIGHCONTRASTW, HCF_HIGHCONTRASTON};
use windows_sys::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETHIGHCONTRAST};

use crate::win::wide;

/// Build 1903+ uses `SetPreferredAppMode`; 1809 uses `AllowDarkModeForApp`.
const APP_MODE_ORDINAL: u16 = 135;
const SET_PREFERRED_APP_MODE_BUILD: u32 = 18362;
const REFRESH_POLICY_STATE_ORDINAL: u16 = 104;
const APPS_USE_DARK_MODE_ORDINAL: u16 = 132;
const ALLOW_WINDOW_ORDINAL: u16 = 133;

const PERSONALIZE_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";
const APPS_USE_LIGHT_THEME: &str = "AppsUseLightTheme";

static UXTHEME: LazyLock<Uxtheme> = LazyLock::new(Uxtheme::load);

/// Enables process-wide dark mode. Must be called before any window is created.
pub fn init() {
    UXTHEME.allow_app(true);
    UXTHEME.refresh_policy_state();
}

/// Draws a window and its owned popup menus with the current system theme.
pub fn apply(window: HWND) {
    UXTHEME.allow_window(window, UXTHEME.is_dark());
}

/// Handles `WM_SETTINGCHANGE`: reapplies the theme after a light/dark switch.
pub fn handle_setting_change(window: HWND, lparam: LPARAM) {
    if !is_immersive_color_set(lparam) {
        return;
    }
    UXTHEME.refresh_policy_state();
    apply(window);
}

#[repr(C)]
#[derive(Clone, Copy)]
enum PreferredAppMode {
    Default,
    AllowDark,
}

enum AppMode {
    Legacy(unsafe extern "system" fn(bool) -> bool),
    Preferred(unsafe extern "system" fn(PreferredAppMode) -> PreferredAppMode),
}

#[derive(Default)]
struct Uxtheme {
    app_mode: Option<AppMode>,
    allow_window: Option<unsafe extern "system" fn(HWND, bool) -> bool>,
    should_apps_use_dark_mode: Option<unsafe extern "system" fn() -> bool>,
    refresh_policy_state: Option<unsafe extern "system" fn()>,
}

impl Uxtheme {
    fn load() -> Self {
        let module = unsafe { LoadLibraryW(wide("uxtheme.dll").as_ptr()) };
        if module.is_null() {
            return Self::default();
        }
        Self {
            app_mode: app_mode(module),
            allow_window: exports(module, ALLOW_WINDOW_ORDINAL),
            should_apps_use_dark_mode: exports(module, APPS_USE_DARK_MODE_ORDINAL),
            refresh_policy_state: exports(module, REFRESH_POLICY_STATE_ORDINAL),
        }
    }

    fn allow_app(&self, dark: bool) {
        let mode = if dark {
            PreferredAppMode::AllowDark
        } else {
            PreferredAppMode::Default
        };
        match self.app_mode {
            Some(AppMode::Legacy(allow)) => {
                unsafe { allow(dark) };
            }
            Some(AppMode::Preferred(set)) => {
                unsafe { set(mode) };
            }
            None => {}
        }
    }

    fn allow_window(&self, window: HWND, dark: bool) {
        if let Some(allow) = self.allow_window {
            unsafe { allow(window, dark) };
        }
    }

    fn refresh_policy_state(&self) {
        if let Some(refresh) = self.refresh_policy_state {
            unsafe { refresh() };
        }
    }

    fn is_dark(&self) -> bool {
        self.apps_are_dark() && !high_contrast()
    }

    /// `ShouldAppsUseDarkMode` may return a stale value on Windows 11; the registry is more reliable.
    fn apps_are_dark(&self) -> bool {
        match apps_use_light_theme() {
            Some(light) => !light,
            None => self
                .should_apps_use_dark_mode
                .is_some_and(|should| unsafe { should() }),
        }
    }
}

/// Loads an undocumented uxtheme export; returns `None` when this Windows version lacks it.
fn exports<T: Copy>(module: HMODULE, ordinal: u16) -> Option<T> {
    let entry = unsafe { GetProcAddress(module, ordinal as usize as *const u8) }?;
    Some(unsafe { transmute_copy(&entry) })
}

fn app_mode(module: HMODULE) -> Option<AppMode> {
    if build_number() >= SET_PREFERRED_APP_MODE_BUILD {
        exports(module, APP_MODE_ORDINAL).map(AppMode::Preferred)
    } else {
        exports(module, APP_MODE_ORDINAL).map(AppMode::Legacy)
    }
}

// Source: win32-darkmode's `RtlGetNtVersionNumbers` approach (MIT, Copyright (c) 2019 Richard Yu,
// <https://github.com/ysc3839/win32-darkmode>).
fn build_number() -> u32 {
    type RtlGetNtVersionNumbers = unsafe extern "system" fn(*mut u32, *mut u32, *mut u32);

    let ntdll = unsafe { GetModuleHandleW(wide("ntdll.dll").as_ptr()) };
    let name = c"RtlGetNtVersionNumbers".as_ptr() as *const u8;
    let Some(entry) = (unsafe { GetProcAddress(ntdll, name) }) else {
        return 0;
    };
    let version: RtlGetNtVersionNumbers = unsafe { transmute_copy(&entry) };
    let (mut major, mut minor, mut build) = (0, 0, 0);
    unsafe { version(&mut major, &mut minor, &mut build) };
    build & !0xF000_0000
}

fn apps_use_light_theme() -> Option<bool> {
    let mut light = 0u32;
    let mut size = size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(PERSONALIZE_KEY).as_ptr(),
            wide(APPS_USE_LIGHT_THEME).as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            &mut light as *mut u32 as *mut c_void,
            &mut size,
        )
    };
    (status == ERROR_SUCCESS).then_some(light != 0)
}

fn high_contrast() -> bool {
    let mut contrast = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.cbSize,
            &mut contrast as *mut HIGHCONTRASTW as *mut c_void,
            0,
        )
    };
    ok != 0 && contrast.dwFlags & HCF_HIGHCONTRASTON != 0
}

// Source: win32-darkmode's `IsColorSchemeChangeMessage` (MIT, Copyright (c) 2019 Richard Yu,
// <https://github.com/ysc3839/win32-darkmode>).
fn is_immersive_color_set(lparam: LPARAM) -> bool {
    if lparam == 0 {
        return false;
    }
    let mut buffer = [0u16; 128];
    let mut read = 0usize;
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            lparam as *const c_void,
            buffer.as_mut_ptr() as *mut c_void,
            buffer.len() * size_of::<u16>(),
            &mut read,
        )
    };
    if ok == 0 {
        return false;
    }
    let units = read / size_of::<u16>();
    let end = buffer[..units]
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(units);
    let name = wide("ImmersiveColorSet");
    buffer[..end] == name[..name.len() - 1]
}
