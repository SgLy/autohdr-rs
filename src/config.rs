use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use toml_edit::{value, ArrayOfTables, DocumentMut, Item, Table};

use crate::lang::DEFAULT;
use crate::process;

#[derive(Clone, Debug)]
pub struct Rule {
    /// Process name as written in the config, spelling preserved.
    pub name: String,
    pub display: Option<u64>,
}

impl Rule {
    pub fn key(&self) -> OsString {
        process::key(OsStr::new(&self.name))
    }
}

pub struct Loaded {
    pub rules: Vec<Rule>,
    pub language: Option<String>,
    pub warnings: Vec<String>,
}

pub const LANGUAGE_TAG: &str = "AvailableLanguages";
pub const DISPLAY_TAG: &str = "AvailableDisplays";

const EXAMPLE: &str = r#"
# One [[program]] block describes one program. HDR is enabled while any process
# listed here is running, and disabled again once the last of them exits.
#
# The example below is commented out. Remove the leading `#` to enable it, or
# add programs from the tray menu.

# [[program]]
# exe = "Cyberpunk2077"  # process name, `.exe` optional, case insensitive
# display = 4352  # optional, one id from <AvailableDisplays>; omit for every display
"#;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileConfig {
    #[serde(default)]
    language: Option<String>,
    #[serde(default, rename = "program")]
    programs: Vec<Program>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Program {
    exe: String,
    #[serde(default)]
    display: Option<u64>,
}

pub fn default_path(exe: &Path) -> PathBuf {
    exe.parent()
        .unwrap_or(Path::new("."))
        .join("autohdr.toml")
}

pub fn default_text(language_block: &str, display_block: &str) -> String {
    format!("{language_block}\n{display_block}\nlanguage = \"{DEFAULT}\"\n{EXAMPLE}")
}

pub fn tag_block(tag: &str, entries: &[String]) -> String {
    let mut block = format!("# <{tag}>\n");
    for entry in entries {
        block.push_str("#   ");
        block.push_str(entry);
        block.push('\n');
    }
    block.push_str(&format!("# </{tag}>\n"));
    block
}

/// Tags live only in comments, so this rewrites raw text rather than the TOML document.
pub fn sync(text: &str, blocks: &[(&str, &str)]) -> String {
    let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    let mut missing: Vec<&str> = Vec::new();
    for (tag, block) in blocks {
        if !replace_region(&mut lines, tag, block) {
            missing.push(block);
        }
    }
    if !missing.is_empty() {
        let mut injected: Vec<String> = Vec::new();
        for (index, block) in missing.iter().enumerate() {
            if index > 0 {
                injected.push(String::new());
            }
            injected.extend(block.lines().map(str::to_string));
        }
        injected.push(String::new());
        lines.splice(0..0, injected);
    }
    lines.join("\n")
}

fn replace_region(lines: &mut Vec<String>, tag: &str, block: &str) -> bool {
    let Some(start) = lines.iter().position(|line| is_tag_line(line, tag, false)) else {
        return false;
    };
    let end = lines
        .iter()
        .enumerate()
        .skip(start + 1)
        .find(|(_, line)| is_tag_line(line, tag, true))
        .map(|(index, _)| index)
        .unwrap_or(start);

    let replacement: Vec<String> = block.lines().map(str::to_string).collect();
    lines.splice(start..=end, replacement);
    true
}

pub fn has_tag(text: &str, tag: &str) -> bool {
    text.lines().any(|line| is_tag_line(line, tag, false))
}

fn is_tag_line(line: &str, tag: &str, closing: bool) -> bool {
    let expected = tag_text(tag, closing);
    comment_tag(line).as_deref() == Some(expected.as_str())
}

fn tag_text(tag: &str, closing: bool) -> String {
    let slash = if closing { "/" } else { "" };
    compact(&format!("<{slash}{tag}>"))
}

fn comment_tag(line: &str) -> Option<String> {
    Some(compact(line.trim_start().strip_prefix('#')?))
}

fn compact(text: &str) -> String {
    text.chars()
        .filter(|character| !character.is_whitespace())
        .collect::<String>()
        .to_ascii_lowercase()
}

pub fn ensure_language_key(text: &str, value: &str) -> String {
    if declares_language(text) {
        text.to_string()
    } else {
        format!("language = \"{value}\"\n\n{text}")
    }
}

fn declares_language(text: &str) -> bool {
    text.lines().any(|line| {
        line.trim_start()
            .strip_prefix("language")
            .is_some_and(|rest| rest.trim_start().starts_with('='))
    })
}

pub fn load(path: &Path) -> Result<Loaded, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|err| format!("reading {} failed: {err}", path.display()))?;
    parse(&text).map_err(|err| format!("parsing {} failed: {err}", path.display()))
}

