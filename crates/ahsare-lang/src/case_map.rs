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
        push_lower_at(&mut out, s, i, c);
    }
    out
}

/// The lower mapping of `c`, the character at byte `i` of `s`, with the final-sigma rule
/// read in all of `s`.
pub(crate) fn push_lower_at(out: &mut String, s: &str, i: usize, c: char) {
    if c == 'Σ' {
        let word_final = ignorable_then_cased(s[..i].chars().rev())
            && !ignorable_then_cased(s[i + c.len_utf8()..].chars());
        out.push(if word_final { 'ς' } else { 'σ' });
    } else {
        push_mapped(out, LOWER, c);
    }
}

/// The upper mapping of `c`.
pub(crate) fn push_upper(out: &mut String, c: char) {
    push_mapped(out, UPPER, c);
}

/// The characters whose title case is not their upper case (Unicode's titlecase mappings,
/// `SpecialCasing.txt` included): the first letter of a word that `str.title()` and
/// `str.capitalize()` make, `ǆ` → `ǅ`, `ß` → `Ss`, `ﬁ` → `Fi` (docs/DESIGN_V181.md).
const TITLE: &[(u32, [u32; 3])] = &[
    (0x00DF, [0x0053, 0x0073, 0x0000]),
    (0x01C4, [0x01C5, 0x0000, 0x0000]),
    (0x01C5, [0x01C5, 0x0000, 0x0000]),
    (0x01C6, [0x01C5, 0x0000, 0x0000]),
    (0x01C7, [0x01C8, 0x0000, 0x0000]),
    (0x01C8, [0x01C8, 0x0000, 0x0000]),
    (0x01C9, [0x01C8, 0x0000, 0x0000]),
    (0x01CA, [0x01CB, 0x0000, 0x0000]),
    (0x01CB, [0x01CB, 0x0000, 0x0000]),
    (0x01CC, [0x01CB, 0x0000, 0x0000]),
    (0x01F1, [0x01F2, 0x0000, 0x0000]),
    (0x01F2, [0x01F2, 0x0000, 0x0000]),
    (0x01F3, [0x01F2, 0x0000, 0x0000]),
    (0x0587, [0x0535, 0x0582, 0x0000]),
    (0x10D0, [0x10D0, 0x0000, 0x0000]),
    (0x10D1, [0x10D1, 0x0000, 0x0000]),
    (0x10D2, [0x10D2, 0x0000, 0x0000]),
    (0x10D3, [0x10D3, 0x0000, 0x0000]),
    (0x10D4, [0x10D4, 0x0000, 0x0000]),
    (0x10D5, [0x10D5, 0x0000, 0x0000]),
    (0x10D6, [0x10D6, 0x0000, 0x0000]),
    (0x10D7, [0x10D7, 0x0000, 0x0000]),
    (0x10D8, [0x10D8, 0x0000, 0x0000]),
    (0x10D9, [0x10D9, 0x0000, 0x0000]),
    (0x10DA, [0x10DA, 0x0000, 0x0000]),
    (0x10DB, [0x10DB, 0x0000, 0x0000]),
    (0x10DC, [0x10DC, 0x0000, 0x0000]),
    (0x10DD, [0x10DD, 0x0000, 0x0000]),
    (0x10DE, [0x10DE, 0x0000, 0x0000]),
    (0x10DF, [0x10DF, 0x0000, 0x0000]),
    (0x10E0, [0x10E0, 0x0000, 0x0000]),
    (0x10E1, [0x10E1, 0x0000, 0x0000]),
    (0x10E2, [0x10E2, 0x0000, 0x0000]),
    (0x10E3, [0x10E3, 0x0000, 0x0000]),
    (0x10E4, [0x10E4, 0x0000, 0x0000]),
    (0x10E5, [0x10E5, 0x0000, 0x0000]),
    (0x10E6, [0x10E6, 0x0000, 0x0000]),
    (0x10E7, [0x10E7, 0x0000, 0x0000]),
    (0x10E8, [0x10E8, 0x0000, 0x0000]),
    (0x10E9, [0x10E9, 0x0000, 0x0000]),
    (0x10EA, [0x10EA, 0x0000, 0x0000]),
    (0x10EB, [0x10EB, 0x0000, 0x0000]),
    (0x10EC, [0x10EC, 0x0000, 0x0000]),
    (0x10ED, [0x10ED, 0x0000, 0x0000]),
    (0x10EE, [0x10EE, 0x0000, 0x0000]),
    (0x10EF, [0x10EF, 0x0000, 0x0000]),
    (0x10F0, [0x10F0, 0x0000, 0x0000]),
    (0x10F1, [0x10F1, 0x0000, 0x0000]),
    (0x10F2, [0x10F2, 0x0000, 0x0000]),
    (0x10F3, [0x10F3, 0x0000, 0x0000]),
    (0x10F4, [0x10F4, 0x0000, 0x0000]),
    (0x10F5, [0x10F5, 0x0000, 0x0000]),
    (0x10F6, [0x10F6, 0x0000, 0x0000]),
    (0x10F7, [0x10F7, 0x0000, 0x0000]),
    (0x10F8, [0x10F8, 0x0000, 0x0000]),
    (0x10F9, [0x10F9, 0x0000, 0x0000]),
    (0x10FA, [0x10FA, 0x0000, 0x0000]),
    (0x10FD, [0x10FD, 0x0000, 0x0000]),
    (0x10FE, [0x10FE, 0x0000, 0x0000]),
    (0x10FF, [0x10FF, 0x0000, 0x0000]),
    (0x1F80, [0x1F88, 0x0000, 0x0000]),
    (0x1F81, [0x1F89, 0x0000, 0x0000]),
    (0x1F82, [0x1F8A, 0x0000, 0x0000]),
    (0x1F83, [0x1F8B, 0x0000, 0x0000]),
    (0x1F84, [0x1F8C, 0x0000, 0x0000]),
    (0x1F85, [0x1F8D, 0x0000, 0x0000]),
    (0x1F86, [0x1F8E, 0x0000, 0x0000]),
    (0x1F87, [0x1F8F, 0x0000, 0x0000]),
    (0x1F88, [0x1F88, 0x0000, 0x0000]),
    (0x1F89, [0x1F89, 0x0000, 0x0000]),
    (0x1F8A, [0x1F8A, 0x0000, 0x0000]),
    (0x1F8B, [0x1F8B, 0x0000, 0x0000]),
    (0x1F8C, [0x1F8C, 0x0000, 0x0000]),
    (0x1F8D, [0x1F8D, 0x0000, 0x0000]),
    (0x1F8E, [0x1F8E, 0x0000, 0x0000]),
    (0x1F8F, [0x1F8F, 0x0000, 0x0000]),
    (0x1F90, [0x1F98, 0x0000, 0x0000]),
    (0x1F91, [0x1F99, 0x0000, 0x0000]),
    (0x1F92, [0x1F9A, 0x0000, 0x0000]),
    (0x1F93, [0x1F9B, 0x0000, 0x0000]),
    (0x1F94, [0x1F9C, 0x0000, 0x0000]),
    (0x1F95, [0x1F9D, 0x0000, 0x0000]),
    (0x1F96, [0x1F9E, 0x0000, 0x0000]),
    (0x1F97, [0x1F9F, 0x0000, 0x0000]),
    (0x1F98, [0x1F98, 0x0000, 0x0000]),
    (0x1F99, [0x1F99, 0x0000, 0x0000]),
    (0x1F9A, [0x1F9A, 0x0000, 0x0000]),
    (0x1F9B, [0x1F9B, 0x0000, 0x0000]),
    (0x1F9C, [0x1F9C, 0x0000, 0x0000]),
    (0x1F9D, [0x1F9D, 0x0000, 0x0000]),
    (0x1F9E, [0x1F9E, 0x0000, 0x0000]),
    (0x1F9F, [0x1F9F, 0x0000, 0x0000]),
    (0x1FA0, [0x1FA8, 0x0000, 0x0000]),
    (0x1FA1, [0x1FA9, 0x0000, 0x0000]),
    (0x1FA2, [0x1FAA, 0x0000, 0x0000]),
    (0x1FA3, [0x1FAB, 0x0000, 0x0000]),
    (0x1FA4, [0x1FAC, 0x0000, 0x0000]),
    (0x1FA5, [0x1FAD, 0x0000, 0x0000]),
    (0x1FA6, [0x1FAE, 0x0000, 0x0000]),
    (0x1FA7, [0x1FAF, 0x0000, 0x0000]),
    (0x1FA8, [0x1FA8, 0x0000, 0x0000]),
    (0x1FA9, [0x1FA9, 0x0000, 0x0000]),
    (0x1FAA, [0x1FAA, 0x0000, 0x0000]),
    (0x1FAB, [0x1FAB, 0x0000, 0x0000]),
    (0x1FAC, [0x1FAC, 0x0000, 0x0000]),
    (0x1FAD, [0x1FAD, 0x0000, 0x0000]),
    (0x1FAE, [0x1FAE, 0x0000, 0x0000]),
    (0x1FAF, [0x1FAF, 0x0000, 0x0000]),
    (0x1FB2, [0x1FBA, 0x0345, 0x0000]),
    (0x1FB3, [0x1FBC, 0x0000, 0x0000]),
    (0x1FB4, [0x0386, 0x0345, 0x0000]),
    (0x1FB7, [0x0391, 0x0342, 0x0345]),
    (0x1FBC, [0x1FBC, 0x0000, 0x0000]),
    (0x1FC2, [0x1FCA, 0x0345, 0x0000]),
    (0x1FC3, [0x1FCC, 0x0000, 0x0000]),
    (0x1FC4, [0x0389, 0x0345, 0x0000]),
    (0x1FC7, [0x0397, 0x0342, 0x0345]),
    (0x1FCC, [0x1FCC, 0x0000, 0x0000]),
    (0x1FF2, [0x1FFA, 0x0345, 0x0000]),
    (0x1FF3, [0x1FFC, 0x0000, 0x0000]),
    (0x1FF4, [0x038F, 0x0345, 0x0000]),
    (0x1FF7, [0x03A9, 0x0342, 0x0345]),
    (0x1FFC, [0x1FFC, 0x0000, 0x0000]),
    (0xFB00, [0x0046, 0x0066, 0x0000]),
    (0xFB01, [0x0046, 0x0069, 0x0000]),
    (0xFB02, [0x0046, 0x006C, 0x0000]),
    (0xFB03, [0x0046, 0x0066, 0x0069]),
    (0xFB04, [0x0046, 0x0066, 0x006C]),
    (0xFB05, [0x0053, 0x0074, 0x0000]),
    (0xFB06, [0x0053, 0x0074, 0x0000]),
    (0xFB13, [0x0544, 0x0576, 0x0000]),
    (0xFB14, [0x0544, 0x0565, 0x0000]),
    (0xFB15, [0x0544, 0x056B, 0x0000]),
    (0xFB16, [0x054E, 0x0576, 0x0000]),
    (0xFB17, [0x0544, 0x056D, 0x0000]),
];

