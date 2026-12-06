use windows_sys::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};

pub const DEFAULT: &str = "default";

pub struct Strings {
    pub code: &'static str,
    pub name: &'static str,

    pub section_switch: &'static str,
    pub section_programs: &'static str,
    pub detail_format: &'static str,
    pub turn_on: &'static str,
    pub turn_off: &'static str,
    pub on: &'static str,
    pub off: &'static str,

    pub add_to: &'static str,
    pub remove: &'static str,
    pub browse: &'static str,
    pub browse_title: &'static str,
    pub filter_programs: &'static str,
    pub filter_all: &'static str,
    pub all_displays: &'static str,
    pub none_running: &'static str,
    pub none_configured: &'static str,
    pub more: &'static str,

    pub language: &'static str,
    pub follow_system: &'static str,
    pub autostart: &'static str,
    pub open_config: &'static str,
    pub reload_config: &'static str,
    pub quit: &'static str,

    pub confirm_remove: &'static str,

    pub hdr_label: &'static str,
    pub running: &'static str,
    pub warnings: &'static str,
}

include!(concat!(env!("OUT_DIR"), "/languages.rs"));

pub fn resolve(code: &str) -> Option<&'static Strings> {
    let code = code.trim();
    if code.is_empty() {
        return None;
    }
    LANGUAGES
        .iter()
        .find(|strings| strings.code.eq_ignore_ascii_case(code))
        .or_else(|| {
            let primary = code
                .split(['-', '_'])
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase();
            LANGUAGES.iter().find(|strings| {
                let lower = strings.code.to_ascii_lowercase();
                lower == primary || lower.starts_with(&format!("{primary}-"))
            })
        })
}

pub struct LanguageChoice {
    pub code: &'static str,
    pub warning: Option<String>,
}

pub fn setting(value: Option<&str>) -> LanguageChoice {
    match value.map(str::trim) {
        None | Some("") => LanguageChoice {
            code: DEFAULT,
            warning: None,
        },
        Some(value) if value.eq_ignore_ascii_case(DEFAULT) => LanguageChoice {
            code: DEFAULT,
            warning: None,
        },
        Some(value) => match resolve(value) {
            Some(strings) => LanguageChoice {
                code: strings.code,
                warning: None,
            },
            None => LanguageChoice {
                code: DEFAULT,
                warning: Some(format!("unknown language `{value}`")),
            },
        },
    }
}

pub fn resolve_language(code: &str) -> &'static Strings {
    resolve(code).unwrap_or_else(detect)
}

pub fn listing() -> Vec<String> {
    let mut entries = vec![format!("{DEFAULT} - Follow system")];
    entries.extend(
        LANGUAGES
            .iter()
            .map(|strings| format!("{} - {}", strings.code, strings.name)),
    );
    entries
}

pub fn detect() -> &'static Strings {
    let mut count = 0u32;
    let mut size = 0u32;
    unsafe {
        GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut count,
            std::ptr::null_mut(),
            &mut size,
        );
    }
    if size == 0 {
        return english();
    }
    let mut buffer = vec![0u16; size as usize];
    let ok = unsafe {
        GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut count,
            buffer.as_mut_ptr(),
            &mut size,
        )
    };
    if ok == 0 {
        return english();
    }
    for chunk in buffer.split(|&unit| unit == 0) {
        if chunk.is_empty() {
            continue;
        }
        let name = String::from_utf16_lossy(chunk);
        if let Some(strings) = resolve(&name) {
            return strings;
        }
    }
    english()
}

// build.rs requires lang/en.toml, so there is always a fallback entry.
fn english() -> &'static Strings {
    LANGUAGES
        .iter()
        .find(|strings| strings.code.eq_ignore_ascii_case("en"))
        .unwrap_or(&LANGUAGES[0])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn resolves_codes() {
        assert_eq!(resolve("zh-CN").unwrap().code, "zh-CN");
        assert_eq!(resolve("ZH-cn").unwrap().code, "zh-CN");
        assert_eq!(resolve("zh").unwrap().code, "zh-CN");
        assert_eq!(resolve("zh-Hans").unwrap().code, "zh-CN");
        assert_eq!(resolve("en-US").unwrap().code, "en");
        assert_eq!(resolve("xx").map(|s| s.code), None);
        assert_eq!(resolve("").map(|s| s.code), None);
    }

    #[test]
    fn languages_are_unique_and_complete() {
        let mut codes = HashSet::new();
        for strings in LANGUAGES {
            assert!(codes.insert(strings.code), "duplicate code {}", strings.code);
            assert!(!strings.name.is_empty(), "{} has no name", strings.code);
            assert!(strings.code != DEFAULT, "{} is reserved", DEFAULT);
            assert!(strings.more.contains("{}"), "{}: more needs a placeholder", strings.code);
            assert!(
                strings.confirm_remove.contains("{}"),
                "{}: confirm_remove needs a placeholder",
                strings.code
            );
            assert!(
                strings.warnings.contains("{}"),
                "{}: warnings needs a placeholder",
                strings.code
            );
        }
        assert!(codes.contains("en"), "en is the reference language");
    }

    #[test]
    fn fallback_is_stable() {
        assert_eq!(english().code, "en");
    }
}
