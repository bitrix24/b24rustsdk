//! Keeps the public API extendable within one major version.
//!
//! Responses and errors are `non_exhaustive`: the portal adds fields. Request
//! types listed here stay open for struct literals. The guarantee covers only
//! callers that finish them with `..Default::default()` or `..Type::new(...)`.
//!
//! This reads source text, so it catches ordinary slips, not every possible
//! leak. `.github/check_public_api.py` compares the API with the last release.
use std::path::Path;

const INPUTS: &[&str] = &[
    "AddFields",
    "AddParams",
    "AddressGetParams",
    "AddressId",
    "AddressKey",
    "AvailableParams",
    "BindOptions",
    "BindParams",
    "CallOptions",
    "FieldValueInput",
    "FieldValues",
    "FieldsParams",
    "Filter",
    "GetParams",
    "InnParams",
    "Installation",
    "Lang",
    "LinkFields",
    "LinkKey",
    "ListParams",
    "LocalizationFields",
    "Owner",
    "Pagination",
    "PresetFieldKey",
    "ProductRowFields",
    "RelationInput",
    "RelationsInput",
    "Retry",
    "SearchParams",
    "SelectionFields",
    "SequenceInput",
    "SetRow",
    "SettingsInput",
    "Sort",
    "TemplateFields",
    "TestParams",
    "TokenSet",
    "UnbindParams",
    "UpdateFields",
    "UpdateParams",
    "UtmInput",
];

/// Sets fixed by the protocol or by JSON itself.
const CLOSED_ENUMS: &[&str] = &["Direction", "GetResult", "Kind", "Owner", "Segment"];

/// Wrappers around a single value.
const NEWTYPES: &[&str] = &[
    "Count",
    "Days",
    "DecimalPlaces",
    "Flag",
    "Id",
    "LinkFlag",
    "Localizations",
    "Order",
    "SortIndex",
];

fn sources(dir: &Path, out: &mut Vec<(String, String)>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        if path.is_dir() {
            if name != "tests" {
                sources(&path, out);
            }
        } else if name.ends_with(".rs") && !name.contains("tests") {
            let text = std::fs::read_to_string(&path)
                .unwrap()
                .replace("\r\n", "\n");
            out.push((path.display().to_string(), text));
        }
    }
}

struct Item<'a> {
    kind: &'a str,
    name: &'a str,
    closed_to_literals: bool,
    default: bool,
    fields: Vec<&'a str>,
}

/// Rustfmt keeps attributes directly above an item and its closing brace at
/// the item's own indentation, which is all this reader relies on.
fn items(text: &str) -> Vec<Item<'_>> {
    let lines: Vec<&str> = text.lines().collect();
    let mut found = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        let indent = line.len() - line.trim_start().len();
        let mut words = line.trim_start().split([' ', '<', '(', ';']);
        let (Some("pub"), Some(kind @ ("struct" | "enum")), Some(name)) =
            (words.next(), words.next(), words.next())
        else {
            continue;
        };
        let attributes = lines[..at].iter().rev().map(|l| l.trim()).take_while(|l| {
            !(l.is_empty() || l.ends_with('}') || l.ends_with('{') || l.ends_with(';'))
        });
        let closed_to_literals = attributes.clone().any(|l| l == "#[non_exhaustive]");
        let default = attributes
            .clone()
            .any(|l| l.starts_with("#[derive(") && l.contains("Default"));
        let end = format!("{}}}", " ".repeat(indent));
        let fields = lines[at + 1..]
            .iter()
            .take_while(|l| line.ends_with('{') && **l != end)
            .map(|l| l.trim_start())
            .filter(|l| !l.starts_with("//") && !l.starts_with('#'))
            .collect();
        found.push(Item {
            kind,
            name,
            closed_to_literals,
            default,
            fields,
        });
    }
    found
}

fn all() -> Vec<(String, String)> {
    let mut files = Vec::new();
    sources(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut files,
    );
    assert!(files.len() > 40, "sources not found");
    files
}

#[test]
fn responses_and_errors_can_gain_fields() {
    let mut open = Vec::new();
    let mut structs = 0;
    for (file, text) in &all() {
        for item in items(text).iter().filter(|i| i.kind == "struct") {
            let public = item
                .fields
                .iter()
                .any(|f| f.starts_with("pub ") || f.contains("pub $"));
            // Request macros use the same placeholder name; only response ones keep `raw`.
            let response_macro = item.fields.iter().any(|f| f.starts_with("pub raw:"));
            // A private field already rules out literals.
            let private = item.fields.iter().any(|f| {
                !f.starts_with("pub ")
                    && f.split_once(": ")
                        .is_some_and(|(name, _)| !name.contains(['$', ' ', '(']))
            });
            if !public || private || (item.name == "$name" && !response_macro) {
                continue;
            }
            structs += 1;
            if !item.closed_to_literals && !INPUTS.contains(&item.name) {
                open.push(format!("{file}: {}", item.name));
            }
        }
    }
    assert!(structs > 90, "found only {structs} structs");
    assert!(
        open.is_empty(),
        "add #[non_exhaustive]:\n{}",
        open.join("\n")
    );
}