pub fn save(path: &Path, language: &str, rules: &[Rule]) -> Result<(), String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => return Err(format!("reading {} failed: {err}", path.display())),
    };
    let text = ensure_language_key(&text, language);
    let mut document: DocumentMut = text
        .parse()
        .map_err(|err| format!("{}: {err}", path.display()))?;
    if let Some(item) = document.get_mut("language") {
        let decor = match item {
            Item::Value(existing) => Some(existing.decor().clone()),
            _ => None,
        };
        let mut replacement = value(language);
        if let Some(decor) = decor
            && let Item::Value(replacement) = &mut replacement
        {
            *replacement.decor_mut() = decor;
        }
        *item = replacement;
    } else {
        document["language"] = value(language);
    }
    document["program"] = Item::ArrayOfTables(sync_programs(&mut document, rules)?);
    std::fs::write(path, document.to_string())
        .map_err(|err| format!("writing {} failed: {err}", path.display()))
}

fn sync_programs(document: &mut DocumentMut, rules: &[Rule]) -> Result<ArrayOfTables, String> {
    let mut existing = match document.remove("program") {
        Some(item) => item
            .into_array_of_tables()
            .map_err(|_| "`program` must be an array of tables".to_string())?,
        None => ArrayOfTables::new(),
    };

    let mut programs = ArrayOfTables::new();
    for rule in rules {
        let found = existing.iter().position(|table| matches_rule(table, rule));
        match found {
            Some(index) => programs.push(existing.remove(index)),
            None => {
                let mut table = Table::new();
                table.insert("exe", value(rule.name.as_str()));
                if let Some(uid) = rule.display {
                    table.insert("display", value(uid as i64));
                }
                table.decor_mut().set_prefix("\n");
                programs.push(table);
            }
        }
    }
    Ok(programs)
}

fn matches_rule(table: &Table, rule: &Rule) -> bool {
    let exe = table.get("exe").and_then(Item::as_str).unwrap_or_default();
    let display = table
        .get("display")
        .and_then(Item::as_integer)
        .map(|uid| uid as u64);
    process::key(OsStr::new(exe)) == rule.key() && display == rule.display
}

