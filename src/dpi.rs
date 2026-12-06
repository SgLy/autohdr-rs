//! Process DPI awareness.
//!
//! DWM bitmap-stretches DPI-unaware processes, blurring tray menu text at non-100% scaling.
//! Per-Monitor V2 requires 1703 or later; earlier systems fall back through older awareness modes.

use windows_sys::Win32::Foundation::S_OK;
use windows_sys::Win32::UI::HiDpi::{
    SetProcessDpiAwareness, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, PROCESS_PER_MONITOR_DPI_AWARE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SetProcessDPIAware;

/// Declares the process Per-Monitor V2 aware. Must be called before any window is created.
pub fn init() {
    unsafe {
        if SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) != 0 {
            return;
        }
        if SetProcessDpiAwareness(PROCESS_PER_MONITOR_DPI_AWARE) == S_OK {
            return;
        }
        SetProcessDPIAware();
    }
}
