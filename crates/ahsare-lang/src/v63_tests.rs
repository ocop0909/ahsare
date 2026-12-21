//! Tests for docs/DESIGN_V63.md: a `for` loop walks a text where it lies, `m.get(key, d)`
//! with a text key reads in place, and `Counter(xs)` counts in one native step.

use super::*;

fn out(src: &str) -> Vec<String> {
    match AhsareInterpreter::from_source_keeping_output(src) {
        Ok(interp) => interp.logs().to_vec(),
        Err((e, logs)) => panic!("program failed: {e}\nafter output {logs:?}\n{src}"),
    }
}

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

#[test]
fn a_loop_over_a_text_takes_each_character_once() {
    let src = "s = \"héllo wörld 日本\"\nn = 0\nout = []\nfor ch in s:\n    out.push(ch)\n    n += 1\nprint(n, len(s))\nprint(out[1], out[7], out[13])\nfor ch in \"\":\n    print(\"never\")\nfor ch in \"ab\":\n    for d in \"xy\":\n        print(ch + d)\n";
    assert_eq!(out(src), ["14 14", "é ö 本", "ax", "ay", "bx", "by"]);
}

#[test]
fn break_continue_and_a_text_changed_in_the_loop() {
    // The loop walks the text it was given; `s` taking a new value changes nothing.
    let src = "s = \"abcdef\"\nseen = \"\"\nfor ch in s:\n    s = s + \"z\"\n    if ch == \"b\":\n        continue\n    if ch == \"e\":\n        break\n    seen = seen + ch\nprint(seen, len(s))\n";
    assert_eq!(out(src), ["acd 11"]);
}

#[test]
fn a_long_text_loop_counts_its_letters() {
    // Long enough for the loop to get machine code and its fast case.
    let src = "freq = {}\nfor ch in \"abcab\" * 4000:\n    freq[ch] = freq.get(ch, 0) + 1\nprint(freq[\"a\"], freq[\"b\"], freq[\"c\"], len(freq))\n";
    assert_eq!(out(&python(src)), ["8000 8000 4000 3"]);
}

#[test]
fn get_with_a_default_reads_any_key() {
    let src = "m = {\"a\": 1, 2: \"two\", (1, 2): 3}\nprint(m.get(\"a\", 0), m.get(\"z\", 0), m.get(2, 0), m.get((1, 2), 0), m.get(\"\\u0000q\", 9))\n";
    assert_eq!(out(&python(src)), ["1 0 two 3 9"]);
}

#[test]
fn counter_counts_lists_texts_and_tuples() {
    let src = "from collections import Counter\nc = Counter([3, 1, 3, 2, 1, 3])\nprint(c[3], c[1], c[2], c[9], len(c))\nw = Counter(\"abracadabra\")\nprint(w[\"a\"], w[\"b\"], w[\"r\"], list(w.keys()))\nt = Counter([(1, 2), (1, 2), (3,)])\nprint(t[(1, 2)], len(Counter([])))\nm = Counter({\"x\": 4})\nprint(m[\"x\"])\n";
    assert_eq!(
        out(&python(src)),
        ["3 2 1 0 3", "5 2 2 ['a', 'b', 'r', 'c', 'd']", "2 0", "4"]
    );
}
