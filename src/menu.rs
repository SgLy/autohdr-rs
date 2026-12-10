use std::collections::HashMap;
use std::ffi::{OsStr, OsString, c_void};
use std::mem::{size_of, zeroed};
use std::path::Path;

use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_HIDEREADONLY, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST,
    OPENFILENAMEW,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, DestroyWindow, GetCursorPos, MessageBoxW,
    PostMessageW, SetForegroundWindow, TrackPopupMenu,
};

use crate::config::Rule;
use crate::lang::Strings;
use crate::{app, autostart, display, lang, process, tray, version, win};

type MenuHandle = *mut c_void;

const MF_STRING: u32 = 0;
const MF_POPUP: u32 = 0x10;
const MF_SEPARATOR: u32 = 0x800;
const MF_CHECKED: u32 = 0x8;
const MF_GRAYED: u32 = 0x1;

const TPM_RETURNCMD: u32 = 0x100;
const TPM_RIGHTBUTTON: u32 = 2;

const WM_NULL: u32 = 0;
const MB_YESNO: u32 = 4;
const MB_ICONQUESTION: u32 = 0x20;
const MB_SETFOREGROUND: u32 = 0x1_0000;
const IDYES: i32 = 6;

const SW_SHOWNORMAL: i32 = 1;

const ID_BASE: u32 = 100;
const MAX_LISTED: usize = 30;

#[derive(Clone)]
enum Action {
    HdrAll(bool),
    HdrDisplay(u64, bool),
    Add { name: String, display: Option<u64> },
    Browse { display: Option<u64> },
    Remove { name: String, display: Option<u64> },
    Language(&'static str),
    Autostart,
    OpenConfig,
    Reload,
    Homepage,
    Quit,
}

struct Menu {
    root: MenuHandle,
    actions: Vec<Action>,
}

impl Menu {
    fn new() -> Self {
        Self {
            root: unsafe { CreatePopupMenu() },
            actions: Vec::new(),
        }
    }

    fn submenu(&mut self, parent: MenuHandle, label: &str) -> MenuHandle {
        unsafe {
            let child = CreatePopupMenu();
            AppendMenuW(
                parent,
                MF_POPUP | MF_STRING,
                child as usize,
                win::wide(label).as_ptr(),
            );
            child
        }
    }

    fn item(&mut self, parent: MenuHandle, label: &str, checked: bool, action: Action) {
        let flags = MF_STRING | if checked { MF_CHECKED } else { 0 };
        let id = ID_BASE + self.actions.len() as u32;
        self.actions.push(action);
        unsafe { AppendMenuW(parent, flags, id as usize, win::wide(label).as_ptr()) };
    }

    fn choice(&mut self, parent: MenuHandle, label: &str, enabled: bool, action: Action) {
        self.checked(parent, label, false, enabled, action);
    }

    fn checked(
        &mut self,
        parent: MenuHandle,
        label: &str,
        checked: bool,
        enabled: bool,
        action: Action,
    ) {
        if enabled {
            self.item(parent, label, checked, action);
        } else {
            self.disabled(parent, label);
        }
    }

    fn disabled(&mut self, parent: MenuHandle, label: &str) {
        unsafe { AppendMenuW(parent, MF_STRING | MF_GRAYED, 0, win::wide(label).as_ptr()) };
    }

    fn separator(&mut self, parent: MenuHandle) {
        unsafe { AppendMenuW(parent, MF_SEPARATOR, 0, std::ptr::null()) };
    }

