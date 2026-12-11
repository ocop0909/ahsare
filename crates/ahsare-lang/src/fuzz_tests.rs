//! Deterministic fuzz and robustness tests for the bilingual Ahsare language pipeline.

use crate::{emit_general_c99, format_source, trace_source, AhsareInterpreter};

/// Deterministic Xorshift64 PRNG with zero external dependencies.
struct Xorshift64(u64);

impl Xorshift64 {
    fn new(seed: u64) -> Self {
        Self(if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        })
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn next_usize(&mut self, bound: usize) -> usize {
        (self.next_u64() % (bound as u64)) as usize
    }

    fn range_inclusive(&mut self, lo: usize, hi: usize) -> usize {
        lo + self.next_usize(hi - lo + 1)
    }
}

fn bilingual_seed_corpus() -> Vec<&'static str> {
    vec![
        // English let / fn / units / if-else / loops / arrays / maps
        r#"let price = 100 USD
let dist = 50 Meter
let items = [1, 2, 3, 4]
let cfg = {"lang": "en", "limit": 10}

fn main():
    let total = 0
    for x in items:
        if x > 1:
            total += x
        else:
            total += 1
    return total
"#,
        // Turkish tanım / işlev / döngü / eğer-değilse / gizli / yetki
        r#"tanım butce = 100 USD
tanım yol = 50 Meter

işlev ana():
    değişken i = 0
    değişken toplam = 0
    döngü i < 5:
        eğer i % 2 == 0:
            toplam += i
        değilse:
            toplam += 1
        i += 1
    döndür toplam
"#,
        // Bilingual secret & capability signatures
        r#"fn verify(pin):
    let s = secret(4242)
    return pin == s

işlev gizli_is() yetki Net:
    tanım k = gizli("parola-ğüşiöç")
    tanım m = 100 USD + 25 USD
    döndür m
"#,
        // Adversarial near-miss keywords (kullanır, miktar, 50 m)
        r#"fn test_units():
    let x = 50 m
    let miktar = 100 USD
    return miktar

işlev ag() kullanır Net:
    döndür 1
"#,
        // Maps, lists, indexing, string interpolation
        r#"fn collections():
    let arr = [10, 20, 30]
    let mp = {"a": 1, "b": 2}
    arr[0] = 99
    mp["c"] = 3
    let msg = "len={arr.len()} val={mp[\"a\"]}"
    return msg
"#,
        // UI view and route
        r#"sync var sayac = 0
ekran AnaEkran():
    VStack:
        Title("Sayaç: {sayac}")
        Button("Artır", || sayac += 1)

route GET "/health":
    return "ok:{sayac}"
"#,
    ]
}

