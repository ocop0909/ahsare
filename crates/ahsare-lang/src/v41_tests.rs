//! Tests for the v41 changes (docs/DESIGN_V41.md): `ahsare prove` follows the length of a
//! text, and a position read in one, as it follows those of a list.

use super::*;

fn proved(src: &str) -> ProveReport {
    prove_source(src, &ProveOptions::default())
}

fn function<'a>(report: &'a ProveReport, name: &str) -> &'a ProvedFunction {
    assert!(report.error.is_none(), "{:?}", report.error);
    report
        .functions
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("no result for `{name}` in {:?}", report.functions))
}

#[test]
fn lengths_of_joined_sliced_and_single_characters_are_proved() {
    let src = "\
fn wrap(s: Str) -> Str:
    ensures len(result) == len(s) + 2
    return \"[\" + s + \"]\"

fn initials(a: Str, b: Str) -> Str:
    requires len(a) > 0 and len(b) > 0
    ensures len(result) == 2
    return a[0] + b[0]

fn inner(s: Str) -> Str:
    ensures len(result) <= len(s)
    return s[1..len(s) - 1]

fn last(s: Str) -> Str:
    requires len(s) >= 1
    ensures len(result) == 1
    return s[-1]

fn letters(s: Str) -> Int:
    ensures result == len(s)
    return len(s.chars)
";
    let report = proved(src);
    for name in ["wrap", "initials", "inner", "last", "letters"] {
        let f = function(&report, name);
        assert_eq!(f.status, "proved", "{name}: {}", report.to_text());
        assert!(f.no_error, "{name}: {}", report.to_text());
    }
}

#[test]
fn a_position_outside_the_text_is_found() {
    let src = "\
fn first(s: Str) -> Str:
    ensures len(result) == 1
    return s[0]
";
    let report = proved(src);
    let f = function(&report, "first");
    assert!(!f.no_error, "{}", report.to_text());
    assert!(
        report.to_text().contains("first(\"\")"),
        "the empty text breaks it: {}",
        report.to_text()
    );
}

#[test]
fn a_loop_over_the_positions_of_a_text_is_free_of_errors() {
    let src = "\
fn count_char(s: Str, c: Str) -> Int:
    ensures result >= 0 and result <= len(s)
    n = 0
    for i in 0..len(s):
        if s[i] == c:
            n += 1
    return n

fn pad(s: Str, w: Int) -> Str:
    requires w >= 0
    ensures len(result) >= len(s) and len(result) >= w
    out = s
    while len(out) < w:
        invariant len(out) >= len(s)
        out = out + \" \"
    return out
";
    let report = proved(src);
    for name in ["count_char", "pad"] {
        let f = function(&report, name);
        assert_eq!(f.status, "proved", "{name}: {}", report.to_text());
        assert!(f.no_error, "{name}: {}", report.to_text());
    }
}

