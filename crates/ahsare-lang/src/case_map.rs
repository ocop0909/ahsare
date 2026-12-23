//! Unicode case mapping shared by the interpreter and the native runtime.
//!
//! Both execution paths read the same pinned tables (`case_data.rs`, generated from Rust's
//! standard library and tagged with its Unicode version), so `upper()` / `lower()` give the
//! same result whether a program is interpreted or compiled. Mappings may expand one
//! character into several (`ß` → `SS`, `ﬃ` → `FFI`), and `Σ` becomes `ς` at the end of a
//! word, as in Rust's `str::to_lowercase`.

use std::fmt::Write as _;

include!("case_data.rs");

fn lookup(table: &[(u32, [u32; 3])], c: char) -> Option<&[u32; 3]> {
    table
        .binary_search_by_key(&(c as u32), |(k, _)| *k)
        .ok()
        .map(|i| &table[i].1)
}

fn in_ranges(ranges: &[(u32, u32)], c: char) -> bool {
    let c = c as u32;
    ranges
        .binary_search_by(|&(lo, hi)| {
            if hi < c {
                std::cmp::Ordering::Less
            } else if lo > c {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

fn push_mapped(out: &mut String, table: &[(u32, [u32; 3])], c: char) {
    match lookup(table, c) {
        Some(mapped) => {
            for &m in mapped.iter().take_while(|&&m| m != 0) {
                out.push(char::from_u32(m).unwrap_or(char::REPLACEMENT_CHARACTER));
            }
        }
        None => out.push(c),
    }
}

/// `true` when the first character that is not case-ignorable is cased.
fn ignorable_then_cased(mut chars: impl Iterator<Item = char>) -> bool {
    chars
        .find(|&c| !in_ranges(CASE_IGNORABLE, c))
        .is_some_and(|c| in_ranges(CASED, c))
}

/// Full uppercase mapping.
pub(crate) fn upper(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        push_mapped(&mut out, UPPER, c);
    }
    out
}

/// Full lowercase mapping with the final-sigma rule.
pub(crate) fn lower(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for (i, c) in s.char_indices() {
        if c == 'Σ' {
            let word_final = ignorable_then_cased(s[..i].chars().rev())
                && !ignorable_then_cased(s[i + c.len_utf8()..].chars());
            out.push(if word_final { 'ς' } else { 'σ' });
        } else {
            push_mapped(&mut out, LOWER, c);
        }
    }
    out
}

/// The characters (from U+00A0 on) that the interpreter writes as `\u{..}` inside a quoted
/// text, as ranges: the ones `{:?}` escapes (`print([s])` shows a text that way). They come
/// from the standard library this `ahsare` was built with, so the native runtime escapes
/// exactly what the interpreter beside it does, whatever Unicode version that is.
fn escaped_ranges() -> &'static [(u32, u32)] {
    static RANGES: std::sync::OnceLock<Vec<(u32, u32)>> = std::sync::OnceLock::new();
    RANGES.get_or_init(|| {
        let mut out: Vec<(u32, u32)> = Vec::new();
        for c in (0xA0u32..=0x10FFFF).filter_map(char::from_u32) {
            if c.escape_debug().len() > 1 {
                let cp = c as u32;
                match out.last_mut() {
                    Some((_, hi)) if *hi + 1 == cp => *hi = cp,
                    _ => out.push((cp, cp)),
                }
            }
        }
        out
    })
}

/// The characters `char::is_alphanumeric` takes beyond ASCII, as ranges: what `\w` and `\b`
/// of Python's `re` call a word character in the native runtime.
fn alnum_ranges() -> &'static [(u32, u32)] {
    static RANGES: std::sync::OnceLock<Vec<(u32, u32)>> = std::sync::OnceLock::new();
    RANGES.get_or_init(|| {
        let mut out: Vec<(u32, u32)> = Vec::new();
        for c in (0x80u32..=0x10FFFF).filter_map(char::from_u32) {
            if c.is_alphanumeric() {
                let cp = c as u32;
                match out.last_mut() {
                    Some((_, hi)) if *hi + 1 == cp => *hi = cp,
                    _ => out.push((cp, cp)),
                }
            }
        }
        out
    })
}

/// The same tables as C arrays, for the native runtime.
pub(crate) fn c_tables() -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "/* Unicode {}.{}.{} case data (shared with the interpreter) */",
        UNICODE_VERSION.0, UNICODE_VERSION.1, UNICODE_VERSION.2
    );
    for (name, table) in [("ahs_upper_tab", UPPER), ("ahs_lower_tab", LOWER)] {
        let _ = writeln!(out, "static const uint32_t {name}[][4] = {{");
        for (k, m) in table {
            let _ = writeln!(out, "{{{k}u, {}u, {}u, {}u}},", m[0], m[1], m[2]);
        }
        out.push_str("};\n");
        let _ = writeln!(out, "static const size_t {name}_n = {};", table.len());
    }
    for (name, ranges) in [
        ("ahs_cased_tab", CASED),
        ("ahs_ignorable_tab", CASE_IGNORABLE),
        ("ahs_escaped_tab", escaped_ranges()),
        ("ahs_alnum_tab", alnum_ranges()),
    ] {
        let _ = writeln!(out, "static const uint32_t {name}[][2] = {{");
        for (lo, hi) in ranges {
            let _ = writeln!(out, "{{{lo}u, {hi}u}},");
        }
        out.push_str("};\n");
        let _ = writeln!(out, "static const size_t {name}_n = {};", ranges.len());
    }
    out
}

