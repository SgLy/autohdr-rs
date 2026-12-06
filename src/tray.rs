use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};

use windows_sys::Win32::Foundation::{GetLastError, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{Shell_NotifyIconW, NOTIFYICONDATAW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateIconFromResourceEx, CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW,
    PostQuitMessage, RegisterClassExW, RegisterWindowMessageW, TranslateMessage, UnregisterClassW,
    MSG, WNDCLASSEXW,
};

use crate::win::wide;
use crate::{app, menu, theme};

pub const WM_REFRESH: u32 = 0x8000 + 2;
const WM_TRAY: u32 = 0x8000 + 1;

const WM_DESTROY: u32 = 0x0002;
const WM_SETTINGCHANGE: u32 = 0x001A;
const WM_CONTEXTMENU: u32 = 0x007B;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_RBUTTONUP: u32 = 0x0205;

const NIM_ADD: u32 = 0;
const NIM_MODIFY: u32 = 1;
const NIM_DELETE: u32 = 2;
const NIF_MESSAGE: u32 = 1;
const NIF_ICON: u32 = 2;
const NIF_TIP: u32 = 4;

static ICON_ON: AtomicIsize = AtomicIsize::new(0);
static ICON_OFF: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

pub fn run() -> i32 {
    theme::init();
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let icon_on = make_icon(true);
        let icon_off = make_icon(false);
        if icon_on.is_null() || icon_off.is_null() {
            app::get().warn("creating tray icons failed");
        }
        ICON_ON.store(icon_on as isize, Ordering::Relaxed);
        ICON_OFF.store(icon_off as isize, Ordering::Relaxed);
        TASKBAR_CREATED.store(
            RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
            Ordering::Relaxed,
        );

        let class = wide("autohdr_tray");
        let window_class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(window_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: icon_on,
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class.as_ptr(),
            hIconSm: icon_on,
        };
        if RegisterClassExW(&window_class) == 0 {
            let error = GetLastError();
            app::get().warn(format!(
                "registering the tray window class failed with error {error}"
            ));
            return 1;
        }

        let window = CreateWindowExW(
            0,
            class.as_ptr(),
            wide("autohdr").as_ptr(),
            0,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            instance,
            null_mut(),
        );
        if window.is_null() {
            let error = GetLastError();
            app::get().warn(format!(
                "creating the tray window failed with error {error}"
            ));
            return 1;
        }

        theme::apply(window);
        add_icon(window);
        crate::watcher::spawn(window as usize);
        refresh(window);

        let mut msg: MSG = zeroed();
        let code = loop {
            match GetMessageW(&mut msg, null_mut(), 0, 0) {
                status if status > 0 => {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                0 => break msg.wParam as i32,
                _ => {
                    let error = GetLastError();
                    app::get().warn(format!("getting a message failed with error {error}"));
                    break 1;
                }
            }
        };
        UnregisterClassW(class.as_ptr(), instance);
        code
    }
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        let taskbar_created = TASKBAR_CREATED.load(Ordering::Relaxed);
        if taskbar_created != 0 && message == taskbar_created {
            add_icon(window);
            refresh(window);
            return 0;
        }
        match message {
            WM_TRAY => {
                if matches!(
                    lparam as u32,
                    WM_RBUTTONUP | WM_CONTEXTMENU | WM_LBUTTONUP
                ) {
                    menu::show(window);
                }
                0
            }
            WM_REFRESH => {
                refresh(window);
                0
            }
            WM_SETTINGCHANGE => {
                theme::handle_setting_change(window, lparam);
                0
            }
            WM_DESTROY => {
                remove_icon(window);
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(window, message, wparam, lparam),
        }
    }
}

fn icon_data(window: HWND, icon: isize, tip: &str) -> NOTIFYICONDATAW {
    let mut data: NOTIFYICONDATAW = unsafe { zeroed() };
    data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = window;
    data.uID = 1;
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    data.uCallbackMessage = WM_TRAY;
    data.hIcon = icon as *mut c_void;
    let room = data.szTip.len() - 1;
    for (slot, unit) in data.szTip[..room].iter_mut().zip(tip.encode_utf16()) {
        *slot = unit;
    }
    data
}

fn add_icon(window: HWND) {
    let data = icon_data(window, current_icon(), &tooltip());
    if unsafe { Shell_NotifyIconW(NIM_ADD, &data) } == 0 {
        app::get().warn("adding tray icon failed");
    }
}

fn remove_icon(window: HWND) {
    let mut data: NOTIFYICONDATAW = unsafe { zeroed() };
    data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = window;
    data.uID = 1;
    unsafe { Shell_NotifyIconW(NIM_DELETE, &data) };
}

pub fn refresh(window: HWND) {
    let mut data = icon_data(window, current_icon(), &tooltip());
    data.uFlags = NIF_ICON | NIF_TIP;
    if unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) } == 0 {
        app::get().warn("updating tray icon failed");
        add_icon(window);
    }
}

