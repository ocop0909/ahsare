//! The case tables are pinned data shared by both execution paths; these tests check that they
//! are what the generator produces and that they give the full Unicode mappings.

use crate::case_map::{generate, lower, upper, UNICODE_VERSION};

const DATA_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/case_data.rs");

#[test]
fn case_data_is_generated_from_std() {
    if std::env::var_os("AHSARE_REGEN_CASE_DATA").is_some() {
        std::fs::write(DATA_PATH, generate::source()).unwrap();
    }
    // A Windows checkout may convert the file to CRLF line endings.
    let on_disk = std::fs::read_to_string(DATA_PATH)
        .unwrap()
        .replace("\r\n", "\n");
    if char::UNICODE_VERSION == UNICODE_VERSION {
        assert!(
            on_disk == generate::source(),
            "case_data.rs is stale; run AHSARE_REGEN_CASE_DATA=1 cargo test -p ahsare-lang case_data"
        );
    } else {
        // The tables stay pinned when the toolchain moves to a newer Unicode version; both
        // execution paths keep using them, so results do not change with the compiler.
        eprintln!(
            "note: toolchain Unicode {:?}, pinned tables {:?}",
            char::UNICODE_VERSION,
            UNICODE_VERSION
        );
    }
}

#[test]
fn full_unicode_case_mapping() {
    assert_eq!(upper("ą"), "Ą");
    assert_eq!(upper("ﬃ"), "FFI");
    assert_eq!(upper("ß"), "SS");
    assert_eq!(upper("ışık"), "IŞIK");
    assert_eq!(lower("ΟΣ"), "ος");
    assert_eq!(lower("ΟΔΟΣ ΣΑ"), "οδος σα");
    assert_eq!(lower("Σ"), "σ");
    assert_eq!(lower("Ա"), "ա");
    assert_eq!(lower("İ"), "i\u{307}");
    assert_eq!(lower("ǅ"), "ǆ");
}

#[test]
fn tables_agree_with_std_on_every_character() {
    if char::UNICODE_VERSION != UNICODE_VERSION {
        eprintln!(
            "note: toolchain Unicode differs from the pinned tables; comparison not applicable"
        );
        return;
    }
    for c in (0..=0x10FFFFu32).filter_map(char::from_u32) {
        let s = c.to_string();
        assert_eq!(upper(&s), s.to_uppercase(), "{c:?}");
        assert_eq!(lower(&s), s.to_lowercase(), "{c:?}");
    }
    for s in [
        "ΑΣ.Β",
        "Α\u{301}Σ",
        "x'Σ'",
        "ΣΑΣ",
        "1Σ",
        "ΑΣ1",
        "ΑΣ\u{301}Α",
        "ﬃΣ",
    ] {
        assert_eq!(lower(s), s.to_lowercase(), "{s}");
    }
}