#[test]
fn request_types_stay_open_for_struct_update_syntax() {
    for (file, text) in &all() {
        for item in items(text).iter().filter(|i| i.kind == "struct") {
            assert!(
                !(item.closed_to_literals && INPUTS.contains(&item.name)),
                "{file}: {} must accept literals",
                item.name
            );
        }
    }
}

/// `..` in a literal needs a value to take the remaining fields from.
#[test]
fn request_types_have_a_base_for_struct_update_syntax() {
    let mut without = Vec::new();
    for (file, text) in &all() {
        for item in items(text).iter().filter(|i| i.kind == "struct") {
            let constructor = text
                .split(&format!("\nimpl {} {{\n", item.name))
                .nth(1)
                .and_then(|rest| rest.split("\n}\n").next())
                .is_some_and(|body| {
                    body.split("pub fn ")
                        .skip(1)
                        .any(|f| f.lines().any(|l| l.ends_with("-> Self {")))
                });
            let default =
                item.default || text.contains(&format!("impl Default for {} ", item.name));
            if INPUTS.contains(&item.name) && !constructor && !default {
                without.push(format!("{file}: {}", item.name));
            }
        }
    }
    assert!(
        without.is_empty(),
        "add Default or a constructor:\n{}",
        without.join("\n")
    );
}

#[test]
fn enums_can_gain_variants() {
    let mut open = Vec::new();
    for (file, text) in &all() {
        for item in items(text).iter().filter(|i| i.kind == "enum") {
            if !item.closed_to_literals && !CLOSED_ENUMS.contains(&item.name) {
                open.push(format!("{file}: {}", item.name));
            }
        }
    }
    assert!(
        open.is_empty(),
        "add #[non_exhaustive]:\n{}",
        open.join("\n")
    );
}

#[test]
fn enum_variants_can_gain_fields() {
    let mut open = Vec::new();
    let mut found = 0;
    for (file, text) in &all() {
        let mut name = "";
        let mut marked = false;
        for line in text.lines() {
            let word = line.trim_start().split(' ').nth(2).unwrap_or("");
            match line.trim() {
                l if l.starts_with("pub enum ") => name = word,
                "#[non_exhaustive]" => marked = true,
                l if l.starts_with("//") || l.starts_with("#[") => {}
                // Rustfmt puts variants one level below the enum.
                l if line.starts_with("    ")
                    && !line.starts_with("     ")
                    && l.ends_with(" {")
                    && !name.is_empty()
                    && l.starts_with(|c: char| c.is_ascii_uppercase()) =>
                {
                    found += 1;
                    if !marked {
                        open.push(format!("{file}: {name}::{l}"));
                    }
                    marked = false;
                }
                _ => {
                    marked = false;
                    if line == "}" {
                        name = "";
                    }
                }
            }
        }
    }
    assert!(found >= 9, "found only {found} variants with named fields");
    assert!(
        open.is_empty(),
        "add #[non_exhaustive]:\n{}",
        open.join("\n")
    );
}

#[test]
fn tuple_structs_are_only_wrappers() {
    let mut open = Vec::new();
    for (file, text) in &all() {
        for line in text.lines().map(str::trim) {
            if let Some((name, _)) = line
                .strip_prefix("pub struct ")
                .and_then(|l| l.split_once("(pub "))
            {
                if !NEWTYPES.contains(&name) {
                    open.push(format!("{file}: {name}"));
                }
            }
        }
    }
    assert!(open.is_empty(), "name the fields:\n{}", open.join("\n"));
}

#[test]
fn public_signatures_do_not_name_the_http_library() {
    let mut leaks = Vec::new();
    for (file, text) in &all() {
        let mut signature = String::new();
        for line in text.lines().map(str::trim) {
            let starts =
                line.starts_with("pub ") || line.starts_with("impl ") && line.contains("From<");
            if starts || !signature.is_empty() {
                signature += line;
            }
            if line.ends_with(['{', ';', ',', '}']) && !signature.is_empty() {
                // `pub struct Name(Inner);` keeps the inner type private.
                let private = signature.starts_with("pub struct") && !signature.contains("(pub ");
                if signature.contains("reqwest") && !private {
                    leaks.push(format!("{file}: {signature}"));
                }
                signature.clear();
            }
        }
        // Enum fields are public without the keyword.
        if file.ends_with("error.rs") && text.contains("source: reqwest::Error,") {
            leaks.push(format!("{file}: Error::Transport"));
        }
    }
    assert!(leaks.is_empty(), "{}", leaks.join("\n"));
}