pub fn parse(text: &str) -> Result<Loaded, String> {
    let config: FileConfig = toml::from_str(text).map_err(|err| err.to_string())?;

    let mut rules = Vec::new();
    let mut warnings = Vec::new();
    for program in config.programs {
        let name = process::stem(OsStr::new(&program.exe))
            .to_string_lossy()
            .into_owned();
        if name.is_empty() {
            warnings.push("a [[program]] entry has an empty exe".to_string());
            continue;
        }
        let key = process::key(OsStr::new(&name));
        if rules
            .iter()
            .any(|rule: &Rule| rule.key() == key && rule.display == program.display)
        {
            warnings.push(format!("`{name}` is listed twice"));
            continue;
        }
        rules.push(Rule {
            name,
            display: program.display,
        });
    }
    Ok(Loaded {
        rules,
        language: config.language,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join("autohdr-rs-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::remove_file(&path).ok();
        path
    }

    fn rule(name: &str, display: Option<u64>) -> Rule {
        Rule {
            name: name.into(),
            display,
        }
    }

    #[test]
    fn parses_programs() {
        let loaded = parse(
            r#"
language = "zh-CN"

[[program]]
exe = "Game.exe"

[[program]]
exe = "other"
display = 42
"#,
        )
        .unwrap();
        assert!(loaded.warnings.is_empty());
        assert_eq!(loaded.language.as_deref(), Some("zh-CN"));
        assert_eq!(loaded.rules.len(), 2);
        assert_eq!(loaded.rules[0].name, "Game");
        assert_eq!(loaded.rules[0].display, None);
        assert_eq!(loaded.rules[1].name, "other");
        assert_eq!(loaded.rules[1].display, Some(42));
    }

    #[test]
    fn reports_duplicates() {
        let loaded = parse("[[program]]\nexe = \"game\"\n\n[[program]]\nexe = \"GAME.exe\"\n").unwrap();
        assert_eq!(loaded.rules.len(), 1);
        assert_eq!(loaded.warnings.len(), 1);
    }

    #[test]
    fn keeps_spelling_but_matches_case_insensitively() {
        let loaded =
            parse("[[program]]
exe = \"SomeApp.exe\"

[[program]]
exe = \"someapp\"
").unwrap();
        assert_eq!(loaded.rules.len(), 1);
        assert_eq!(loaded.rules[0].name, "SomeApp");
        assert_eq!(loaded.rules[0].key().as_os_str(), OsStr::new("SOMEAPP"));
        assert_eq!(loaded.warnings.len(), 1);
    }

    #[test]
    fn rejects_typos() {
        assert!(parse("[[program]]\nexe = \"game\"\ndipslay = 1\n").is_err());
        assert!(parse("[[program]]\nname = \"game\"\n").is_err());
        assert!(parse("[[game]]\nexe = \"game\"\n").is_err());
        assert!(parse("language = 1\n").is_err());
    }

    #[test]
    fn empty_config_is_valid() {
        assert_eq!(parse("").unwrap().rules.len(), 0);
    }

    #[test]
    fn round_trips_through_save() {
        let path = temp("roundtrip.toml");
        let rules = vec![rule("game", None), rule("other", Some(7))];
        save(&path, DEFAULT, &rules).unwrap();
        let loaded = load(&path).unwrap();
        std::fs::remove_file(&path).ok();

        assert_eq!(loaded.language.as_deref(), Some(DEFAULT));
        assert_eq!(loaded.rules.len(), 2);
        assert_eq!(loaded.rules[1].name, "other");
        assert_eq!(loaded.rules[1].display, Some(7));
    }

    #[test]
    fn save_keeps_comments_and_ordering() {
        let path = temp("comments.toml");
        std::fs::write(
            &path,
            "language = \"default\" # keep language note\n\n# top comment\n\n# about a\n[[program]]\nexe = \"a\"\n\n# about b\n[[program]]\nexe = \"b\"\ndisplay = 5\n",
        )
        .unwrap();

        save(&path, DEFAULT, &[rule("a", None), rule("b", Some(5)), rule("c", None)]).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("# top comment\n"), "{text}");
        assert!(text.contains("# keep language note"), "{text}");
        assert!(text.find("# top comment") < text.find("[[program]]"), "{text}");
        assert!(text.contains("# about a"), "{text}");
        assert!(text.contains("# about b"), "{text}");
        assert!(text.contains("exe = \"c\""), "{text}");
        assert_eq!(load(&path).unwrap().rules.len(), 3);

        save(&path, DEFAULT, &[rule("a", None), rule("b", Some(5))]).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("# about b"), "{text}");
        assert!(!text.contains("exe = \"c\""), "{text}");
        assert_eq!(text.matches("language =").count(), 1, "{text}");
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn syncs_tag_content_in_place() {
        let original = "# <AvailableLanguages>\n#   stale\n# </AvailableLanguages>\n\nlanguage = \"default\"\n";
        let block = tag_block(LANGUAGE_TAG, &["default - Follow system".to_string()]);
        let synced = sync(original, &[(LANGUAGE_TAG, &block)]);
        assert_eq!(
            synced,
            "# <AvailableLanguages>\n#   default - Follow system\n# </AvailableLanguages>\n\nlanguage = \"default\"\n"
        );
    }

    #[test]
    fn sync_ignores_tag_case_and_spacing() {
        let original = "# <available  languages>\n#   stale\n# </AvailableLanguages>\n";
        let block = tag_block(LANGUAGE_TAG, &["en - English".to_string()]);
        assert_eq!(
            sync(original, &[(LANGUAGE_TAG, &block)]),
            "# <AvailableLanguages>\n#   en - English\n# </AvailableLanguages>\n"
        );
    }

    #[test]
    fn missing_tags_are_prepended_in_order() {
        let synced = sync("language = \"en\"\n", &[(LANGUAGE_TAG, "L\n"), (DISPLAY_TAG, "D\n")]);
        assert_eq!(synced, "L\n\nD\n\nlanguage = \"en\"\n");
    }

    #[test]
    fn stray_open_tag_is_replaced() {
        let synced = sync("# <AvailableDisplays>\nlanguage = \"en\"\n", &[(DISPLAY_TAG, "D\n")]);
        assert_eq!(synced, "D\nlanguage = \"en\"\n");
    }

    #[test]
    fn default_text_is_stable_under_sync() {
        let language = tag_block(LANGUAGE_TAG, &["default - Follow system".to_string()]);
        let displays = tag_block(DISPLAY_TAG, &["4352 - Panel".to_string()]);
        let text = default_text(&language, &displays);
        let synced = sync(
            &text,
            &[(LANGUAGE_TAG, &language), (DISPLAY_TAG, &displays)],
        );
        assert_eq!(synced, text);
        assert_eq!(parse(&text).unwrap().rules.len(), 0);
        assert!(text.contains("language = \"default\""));
    }

    #[test]
    fn language_key_is_added_once() {
        let text = ensure_language_key("# header\n", DEFAULT);
        assert_eq!(text, "language = \"default\"\n\n# header\n");
        assert_eq!(ensure_language_key(&text, "en"), text);
    }

    #[test]
    fn indented_language_key_is_not_added_twice() {
        let text = "  language = \"en\"\n";
        assert_eq!(ensure_language_key(text, DEFAULT), text);
        assert!(parse(text).is_ok());
    }
}