#[cfg(test)]
pub(crate) mod generate {
    //! Regenerates `case_data.rs` from the standard library of the running toolchain.

    use std::fmt::Write as _;

    fn ranges(pred: impl Fn(char) -> bool) -> Vec<(u32, u32)> {
        let mut out: Vec<(u32, u32)> = Vec::new();
        for c in (0..=0x10FFFFu32).filter_map(char::from_u32) {
            if !pred(c) {
                continue;
            }
            let cp = c as u32;
            match out.last_mut() {
                Some((_, hi)) if *hi + 1 == cp => *hi = cp,
                _ => out.push((cp, cp)),
            }
        }
        out
    }

    fn last_char(s: &str) -> char {
        s.chars().last().unwrap_or('\0')
    }

    /// Case-ignorable characters, observed through the final-sigma rule of `to_lowercase`:
    /// an ignorable character between a cased letter and `Σ` keeps the sigma word-final.
    fn ignorable(c: char) -> bool {
        let after_cased = last_char(&format!("A{c}Σ").to_lowercase()) == 'ς';
        let after_digit = last_char(&format!("1{c}Σ").to_lowercase()) == 'ς';
        after_cased && !after_digit
    }

    /// Cased characters (only consulted for characters that are not case-ignorable).
    fn cased(c: char) -> bool {
        last_char(&format!("1{c}Σ").to_lowercase()) == 'ς'
    }

    fn mappings(f: impl Fn(char) -> Vec<char>) -> Vec<(u32, [u32; 3])> {
        let mut out = Vec::new();
        for c in (0..=0x10FFFFu32).filter_map(char::from_u32) {
            if c == 'Σ' {
                continue;
            }
            let mapped = f(c);
            if mapped != [c] {
                assert!(mapped.len() <= 3, "{c:?} maps to {} chars", mapped.len());
                let mut m = [0u32; 3];
                for (slot, ch) in m.iter_mut().zip(&mapped) {
                    *slot = *ch as u32;
                }
                out.push((c as u32, m));
            }
        }
        out
    }

    pub(crate) fn source() -> String {
        let (a, b, c) = char::UNICODE_VERSION;
        let mut out = String::new();
        out.push_str(
            "// Generated by `case_map::generate` from Rust's standard library. Do not edit.\n",
        );
        out.push_str(
            "// Regenerate: AHSARE_REGEN_CASE_DATA=1 cargo test -p ahsare-lang case_data\n\n",
        );
        let _ = writeln!(
            out,
            "/// Unicode version of the tables.\npub(crate) const UNICODE_VERSION: (u8, u8, u8) = ({a}, {b}, {c});\n"
        );
        let maps = [
            ("UPPER", mappings(|c| c.to_uppercase().collect())),
            ("LOWER", mappings(|c| c.to_lowercase().collect())),
        ];
        for (name, table) in maps {
            let _ = writeln!(
                out,
                "/// Characters whose {} mapping differs from themselves.\npub(crate) const {name}: &[(u32, [u32; 3])] = &[",
                name.to_lowercase()
            );
            for (k, m) in table {
                let _ = writeln!(
                    out,
                    "    ({k:#x}, [{:#x}, {:#x}, {:#x}]),",
                    m[0], m[1], m[2]
                );
            }
            out.push_str("];\n\n");
        }
        let sets = [
            (
                "CASED",
                "Cased characters (inclusive ranges).",
                ranges(cased),
            ),
            (
                "CASE_IGNORABLE",
                "Case-ignorable characters (inclusive ranges).",
                ranges(ignorable),
            ),
        ];
        for (name, doc, set) in sets {
            let _ = writeln!(
                out,
                "/// {doc}\npub(crate) const {name}: &[(u32, u32)] = &["
            );
            for (lo, hi) in set {
                let _ = writeln!(out, "    ({lo:#x}, {hi:#x}),");
            }
            out.push_str("];\n\n");
        }
        out.truncate(out.trim_end().len());
        out.push('\n');
        out
    }
}