fn current_icon() -> isize {
    if app::get().hdr {
        ICON_ON.load(Ordering::Relaxed)
    } else {
        ICON_OFF.load(Ordering::Relaxed)
    }
}

fn tooltip() -> String {
    let state = app::get();
    let t = state.actual_language();
    let mut text = format!(
        "AutoHDR - {} {}, {}/{} {}",
        t.hdr_label,
        if state.hdr { t.on } else { t.off },
        state.matched,
        state.rules.len(),
        t.running
    );
    if !state.warnings.is_empty() {
        text.push_str(", ");
        text.push_str(&t.warnings.replace("{}", &state.warnings.len().to_string()));
    }
    if let Some(last) = state.errors.last() {
        text.push_str(" - ");
        text.push_str(last);
    }
    text
}

const ICON_SIZE: usize = 32;
const MASK_STRIDE: usize = ICON_SIZE.div_ceil(32) * 4;

fn make_icon(enabled: bool) -> *mut c_void {
    let background = [0x30u8, 0x23, 0x1b];
    let foreground = if enabled {
        [0x6b, 0xcf, 0xff]
    } else {
        [0x76, 0x66, 0x5b]
    };

    let mut mask = [0u8; MASK_STRIDE * ICON_SIZE];
    let mut pixels = Vec::with_capacity(ICON_SIZE * ICON_SIZE * 4);
    for y in (0..ICON_SIZE).rev() {
        for x in 0..ICON_SIZE {
            let mut sum = [0f32; 3];
            let mut covered = 0f32;
            for (dx, dy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                let px = x as f32 + dx;
                let py = y as f32 + dy;
                let color = if inside_dot(px, py) {
                    Some(foreground)
                } else if inside_tile(px, py) {
                    Some(background)
                } else {
                    None
                };
                if let Some(color) = color {
                    for channel in 0..3 {
                        sum[channel] += color[channel] as f32;
                    }
                    covered += 1.0;
                }
            }
            if covered == 0.0 {
                pixels.extend_from_slice(&[0, 0, 0, 0]);
            } else {
                pixels.extend_from_slice(&[
                    (sum[0] / covered) as u8,
                    (sum[1] / covered) as u8,
                    (sum[2] / covered) as u8,
                    (covered * 255.0 / 4.0) as u8,
                ]);
            }
            if covered < 2.0 {
                mask[y * MASK_STRIDE + x / 8] |= 0x80 >> (x % 8);
            }
        }
    }

    let mut dib = Vec::with_capacity(40 + pixels.len() + mask.len());
    dib.extend_from_slice(&40u32.to_le_bytes());
    dib.extend_from_slice(&(ICON_SIZE as i32).to_le_bytes());
    dib.extend_from_slice(&((ICON_SIZE * 2) as i32).to_le_bytes());
    dib.extend_from_slice(&1u16.to_le_bytes());
    dib.extend_from_slice(&32u16.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());
    dib.extend_from_slice(&((ICON_SIZE * ICON_SIZE * 4) as u32).to_le_bytes());
    dib.extend_from_slice(&[0u8; 16]);
    dib.extend_from_slice(&pixels);
    dib.extend_from_slice(&mask);

    unsafe {
        CreateIconFromResourceEx(
            dib.as_ptr(),
            dib.len() as u32,
            1,
            0x0003_0000,
            ICON_SIZE as i32,
            ICON_SIZE as i32,
            0,
        )
    }
}

fn inside_tile(x: f32, y: f32) -> bool {
    let (half, radius) = (14.0f32, 7.0f32);
    let qx = (x - 16.0).abs() - (half - radius);
    let qy = (y - 16.0).abs() - (half - radius);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0) - radius <= 0.0
}

fn inside_dot(x: f32, y: f32) -> bool {
    let (dx, dy) = (x - 16.0, y - 16.0);
    dx * dx + dy * dy <= 6.2 * 6.2
}