/// The title mapping of `c`: its upper mapping but for the characters of [`TITLE`].
pub(crate) fn push_title(out: &mut String, c: char) {
    match lookup(TITLE, c) {
        Some(_) => push_mapped(out, TITLE, c),
        None => push_mapped(out, UPPER, c),
    }
}

/// Whether the upper (`up`) or the lower mapping of `c` is other characters.
pub(crate) fn maps(c: char, up: bool) -> bool {
    lookup(if up { UPPER } else { LOWER }, c).is_some()
}

/// Whether `c` is cased, as Unicode (and Python's `str.title`) counts it.
pub(crate) fn is_cased(c: char) -> bool {
    in_ranges(cased_ranges(), c)
}

/// Whether `c` is a title-case letter (`ǅ`): its title mapping is itself.
pub(crate) fn is_title(c: char) -> bool {
    lookup(TITLE, c).is_some_and(|m| m[0] == c as u32 && m[1] == 0)
}

/// The characters `char::is_uppercase` (`up`) or `char::is_lowercase` takes, as ranges: what
/// Python's `str.istitle` calls upper and lower in the native runtime.
fn case_property_ranges(up: bool) -> &'static [(u32, u32)] {
    static UP: std::sync::OnceLock<Vec<(u32, u32)>> = std::sync::OnceLock::new();
    static LOW: std::sync::OnceLock<Vec<(u32, u32)>> = std::sync::OnceLock::new();
    (if up { &UP } else { &LOW }).get_or_init(|| {
        let mut out: Vec<(u32, u32)> = Vec::new();
        for c in (0u32..=0x10FFFF).filter_map(char::from_u32) {
            if (up && c.is_uppercase()) || (!up && c.is_lowercase()) {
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

/// The cased characters as ranges: lower case, upper case and title case, also those that
/// are case-ignorable too (`ʰ`), which [`CASED`] leaves out. They come from the standard
/// library this `ahsare` was built with, as [`alnum_ranges`] do.
fn cased_ranges() -> &'static [(u32, u32)] {
    static RANGES: std::sync::OnceLock<Vec<(u32, u32)>> = std::sync::OnceLock::new();
    RANGES.get_or_init(|| {
        let mut out: Vec<(u32, u32)> = Vec::new();
        for c in (0u32..=0x10FFFF).filter_map(char::from_u32) {
            if c.is_lowercase() || c.is_uppercase() || in_ranges(CASED, c) {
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
    for (name, table) in [
        ("ahs_upper_tab", UPPER),
        ("ahs_lower_tab", LOWER),
        ("ahs_title_tab", TITLE),
    ] {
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
        ("ahs_cased_all_tab", cased_ranges()),
        ("ahs_isupper_tab", case_property_ranges(true)),
        ("ahs_islower_tab", case_property_ranges(false)),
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
