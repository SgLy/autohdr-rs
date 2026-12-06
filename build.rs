use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use toml::Value;

fn main() {
    println!("cargo:rerun-if-changed=lang");

    let mut paths: Vec<PathBuf> = fs::read_dir("lang")
        .expect("lang/ is missing")
        .map(|entry| entry.expect("reading lang/").path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "toml"))
        .collect();
    paths.sort();

    let reference_path = paths
        .iter()
        .find(|path| stem(path).eq_ignore_ascii_case("en"))
        .unwrap_or_else(|| panic!("lang/en.toml is required as the reference language"))
        .clone();
    let reference = read(&reference_path);
    let expected: BTreeSet<&String> = reference.keys().collect();

    let mut codes: Vec<String> = Vec::new();
    let mut generated = String::from("pub static LANGUAGES: &[Strings] = &[\n");

    for path in &paths {
        let table = read(path);
        let present: BTreeSet<&String> = table.keys().collect();
        let missing: Vec<&str> = expected.difference(&present).map(|key| key.as_str()).collect();
        let unknown: Vec<&str> = present.difference(&expected).map(|key| key.as_str()).collect();
        assert!(
            missing.is_empty(),
            "{}: missing keys {missing:?}",
            path.display()
        );
        assert!(
            unknown.is_empty(),
            "{}: keys not present in lang/en.toml {unknown:?}",
            path.display()
        );
        for key in &expected {
            let value = text(path, &table, key);
            let reference_value = text(&reference_path, &reference, key);
            assert_eq!(
                value.matches("{}").count(),
                reference_value.matches("{}").count(),
                "{}: `{key}` placeholder count does not match lang/en.toml",
                path.display()
            );
        }

        let code = text(path, &table, "code");
        assert!(
            stem(path).eq_ignore_ascii_case(&code),
            "{}: code `{code}` does not match the file name",
            path.display()
        );
        assert!(
            !codes.iter().any(|other| other.eq_ignore_ascii_case(&code)),
            "duplicate language code `{code}`"
        );
        assert!(
            !text(path, &table, "name").is_empty(),
            "{}: name is empty",
            path.display()
        );
        codes.push(code);

        generated.push_str("    Strings {\n");
        for key in &expected {
            let _ = writeln!(
                generated,
                "        {key}: {},",
                literal(path, key, &table[key.as_str()])
            );
        }
        generated.push_str("    },\n");
    }

    generated.push_str("];\n");

    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR is set by cargo"))
        .join("languages.rs");
    fs::write(&out, generated).unwrap_or_else(|err| panic!("{}: {err}", out.display()));
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default()
        .to_string()
}

fn read(path: &Path) -> toml::Table {
    let source = fs::read_to_string(path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    toml::from_str(&source).unwrap_or_else(|err| panic!("{}: {err}", path.display()))
}

fn text(path: &Path, table: &toml::Table, key: &str) -> String {
    table
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("{}: `{key}` must be a string", path.display()))
        .to_string()
}

fn literal(path: &Path, key: &str, value: &Value) -> String {
    match value {
        Value::String(text) => format!("{text:?}"),
        other => panic!(
            "{}: `{key}` must be a string, found {}",
            path.display(),
            other.type_str()
        ),
    }
}