#[test]
fn a_function_that_says_it_returns_text_is_read_as_text_only_when_it_does() {
    // `tag` returns a text: a caller may take its length without error.
    let good = "\
fn tag(s: Str) -> Str:
    return \"#\" + s

fn tagged_length(s: Str) -> Int:
    ensures result == len(s) + 1
    return len(tag(s))
";
    let report = proved(good);
    assert_eq!(
        function(&report, "tagged_length").status,
        "proved",
        "{}",
        report.to_text()
    );
    // `wrong` says `-> Str` and returns a whole number: the program is not shown to keep
    // the declared kinds, so no check of `user` is left out without an entry test.
    let bad = "\
fn wrong(s: Str) -> Str:
    return 5

fn user(s: Str) -> Int:
    ensures result >= 0
    return len(wrong(s))

print(user(\"a\") else -1)
";
    crate::desugar::set_marks_kept(true);
    let marked = crate::lexer::lex(bad)
        .and_then(|t| crate::parser::parse(&t))
        .expect("parses");
    crate::desugar::set_marks_kept(false);
    let lines = crate::prove_report::proved_lines(&marked);
    assert!(
        !lines.ensures.contains(&("user".to_string(), 5)),
        "{lines:?}"
    );
}

#[test]
fn a_text_parameter_given_another_kind_runs_every_check() {
    // The line is false for every text, so a run shows whether its check ran: with a text
    // the function is trusted only after its entry test, which an Int fails.
    let src = "\
fn f(s: Str) -> Int:
    ensures result > 0
    return 0

print(f(\"\"))
print(f(5) else -1)
";
    set_proved_skipped(true);
    set_proved_known(Some(
        "ahsare proved lines 2\ng f s:String\nge 2 f\n".to_string(),
    ));
    let run = run_source(src);
    set_proved_known(None);
    set_proved_skipped(false);
    assert_eq!(run.stdout, vec!["0".to_string()]);
    let error = run.error.map(|e| e.to_string()).unwrap_or_default();
    assert!(error.contains("Guarantee broken"), "{error}");
}

#[test]
fn the_characters_of_a_text_are_texts_of_length_one() {
    let src = "\
fn count_digits(s: Str) -> Int:
    ensures result >= 0 and result <= len(s)
    n = 0
    for ch in s.chars:
        if \"0123456789\".contains(ch):
            n += 1
    return n

fn count_spaces(s: Str) -> Int:
    ensures result >= 0 and result <= len(s)
    n = 0
    for ch in s:
        if ch == \" \":
            n += 1
    return n

fn ones(s: Str) -> Int:
    ensures result >= 0
    n = 0
    for ch in s:
        invariant n >= 0
        n += len(ch) - 1 + len(ch[0]) - 1
    return n

fn first(s: Str) -> Int:
    requires len(s) > 0
    ensures result == 1
    cs = s.chars
    return len(cs[0])
";
    let report = proved(src);
    for name in ["count_digits", "count_spaces", "ones", "first"] {
        let f = function(&report, name);
        assert_eq!(f.status, "proved", "{name}: {}", report.to_text());
        assert!(f.no_error, "{name}: {}", report.to_text());
    }
}

#[test]
fn an_upper_case_character_may_be_longer_than_one() {
    // `"ß".upper()` is `"SS"`: a line that needs it to stay one character long is wrong,
    // and the search for an input tries a word with `ß` in it.
    let src = "\
fn shrink(s: Str) -> Int:
    ensures result >= 0
    n = 0
    for ch in s.chars:
        invariant n >= 0
        n += 1 - len(ch.upper())
    return n
";
    let report = proved(src);
    let f = function(&report, "shrink");
    assert_eq!(f.status, "failed", "{}", report.to_text());
}

#[test]
fn find_count_split_join_reversed_and_sorted_of_a_text_are_followed() {
    let src = "\
fn before_colon(s: Str) -> Str:
    ensures len(result) <= len(s)
    i = s.find(\":\")
    if i < 0:
        return s
    return s[0..i]

fn words(s: Str) -> Int:
    ensures result >= 0 and result <= len(s)
    return len(s.split())

fn longest_word(s: Str) -> Int:
    ensures result >= 0
    best = 0
    for w in s.lines():
        if len(w) > best:
            best = len(w)
    return best

fn rev(s: Str) -> Str:
    ensures len(result) == len(s)
    return reversed(s)

fn spaced(s: Str) -> Str:
    requires len(s) > 0
    ensures len(result) == 2 * len(s) - 1
    return \" \".join(s.chars)

fn letters(s: Str) -> Int:
    ensures result == len(s)
    return len(sorted(s))

fn hits(s: Str) -> Int:
    ensures result >= 0 and result <= len(s) + 1
    return s.count(\"ab\")
";
    let report = proved(src);
    for name in [
        "before_colon",
        "words",
        "longest_word",
        "rev",
        "spaced",
        "letters",
        "hits",
    ] {
        let f = function(&report, name);
        assert_eq!(f.status, "proved", "{name}: {}", report.to_text());
        // A join has a size limit, so it may stop with an error; the rest cannot.
        assert_eq!(f.no_error, name != "spaced", "{name}: {}", report.to_text());
    }
}

#[test]
fn a_join_with_a_wrong_length_is_refuted() {
    // Two characters joined by `", "` make four, not three.
    let src = "\
fn pair(s: Str) -> Str:
    requires len(s) == 2
    ensures len(result) == 3
    return \", \".join(s.chars)
";
    let report = proved(src);
    let f = function(&report, "pair");
    assert_eq!(f.status, "failed", "{}", report.to_text());
}

#[test]
fn the_pieces_of_a_split_are_no_longer_than_the_text() {
    let src = "\
fn fields(line: Str) -> Int:
    ensures result >= 1 and result <= len(line) + 1
    return len(line.split(\",\"))

fn first_field(line: Str) -> Str:
    ensures len(result) <= len(line)
    return line.split(\",\")[0]

fn longest_line(s: Str) -> Int:
    ensures result >= 0 and result <= len(s)
    best = 0
    for l in s.lines():
        invariant best >= 0 and best <= len(s)
        if len(l) > best:
            best = len(l)
    return best
";
    let report = proved(src);
    for name in ["fields", "first_field", "longest_line"] {
        let f = function(&report, name);
        assert_eq!(f.status, "proved", "{name}: {}", report.to_text());
        assert!(f.no_error, "{name}: {}", report.to_text());
    }
}

#[test]
fn a_split_at_the_empty_text_may_give_no_pieces() {
    // `"".split("")` splits at white space and gives no pieces, so `[0]` can fail.
    let src = "\
fn first(line: Str, sep: Str) -> Str:
    ensures len(result) <= len(line)
    return line.split(sep)[0]
";
    let report = proved(src);
    let f = function(&report, "first");
    assert!(!f.no_error, "{}", report.to_text());
}
