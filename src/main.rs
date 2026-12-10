#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod autostart;
mod config;
mod display;
mod dpi;
mod lang;
mod menu;
mod process;
mod theme;
mod tray;
mod version;
mod watcher;
mod win;

use std::ffi::c_void;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, SetLastError, ERROR_ALREADY_EXISTS,
};
use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
use windows_sys::Win32::System::Threading::CreateMutexW;

use app::State;

#[derive(Default)]
struct Options {
    config: Option<PathBuf>,
    verify: bool,
    help: bool,
    version: bool,
}

fn main() {
    dpi::init();

    let options = match parse_args() {
        Ok(options) => options,
        Err(err) => {
            attach_console();
            eprintln!("{err}\n");
            print_help();
            std::process::exit(2);
        }
    };

    if options.version {
        attach_console();
        println!("{}", version::LABEL);
        return;
    }

    let exe = match win::exe_path() {
        Ok(path) => path,
        Err(code) => {
            attach_console();
            eprintln!("cannot determine executable path: error {code}");
            std::process::exit(3);
        }
    };
    let config = options.config.unwrap_or_else(|| config::default_path(&exe));

    if options.help {
        attach_console();
        print_help();
        return;
    }

    if options.verify {
        std::process::exit(verify(&config));
    }

    let _instance = match lock_instance() {
        Ok(Some(guard)) => guard,
        Ok(None) => return,
        Err(code) => {
            attach_console();
            eprintln!("cannot create the single-instance mutex: error {code}");
            std::process::exit(3);
        }
    };

    let mut warnings = Vec::new();
    let text = sync_config(&config, &mut warnings);
    let loaded = config::parse(&text).unwrap_or_else(|err| config::Loaded {
        rules: Vec::new(),
        language: None,
        warnings: vec![err],
    });
    warnings.extend(loaded.warnings);

    let choice = lang::setting(loaded.language.as_deref());
    if let Some(problem) = choice.warning {
        warnings.push(problem);
    }

    app::init(State {
        config,
        exe,
        rules: loaded.rules,
        selected_language: choice.code,
        warnings,
        errors: Vec::new(),
        matched: 0,
        hdr: false,
    });

    std::process::exit(tray::run());
}

fn sync_config(config: &Path, warnings: &mut Vec<String>) -> String {
    let existing = match std::fs::read_to_string(config) {
        Ok(text) => Some(text),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => {
            warnings.push(format!("reading {} failed: {err}", config.display()));
            return String::new();
        }
    };

    let language_block = config_blocks::language();
    let display_block = config_blocks::displays();
    let text = existing
        .clone()
        .unwrap_or_else(|| config::default_text(&language_block, &display_block));

    let text = config::ensure_language_key(&text, lang::DEFAULT);
    let text = config::sync(
        &text,
        &[
            (config::LANGUAGE_TAG, &language_block),
            (config::DISPLAY_TAG, &display_block),
        ],
    );

    if existing.as_deref() != Some(text.as_str())
        && let Err(err) = std::fs::write(config, &text)
    {
        warnings.push(format!("writing {} failed: {err}", config.display()));
    }
    text
}

mod config_blocks {
    use crate::{config, display, lang};

    pub fn language() -> String {
        config::tag_block(config::LANGUAGE_TAG, &lang::listing())
    }

    pub fn displays() -> String {
        config::tag_block(config::DISPLAY_TAG, &display::listing())
    }
}

fn verify(path: &Path) -> i32 {
    attach_console();
    println!("config: {}", path.display());

    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) => {
            println!("status: cannot read the file ({err})");
            return 1;
        }
    };
    let loaded = match config::parse(&text) {
        Ok(loaded) => loaded,
        Err(err) => {
            println!("status: parse error");
            println!("{err}");
            return 1;
        }
    };

    let choice = lang::setting(loaded.language.as_deref());
    let targets = display::targets();
    let mut problems = loaded.warnings;
    problems.extend(choice.warning);

    println!("status: ok");
    println!(
        "language: {} (interface: {})",
        choice.code,
        lang::resolve_language(choice.code).code
    );

    println!("programs: {}", loaded.rules.len());
    for (index, rule) in loaded.rules.iter().enumerate() {
        let position = index + 1;
        match rule.display {
            None => println!("  {position}. {} - every hdr capable display", rule.name),
            Some(uid) => match targets
                .as_ref()
                .ok()
                .and_then(|list| list.iter().find(|target| target.uid == uid))
            {
                Some(target) => println!("  {position}. {} - display {uid} ({})", rule.name, target.name),
                None => {
                    println!("  {position}. {} - display {uid} (not connected)", rule.name);
                    problems.push(format!("`{}` points at display {uid}, which is not connected", rule.name));
                }
            },
        }
    }

    match &targets {
        Ok(list) => {
            println!("displays: {}", list.len());
            for target in list {
                println!(
                    "  - {} ({}, {})",
                    target.uid,
                    target.name,
                    if target.supported { "hdr capable" } else { "sdr only" }
                );
            }
        }
        Err(code) => {
            println!("displays: enumeration failed (error {code})");
            problems.push(format!("enumerating displays failed with error {code}"));
        }
    }

    let languages = config::has_tag(&text, config::LANGUAGE_TAG);
    let displays = config::has_tag(&text, config::DISPLAY_TAG);
    println!(
        "tags: AvailableLanguages {}, AvailableDisplays {}",
        if languages { "present" } else { "missing (added on the next start)" },
        if displays { "present" } else { "missing (added on the next start)" }
    );
    if !languages {
        problems.push("<AvailableLanguages> is missing".to_string());
    }
    if !displays {
        problems.push("<AvailableDisplays> is missing".to_string());
    }

    if problems.is_empty() {
        println!("problems: none");
        0
    } else {
        println!("problems: {}", problems.len());
        for problem in &problems {
            println!("  - {problem}");
        }
        1
    }
}

fn parse_args() -> Result<Options, String> {
    let mut options = Options::default();
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("-c" | "--config") => {
                options.config = Some(PathBuf::from(args.next().ok_or("--config expects a path")?));
            }
            Some("verify-config" | "--verify-config") => options.verify = true,
            Some("-h" | "--help") => options.help = true,
            Some("-V" | "--version") => options.version = true,
            Some(other) => return Err(format!("unknown argument `{other}`")),
            None => return Err("arguments must be Unicode except config paths".to_string()),
        }
    }
    Ok(options)
}

fn print_help() {
    println!(
        "AutoHDR - switches Windows HDR while a program is running.

usage
  autohdr-rs.exe                      run in the tray, this is the normal mode
  autohdr-rs.exe verify-config        check the config file and report problems
  autohdr-rs.exe --help
  autohdr-rs.exe --version

options
  -c, --config <path>                 use another config file
  -V, --version                       print the version

The tray menu is the interface: it switches HDR, adds and removes programs,
lists the displays and chooses the language. The config file is next to the exe.
"
    );
}

struct InstanceGuard(*mut c_void);

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

fn lock_instance() -> Result<Option<InstanceGuard>, u32> {
    let name = win::wide("Local\\autohdr-rs");
    unsafe { SetLastError(0) };
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if handle.is_null() {
        return Err(unsafe { GetLastError() });
    }
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe { CloseHandle(handle) };
        return Ok(None);
    }
    Ok(Some(InstanceGuard(handle)))
}

fn attach_console() {
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}
