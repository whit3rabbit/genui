//! The hand-written header and the Rust exports agree.

use std::collections::BTreeSet;

const HEADER: &str = include_str!("../include/genui.h");
const SOURCE: &str = include_str!("../src/lib.rs");

fn define(name: &str) -> i64 {
    HEADER
        .lines()
        .find_map(|l| {
            let rest = l.strip_prefix("#define ")?.strip_prefix(name)?;
            rest.trim().parse().ok()
        })
        .unwrap_or_else(|| panic!("{name} not defined in genui.h"))
}

#[test]
fn abi_version_matches_the_header() {
    assert_eq!(define("GENUI_ABI_VERSION"), genui_ffi::ABI_VERSION as i64);
    assert_eq!(genui_ffi::genui_abi_version(), genui_ffi::ABI_VERSION);
}

#[test]
fn error_codes_match_the_header() {
    use genui_ffi::*;
    for (name, code) in [
        ("GENUI_OK", GENUI_OK),
        ("GENUI_ERR_INVALID_ARGUMENT", GENUI_ERR_INVALID_ARGUMENT),
        ("GENUI_ERR_JSON", GENUI_ERR_JSON),
        ("GENUI_ERR_LIBRARY", GENUI_ERR_LIBRARY),
        ("GENUI_ERR_LIMIT", GENUI_ERR_LIMIT),
        ("GENUI_ERR_PANIC", GENUI_ERR_PANIC),
    ] {
        assert_eq!(define(name), code as i64, "{name}");
    }
}

fn names(text: &str, after: &str) -> BTreeSet<String> {
    text.match_indices(after)
        .filter_map(|(i, _)| {
            let rest = &text[i + after.len()..];
            let n: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            (n.starts_with("genui_") && rest[n.len()..].starts_with('(')).then_some(n)
        })
        .collect()
}

#[test]
fn every_export_is_declared_and_every_declaration_exported() {
    let exported = names(SOURCE, "extern \"C\" fn ");
    // Declarations: a return type, a space or `*`, then the name and `(`.
    let declared: BTreeSet<String> = names(HEADER, " ")
        .union(&names(HEADER, "*"))
        .cloned()
        .collect();
    assert!(exported.len() >= 15, "{exported:?}");
    assert_eq!(exported, declared);
}