fn build_mutated_inputs(seeds: &[&'static str], count: usize, seed: u64) -> Vec<String> {
    let mut rng = Xorshift64::new(seed);
    let mut inputs: Vec<String> = seeds.iter().map(|s| (*s).to_string()).collect();

    // Explicit edge-case inputs
    let edge_cases = [
        "",
        "   \n\t\n",
        "\"",
        "'",
        "\"unclosed string {x",
        "fn unclosed(a, b:\n    return [1, 2, {\"k\": 3",
        "let x = 99999999999999999999999999999999999999",
        "let y = -9223372036854775808\nlet z = 1e308\nlet w = 1e999\nlet tiny = 0.0000000000000001",
        "let nan_like = NaN\nlet inf_like = inf\nlet u = \"merhaba dünya 🚀 ğüşiöç ĞÜŞİÖÇ αβγ ⊕ ∀\"",
        "fn leak() uses Net:\n    print(secret(123))\n    print(gizli(\"abc\"))",
        "işlev sizdir() kullanır Yok:\n    tanım x = gizli(42)\n    yaz(\"{x}\")",
        "fn bad_cap() uses UnknownCap, Net, Fs:\n    return 50 m + 100 USD",
        &format!("fn deep_parens():\n    return {}1{}", "(".repeat(80), ")".repeat(80)),
    ];
    for case in edge_cases {
        inputs.push(case.to_string());
    }

    let snippets = [
        "\"",
        "'",
        "(",
        ")",
        "[",
        "]",
        "{",
        "}",
        ":",
        "\n    ",
        "\n\t",
        "let ",
        "tanım ",
        "gizli(",
        "secret(",
        "kullanır Net",
        "yetki Net",
        "uses Net",
        "100 USD",
        "50 m",
        "50 Meter",
        "miktar",
        "9999999999999999999999",
        "1e999",
        "ğüşiöç",
        "🚀",
        "\0",
    ];

    let target_total = seeds.len() + count;
    while inputs.len() < target_total {
        let base = seeds[rng.next_usize(seeds.len())];
        let mut chars: Vec<char> = base.chars().collect();
        match rng.next_usize(7) {
            0 if !chars.is_empty() => {
                // Char-boundary safe truncation
                let cut = rng.next_usize(chars.len());
                chars.truncate(cut);
            }
            1 if !chars.is_empty() => {
                // Random deletions
                let n = rng.range_inclusive(1, 10.min(chars.len()));
                for _ in 0..n {
                    if !chars.is_empty() {
                        let idx = rng.next_usize(chars.len());
                        chars.remove(idx);
                    }
                }
            }
            2 => {
                // Random fragment insertion
                let frag = snippets[rng.next_usize(snippets.len())];
                let pos = if chars.is_empty() {
                    0
                } else {
                    rng.next_usize(chars.len() + 1)
                };
                for (offset, ch) in frag.chars().enumerate() {
                    chars.insert(pos + offset, ch);
                }
            }
            3 => {
                // Deeply nested parentheses
                let depth = rng.range_inclusive(25, 90);
                inputs.push(format!(
                    "fn deep_p():\n    return {}42{}",
                    "(".repeat(depth),
                    ")".repeat(depth)
                ));
                continue;
            }
            4 => {
                // Deeply nested if blocks
                let depth = rng.range_inclusive(10, 40);
                let mut block = String::from("fn deep_b():\n");
                for lvl in 0..depth {
                    block.push_str(&"    ".repeat(lvl + 1));
                    block.push_str("if true:\n");
                }
                block.push_str(&"    ".repeat(depth + 1));
                block.push_str("return 1\n");
                inputs.push(block);
                continue;
            }
            5 => {
                // Adversarial secret/uses/unit combinations
                let cap = ["Net", "Fs", "Invalid", "kullanır", "yetki", ""][rng.next_usize(6)];
                let kw = if rng.next_usize(2) == 0 {
                    "uses"
                } else {
                    "yetki"
                };
                let expr = [
                    "secret(gizli(1))",
                    "100 USD + 50 Meter",
                    "9223372036854775807 + 1",
                    "\"unterminated {secret(1)",
                    "1.0 / 0.0",
                ][rng.next_usize(5)];
                inputs.push(format!("fn adv() {kw} {cap}:\n    return {expr}\n"));
                continue;
            }
            _ => {
                // Random character mutations including non-ASCII UTF-8
                let ops = rng.range_inclusive(1, 16);
                for _ in 0..ops {
                    let ch = match rng.next_usize(10) {
                        0 => '"',
                        1 => '{',
                        2 => '}',
                        3 => '(',
                        4 => ')',
                        5 => ':',
                        6 => 'ğ',
                        7 => 'ü',
                        8 => '🚀',
                        _ => char::from_u32((rng.next_u64() % 95 + 32) as u32).unwrap_or('x'),
                    };
                    if chars.is_empty() {
                        chars.push(ch);
                    } else {
                        let idx = rng.next_usize(chars.len());
                        chars[idx] = ch;
                    }
                }
            }
        }
        inputs.push(chars.into_iter().collect());
    }

    inputs
}

#[test]
fn fuzz_ahsare_lang_pipeline_never_panics() {
    let seeds = bilingual_seed_corpus();
    let inputs = build_mutated_inputs(&seeds, 220, 0xA45A_3E1A_0000_0001);
    assert!(inputs.len() >= 220);

    for (idx, src) in inputs.iter().enumerate() {
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = format_source(src);
            let _ = AhsareInterpreter::from_source(src);
            let _ = emit_general_c99(src, "fuzz_input.ahsr");
            let _ = trace_source(src);
        }));
        assert!(
            res.is_ok(),
            "ahsare-lang pipeline panicked on fuzz input #{idx}:\n{src:?}"
        );
    }
}