    fn action(&self, id: u32) -> Option<Action> {
        id.checked_sub(ID_BASE)
            .and_then(|index| self.actions.get(index as usize))
            .cloned()
    }
}

impl Drop for Menu {
    fn drop(&mut self) {
        if !self.root.is_null() {
            unsafe { DestroyMenu(self.root) };
        }
    }
}

pub fn show(window: HWND) {
    let strings = app::get().actual_language();
    let menu = build(strings);
    if menu.root.is_null() {
        return;
    }

    let mut point = POINT { x: 0, y: 0 };
    unsafe {
        GetCursorPos(&mut point);
        SetForegroundWindow(window);
        let chosen = TrackPopupMenu(
            menu.root,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            0,
            window,
            std::ptr::null(),
        );
        PostMessageW(window, WM_NULL, 0, 0);
        if let Some(action) = menu.action(chosen as u32) {
            run(window, action, strings);
        }
    }
}

fn build(t: &'static Strings) -> Menu {
    let mut menu = Menu::new();
    let (rules, language, autostart_result) = {
        let state = app::get();
        (
            state.rules.clone(),
            state.selected_language,
            autostart::is_enabled(&state.exe),
        )
    };
    let autostart_on = match autostart_result {
        Ok(enabled) => enabled,
        Err(code) => {
            app::get().warn(format!("checking autostart failed: error {code}"));
            false
        }
    };
    let (targets, target_error) = enumerate(display::targets(), "enumerating displays");
    let labels: HashMap<u64, String> = targets
        .iter()
        .map(|target| (target.uid, target.name.clone()))
        .collect();

    let (supported, enabled) = targets
        .iter()
        .filter(|target| target.supported)
        .fold((0usize, 0usize), |(count, on), target| {
            (count + 1, on + usize::from(target.enabled))
        });
    let all_on = supported > 0 && enabled == supported;
    let any_on = enabled > 0;

    menu.disabled(menu.root, t.section_switch);
    let all = menu.submenu(menu.root, t.all_displays);
    menu.choice(
        all,
        t.turn_on,
        target_error.is_none() && !all_on,
        Action::HdrAll(true),
    );
    menu.choice(
        all,
        t.turn_off,
        target_error.is_none() && any_on,
        Action::HdrAll(false),
    );

    for target in &targets {
        menu.checked(
            menu.root,
            &target.name,
            target.enabled,
            target.supported,
            Action::HdrDisplay(target.uid, !target.enabled),
        );
    }
    if let Some(error) = &target_error {
        menu.disabled(menu.root, error);
    }

    menu.separator(menu.root);
    menu.disabled(menu.root, t.section_programs);

    let (running, process_error) = enumerate(process::windowed_names(), "enumerating processes");
    let add = menu.submenu(menu.root, t.add_to);
    let all_scope = menu.submenu(add, t.all_displays);
    add_choices(
        &mut menu,
        all_scope,
        t,
        None,
        &running,
        &rules,
        process_error.as_deref(),
    );
    for target in &targets {
        let display = menu.submenu(add, &target.name);
        add_choices(
            &mut menu,
            display,
            t,
            Some(target.uid),
            &running,
            &rules,
            process_error.as_deref(),
        );
    }

    let remove = menu.submenu(menu.root, t.remove);
    if rules.is_empty() {
        menu.disabled(remove, t.none_configured);
    }
    for rule in &rules {
        let detail_label = match rule.display {
            None => t.all_displays.to_string(),
            Some(uid) => match labels.get(&uid) {
                Some(name) => name.clone(),
                None => uid.to_string(),
            },
        };
        menu.item(
            remove,
            &detail(t.detail_format, &rule.name, &detail_label),
            false,
            Action::Remove {
                name: rule.name.clone(),
                display: rule.display,
            },
        );
    }

    menu.separator(menu.root);
    menu.item(menu.root, t.autostart, autostart_on, Action::Autostart);

    let languages = menu.submenu(menu.root, t.language);
    menu.item(
        languages,
        t.follow_system,
        language == lang::DEFAULT,
        Action::Language(lang::DEFAULT),
    );
    for strings in lang::LANGUAGES {
        menu.item(
            languages,
            strings.name,
            language == strings.code,
            Action::Language(strings.code),
        );
    }

    menu.item(menu.root, t.open_config, false, Action::OpenConfig);
    menu.item(menu.root, t.reload_config, false, Action::Reload);
    menu.separator(menu.root);
    menu.item(menu.root, version::LABEL, false, Action::Homepage);
    menu.item(menu.root, t.quit, false, Action::Quit);
    menu
}

fn enumerate<T>(result: Result<Vec<T>, u32>, operation: &str) -> (Vec<T>, Option<String>) {
    match result {
        Ok(items) => (items, None),
        Err(code) => {
            let error = format!("{operation} failed: error {code}");
            app::get().warn(error.clone());
            (Vec::new(), Some(error))
        }
    }
}

fn detail(format: &str, name: &str, value: &str) -> String {
    format
        .replacen("{}", name, 1)
        .replacen("{}", value, 1)
}

fn add_choices(
    menu: &mut Menu,
    into: MenuHandle,
    t: &'static Strings,
    display: Option<u64>,
    running: &[OsString],
    rules: &[Rule],
    error: Option<&str>,
) {
    if let Some(error) = error {
        menu.disabled(into, error);
    } else if running.is_empty() {
        menu.disabled(into, t.none_running);
    }
    for name in running.iter().take(MAX_LISTED) {
        let label = name.to_string_lossy().into_owned();
        let key = process::key(name.as_os_str());
        let configured = rules
            .iter()
            .any(|rule| rule.key() == key && rule.display == display);
        if configured {
            menu.disabled(into, &label);
        } else {
            menu.item(
                into,
                &label,
                false,
                Action::Add {
                    name: label.clone(),
                    display,
                },
            );
        }
    }
    if running.len() > MAX_LISTED {
        menu.disabled(into, &t.more.replace("{}", &(running.len() - MAX_LISTED).to_string()));
    }
    menu.separator(into);
    menu.item(into, t.browse, false, Action::Browse { display });
}

fn run(window: HWND, action: Action, t: &'static Strings) {
    match action {
        Action::HdrAll(enable) => apply_hdr(window, None, enable),
        Action::HdrDisplay(uid, enable) => apply_hdr(window, Some(uid), enable),
        Action::Add { name, display } => {
            add_rule(&name, display);
            tray::refresh(window);
        }
        Action::Browse { display } => {
            if let Some(name) = pick_program(window, t) {
                add_rule(&name, display);
                tray::refresh(window);
            }
        }
        Action::Remove { name, display } => {
            if confirm_remove(window, t, &name) {
                remove_rule(&name, display);
                tray::refresh(window);
            }
        }
        Action::Language(code) => {
            app::get().set_language(code);
            tray::refresh(window);
        }
        Action::Autostart => {
            let exe = app::get().exe.clone();
            let enabled = match autostart::is_enabled(&exe) {
                Ok(enabled) => enabled,
                Err(code) => {
                    app::get().warn(format!("checking autostart failed: error {code}"));
                    false
                }
            };
            if let Err(code) = autostart::set_enabled(&exe, !enabled) {
                app::get().warn(format!("changing autostart failed: error {code}"));
            }
            tray::refresh(window);
        }
        Action::OpenConfig => open_config(window),
        Action::Reload => {
            app::get().reload();
            tray::refresh(window);
        }
        Action::Homepage => open_homepage(window),
        Action::Quit => unsafe { DestroyWindow(window); },
    }
}

fn apply_hdr(window: HWND, select: Option<u64>, enable: bool) {
    let mut errors = display::apply(select, enable);
    let (targets, error) = enumerate(display::targets(), "enumerating displays");
    errors.extend(error);
    let hdr = targets.iter().any(|target| target.enabled);
    {
        let mut state = app::get();
        state.hdr = hdr;
        state.errors = errors;
    }
    tray::refresh(window);
}

fn add_rule(name: &str, display: Option<u64>) {
    let name = process::stem(OsStr::new(name));
    if name.is_empty() {
        return;
    }
    let key = process::key(&name);
    let mut state = app::get();
    if state
        .rules
        .iter()
        .any(|rule| rule.key() == key && rule.display == display)
    {
        return;
    }
    state.rules.push(Rule {
        name: name.to_string_lossy().into_owned(),
        display,
    });
    state.persist();
}

fn remove_rule(name: &str, display: Option<u64>) {
    let key = process::key(OsStr::new(name));
    let mut state = app::get();
    state
        .rules
        .retain(|rule| !(rule.key() == key && rule.display == display));
    state.persist();
}

fn confirm_remove(window: HWND, t: &'static Strings, name: &str) -> bool {
    let text = win::wide(&t.confirm_remove.replace("{}", name));
    let title = win::wide(t.remove);
    unsafe {
        MessageBoxW(
            window,
            text.as_ptr(),
            title.as_ptr(),
            MB_YESNO | MB_ICONQUESTION | MB_SETFOREGROUND,
        ) == IDYES
    }
}

fn pick_program(window: HWND, t: &'static Strings) -> Option<String> {
    let mut buffer = [0u16; 1024];
    let filter = filter(&[(t.filter_programs, "*.exe"), (t.filter_all, "*.*")]);
    let title = win::wide(t.browse_title);

    let mut dialog: OPENFILENAMEW = unsafe { zeroed() };
    dialog.lStructSize = size_of::<OPENFILENAMEW>() as u32;
    dialog.hwndOwner = window;
    dialog.lpstrFilter = filter.as_ptr();
    dialog.lpstrFile = buffer.as_mut_ptr();
    dialog.nMaxFile = buffer.len() as u32;
    dialog.lpstrTitle = title.as_ptr();
    dialog.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_HIDEREADONLY;

    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        return None;
    }
    let path = win::from_wide(&buffer);
    let file = Path::new(&path).file_name()?;
    Some(process::stem(file).to_string_lossy().into_owned())
}

fn filter(pairs: &[(&str, &str)]) -> Vec<u16> {
    let mut out = Vec::new();
    for (label, pattern) in pairs {
        out.extend(format!("{label}\0{pattern}\0").encode_utf16());
    }
    out.push(0);
    out
}

fn open_homepage(window: HWND) {
    let url = win::wide(version::REPOSITORY);
    let opened = unsafe {
        ShellExecuteW(
            window,
            std::ptr::null(),
            url.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    let code = opened as usize;
    if code <= 32 {
        app::get().warn(format!("opening {} failed: error {code}", version::REPOSITORY));
    }
}

fn open_config(window: HWND) {
    let path = app::get().config.to_string_lossy().into_owned();
    let file = win::wide(&path);
    let verb = win::wide("open");
    let opened = unsafe {
        ShellExecuteW(
            window,
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if opened as usize <= 32 {
        let editor = win::wide("notepad.exe");
        let argument = win::wide(&format!("\"{path}\""));
        let fallback = unsafe {
            ShellExecuteW(
                window,
                std::ptr::null(),
                editor.as_ptr(),
                argument.as_ptr(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        let code = fallback as usize;
        if code <= 32 {
            app::get().warn(format!("opening config with notepad failed: error {code}"));
        }
    }
}