#[test]
fn fuzz_interpreter_run_bounded_never_panics() {
    let curated_valid = [
        r#"let a = 100 USD
let b = 25 USD
fn main():
    return a - b
"#,
        r#"tanım mesafe = 50 Meter
tanım sure = 2 Second
işlev ana():
    değişken hiz = mesafe / sure
    döndür hiz
"#,
        r#"fn sum_loop():
    let s = 0
    let i = 0
    while i < 20:
        s += i
        i += 1
    return s
"#,
        r#"işlev liste_harita():
    tanım l = [1, 2, 3]
    tanım m = {"anahtar": 42}
    döndür l[1] + m["anahtar"]
"#,
        r#"fn check_secret(x):
    let tok = secret(1234)
    return x == tok
"#,
        r#"sync var v = 1
ekran Sayfa():
    VStack:
        Title("Deger: {v}")
        Button("Artır", || v += 1)
"#,
        r#"let x = 10
let y = 20
let z = x + y
"#,
    ];

    let mut rng = Xorshift64::new(0xA45A_3E1A_0000_0002);
    let mut inputs: Vec<String> = curated_valid.iter().map(|s| (*s).to_string()).collect();

    // Generate 120 bounded mutations of the valid snippets (including runtime error triggers
    // like division by zero, out-of-bounds indexing, unit mismatch, and loop bound stress).
    let runtime_mutations = [
        "\nlet err = 1 / 0\n",
        "\nlet arr = [1]\nlet oob = arr[99]\n",
        "\nfn inf():\n    while true:\n        let x = 1\n",
        "\nlet bad_unit = 100 USD + 50 Meter\n",
        "\nlet s = secret(99)\nprint(s)\n",
        "\nfn rec(n):\n    return rec(n + 1)\n",
        " + 0",
        " * 1",
    ];

    for i in 0..120 {
        let base = curated_valid[rng.next_usize(curated_valid.len())];
        let mut s = base.to_string();
        if i % 3 == 0 {
            s.push_str(runtime_mutations[rng.next_usize(runtime_mutations.len())]);
        } else if i % 3 == 1 {
            // Mutate a line deterministically
            let frag = runtime_mutations[rng.next_usize(runtime_mutations.len())];
            let mut chars: Vec<char> = s.chars().collect();
            let pos = rng.next_usize(chars.len() + 1);
            for (off, ch) in frag.chars().enumerate() {
                chars.insert(pos + off, ch);
            }
            s = chars.into_iter().collect();
        } else {
            // Truncate or tweak numeric literal
            let mut chars: Vec<char> = s.chars().collect();
            if !chars.is_empty() {
                let cut = rng.range_inclusive(1, chars.len());
                chars.truncate(cut);
            }
            s = chars.into_iter().collect();
        }
        inputs.push(s);
    }

    for (idx, src) in inputs.iter().enumerate() {
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let run_once = || -> Result<Option<String>, String> {
                let mut interp = match AhsareInterpreter::from_source(src) {
                    Ok(it) => it,
                    Err(err) => return Err(format!("{err:?}")),
                };
                let _ = interp.render_ui();
                let _ = interp.lower_to_binary_ast("fuzz_mod");
                let _ = interp.semantic_hash();

                let entry_res = if interp.has_fn("ana") {
                    interp.eval_fn("ana", &[])
                } else if interp.has_fn("main") {
                    interp.eval_fn("main", &[])
                } else if !interp.has_top_stmts() {
                    if let Some(first) = interp.first_fn_name().map(str::to_string) {
                        interp.eval_fn(&first, &[])
                    } else {
                        return Ok(None);
                    }
                } else {
                    return Ok(None);
                };

                match entry_res {
                    Ok(val) => Ok(Some(format!("{val}"))),
                    Err(err) => Err(format!("{err:?}")),
                }
            };

            let first = run_once();
            let second = run_once();
            assert_eq!(
                first, second,
                "interpreter execution was non-deterministic for input #{idx}"
            );

            let trace_a = trace_source(src)
                .map(|r| r.return_value.to_string())
                .map_err(|e| format!("{e:?}"));
            let trace_b = trace_source(src)
                .map(|r| r.return_value.to_string())
                .map_err(|e| format!("{e:?}"));
            assert_eq!(
                trace_a, trace_b,
                "trace_source execution was non-deterministic for input #{idx}"
            );
        }));
        assert!(
            res.is_ok(),
            "ahsare-lang bounded execution panicked on input #{idx}:\n{src:?}"
        );
    }
}
