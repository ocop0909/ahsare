//! Deterministic property-based and fuzz tests for the Ahsare AI-DSL pipeline.

use crate::codegen::{
    compile_and_capture_bare_metal_outputs, deterministic_test_inputs, emit_bare_metal_c,
};
use crate::ir::lower_to_ir;
use crate::parser::{parse_ai_kernel, Activation, MatrixDType};
use crate::proof::verify_shapes;
use crate::reference::{compute_error_metrics, eval_ir_reference};
use crate::AiDslError;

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

    fn next_bool(&mut self) -> bool {
        (self.next_u64() & 1) == 1
    }

    fn choose<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.next_usize(items.len())]
    }
}

const ALL_ACTIVATIONS: [Activation; 7] = [
    Activation::Identity,
    Activation::Silu,
    Activation::Relu,
    Activation::Gelu,
    Activation::Tanh,
    Activation::Sigmoid,
    Activation::Softmax,
];

const TILE_SIZES: [usize; 4] = [16, 32, 64, 128];

#[derive(Clone, Copy)]
struct KernelSpec {
    two_proj: bool,
    act1: Activation,
    act2: Activation,
    use_unicode_op: bool,
    unfused: bool,
    bare: bool,
    noalloc: bool,
    tile: usize,
    dtype: MatrixDType,
    batch: usize,
    dim: usize,
    hidden: usize,
}

impl KernelSpec {
    fn to_source(self, idx: usize) -> String {
        let mut dirs = Vec::new();
        if self.bare {
            dirs.push("@bare".to_string());
        }
        if self.noalloc {
            dirs.push("@noalloc".to_string());
        }
        dirs.push(format!("@tile({})", self.tile));
        let dir_line = dirs.join(" ");
        let dt = self.dtype.as_str();
        let op = if self.use_unicode_op { "⊕" } else { "+^" };

        if self.two_proj {
            let body = if self.unfused
                && self.act1 == Activation::Identity
                && self.act2 == Activation::Identity
            {
                "rms(x) |> w1 |> w2".to_string()
            } else if self.unfused {
                format!(
                    "rms(x) |> w1 |> {} |> w2 |> {}",
                    self.act1.as_str(),
                    self.act2.as_str()
                )
            } else {
                format!(
                    "rms(x) |> (w1 {op} {}) |> (w2 {op} {})",
                    self.act1.as_str(),
                    self.act2.as_str()
                )
            };
            format!(
                "{dir_line}\nfn kern_{idx}[B,D,H](x:{dt}[B,D], w1:t158[D,H], w2:t158[H,D]) -> {dt}[B,D]:\n    {body}"
            )
        } else {
            let body = if self.unfused {
                if self.act1 == Activation::Identity {
                    "rms(x) |> w1".to_string()
                } else {
                    format!("rms(x) |> w1 |> {}", self.act1.as_str())
                }
            } else {
                format!("rms(x) |> (w1 {op} {})", self.act1.as_str())
            };
            format!(
                "{dir_line}\nfn kern_{idx}[B,D,H](x:{dt}[B,D], w1:t158[D,H]) -> {dt}[B,H]:\n    {body}"
            )
        }
    }

    fn last_activation(self) -> Activation {
        if self.two_proj {
            self.act2
        } else {
            self.act1
        }
    }
}

fn is_clang_missing_error(err: &AiDslError) -> bool {
    match err {
        AiDslError::ClangFailed(msg) => {
            msg.contains("failed to spawn `clang`") || msg.contains("No such file or directory")
        }
        _ => false,
    }
}

#[test]
fn property_random_kernels_match_reference_and_c99() {
    let mut rng = Xorshift64::new(0xA1D5_1F02_2026_0001);

    let mut specs = Vec::with_capacity(40);

    // Representative 12-kernel prefix covering 1-proj & 2-proj, all 7 activations,
    // ASCII (+^) & Unicode (⊕), aligned & odd dims, and multiple tile sizes.
    let rep_specs = [
        KernelSpec {
            two_proj: false,
            act1: Activation::Identity,
            act2: Activation::Identity,
            use_unicode_op: false,
            unfused: true,
            bare: true,
            noalloc: true,
            tile: 16,
            dtype: MatrixDType::F16,
            batch: 3,
            dim: 13,
            hidden: 19,
        },
        KernelSpec {
            two_proj: false,
            act1: Activation::Silu,
            act2: Activation::Identity,
            use_unicode_op: true,
            unfused: false,
            bare: true,
            noalloc: true,
            tile: 32,
            dtype: MatrixDType::F32,
            batch: 2,
            dim: 17,
            hidden: 29,
        },
        KernelSpec {
            two_proj: false,
            act1: Activation::Relu,
            act2: Activation::Identity,
            use_unicode_op: false,
            unfused: false,
            bare: true,
            noalloc: false,
            tile: 64,
            dtype: MatrixDType::F16,
            batch: 4,
            dim: 16,
            hidden: 32,
        },
        KernelSpec {
            two_proj: false,
            act1: Activation::Gelu,
            act2: Activation::Identity,
            use_unicode_op: true,
            unfused: true,
            bare: false,
            noalloc: true,
            tile: 128,
            dtype: MatrixDType::F32,
            batch: 1,
            dim: 23,
            hidden: 41,
        },
        KernelSpec {
            two_proj: false,
            act1: Activation::Tanh,
            act2: Activation::Identity,
            use_unicode_op: false,
            unfused: false,
            bare: true,
            noalloc: true,
            tile: 64,
            dtype: MatrixDType::F16,
            batch: 3,
            dim: 11,
            hidden: 25,
        },
        KernelSpec {
            two_proj: false,
            act1: Activation::Sigmoid,
            act2: Activation::Identity,
            use_unicode_op: true,
            unfused: false,
            bare: true,
            noalloc: true,
            tile: 32,
            dtype: MatrixDType::F32,
            batch: 2,
            dim: 31,
            hidden: 47,
        },
        KernelSpec {
            two_proj: false,
            act1: Activation::Softmax,
            act2: Activation::Identity,
            use_unicode_op: false,
            unfused: true,
            bare: true,
            noalloc: true,
            tile: 64,
            dtype: MatrixDType::F16,
            batch: 3,
            dim: 19,
            hidden: 37,
        },
        KernelSpec {
            two_proj: true,
            act1: Activation::Silu,
            act2: Activation::Identity,
            use_unicode_op: true,
            unfused: false,
            bare: true,
            noalloc: true,
            tile: 16,
            dtype: MatrixDType::F16,
            batch: 2,
            dim: 15,
            hidden: 27,
        },
        KernelSpec {
            two_proj: true,
            act1: Activation::Relu,
            act2: Activation::Sigmoid,
            use_unicode_op: false,
            unfused: false,
            bare: true,
            noalloc: true,
            tile: 32,
            dtype: MatrixDType::F32,
            batch: 3,
            dim: 21,
            hidden: 35,
        },
        KernelSpec {
            two_proj: true,
            act1: Activation::Gelu,
            act2: Activation::Tanh,
            use_unicode_op: true,
            unfused: false,
            bare: true,
            noalloc: true,
            tile: 64,
            dtype: MatrixDType::F16,
            batch: 4,
            dim: 24,
            hidden: 48,
        },
        KernelSpec {
            two_proj: true,
            act1: Activation::Identity,
            act2: Activation::Identity,
            use_unicode_op: false,
            unfused: true,
            bare: true,
            noalloc: true,
            tile: 128,
            dtype: MatrixDType::F32,
            batch: 2,
            dim: 37,
            hidden: 51,
        },
        KernelSpec {
            two_proj: true,
            act1: Activation::Tanh,
            act2: Activation::Softmax,
            use_unicode_op: true,
            unfused: false,
            bare: true,
            noalloc: true,
            tile: 64,
            dtype: MatrixDType::F16,
            batch: 3,
            dim: 29,
            hidden: 43,
        },
    ];
    specs.extend_from_slice(&rep_specs);

    // Remaining 28 randomized kernels for a total of 40.
    while specs.len() < 40 {
        let two_proj = rng.next_bool();
        let act1 = *rng.choose(&ALL_ACTIVATIONS);
        let act2 = *rng.choose(&ALL_ACTIVATIONS);
        let use_unicode_op = rng.next_bool();
        let unfused = rng.next_bool();
        let bare = rng.next_bool();
        let noalloc = rng.next_bool();
        let tile = *rng.choose(&TILE_SIZES);
        let dtype = if rng.next_bool() {
            MatrixDType::F16
        } else {
            MatrixDType::F32
        };
        let aligned = rng.next_bool();
        let batch = rng.range_inclusive(1, 4);
        let dim = if aligned {
            *[8usize, 16, 24, 32].get(rng.next_usize(4)).unwrap()
        } else {
            rng.range_inclusive(7, 37)
        };
        let hidden = if aligned {
            *[16usize, 24, 32, 48].get(rng.next_usize(4)).unwrap()
        } else {
            rng.range_inclusive(9, 51)
        };

        specs.push(KernelSpec {
            two_proj,
            act1,
            act2,
            use_unicode_op,
            unfused,
            bare,
            noalloc,
            tile,
            dtype,
            batch,
            dim,
            hidden,
        });
    }

    assert_eq!(specs.len(), 40);

    let mut clang_available = true;
    let mut c99_verified_count = 0usize;

    for (idx, spec) in specs.iter().enumerate() {
        let src = spec.to_source(idx);
        let kernel = parse_ai_kernel(&src)
            .unwrap_or_else(|e| panic!("kernel #{idx} failed to parse:\n{src}\nerr: {e}"));
        let proof = verify_shapes(&kernel)
            .unwrap_or_else(|e| panic!("kernel #{idx} failed verify_shapes:\n{src}\nerr: {e}"));
        assert!(proof.verified);

        let ir = lower_to_ir(&kernel)
            .unwrap_or_else(|e| panic!("kernel #{idx} failed lower_to_ir:\n{src}\nerr: {e}"));

        let (x, w1, w2) = deterministic_test_inputs(spec.batch, spec.dim, spec.hidden);
        let w2_opt = if spec.two_proj {
            Some(w2.as_slice())
        } else {
            None
        };
        let ref_out = eval_ir_reference(&ir, &x, spec.batch, spec.dim, spec.hidden, &w1, w2_opt)
            .unwrap_or_else(|e| panic!("kernel #{idx} eval_ir_reference failed: {e}"));

        let expected_cols = if spec.two_proj { spec.dim } else { spec.hidden };
        assert_eq!(
            ref_out.len(),
            spec.batch * expected_cols,
            "kernel #{idx} output length mismatch"
        );
        assert!(
            ref_out.iter().all(|v| v.is_finite()),
            "kernel #{idx} produced non-finite reference output"
        );

        if spec.last_activation() == Activation::Softmax {
            for b in 0..spec.batch {
                let row = &ref_out[b * expected_cols..(b + 1) * expected_cols];
                let sum: f32 = row.iter().sum();
                assert!(
                    (sum - 1.0).abs() <= 1e-4,
                    "kernel #{idx} row {b} softmax sum = {sum}"
                );
            }
        }

        // Differential C99 verification on the representative 12-kernel subset.
        if idx < 12 && clang_available {
            let out_path = std::env::temp_dir().join(format!(
                "ahsare_fuzz_c99_{}_{}",
                std::process::id(),
                idx
            ));
            match compile_and_capture_bare_metal_outputs(
                &kernel,
                spec.batch,
                spec.dim,
                spec.hidden,
                &out_path,
            ) {
                Ok((report, c_out)) => {
                    let _ = std::fs::remove_file(&report.output_path);
                    assert_eq!(c_out.len(), ref_out.len(), "kernel #{idx} C99 len mismatch");
                    let metrics = compute_error_metrics(&c_out, &ref_out);
                    assert_eq!(metrics.nan_count, 0, "kernel #{idx} produced NaNs");
                    assert_eq!(metrics.inf_count, 0, "kernel #{idx} produced Infs");
                    // C99 T-MAC quantizes activations to 6-bit integers (absmax / 63.0f),
                    // so unnormalized 2-projection outputs can differ by ~0.16 pointwise
                    // against the unquantized f64 reference while keeping rel_l2_err < 0.08.
                    assert!(
                        metrics.max_abs_err < 0.25,
                        "kernel #{idx} max_abs_err={} >= 0.25 ({:?})\nsrc:\n{}",
                        metrics.max_abs_err,
                        metrics,
                        src
                    );
                    assert!(
                        metrics.cosine_sim > 0.995,
                        "kernel #{idx} cosine_sim={} <= 0.995 ({:?})\nsrc:\n{}",
                        metrics.cosine_sim,
                        metrics,
                        src
                    );
                    assert!(
                        metrics.rel_l2_err < 0.08,
                        "kernel #{idx} rel_l2_err={} >= 0.08 ({:?})\nsrc:\n{}",
                        metrics.rel_l2_err,
                        metrics,
                        src
                    );
                    if spec.last_activation() == Activation::Softmax {
                        for b in 0..spec.batch {
                            let row = &c_out[b * expected_cols..(b + 1) * expected_cols];
                            let sum: f32 = row.iter().sum();
                            assert!(
                                (sum - 1.0).abs() <= 1e-4,
                                "kernel #{idx} C99 row {b} softmax sum = {sum}"
                            );
                        }
                    }
                    c99_verified_count += 1;
                }
                Err(err) if is_clang_missing_error(&err) => {
                    let _ = std::fs::remove_file(&out_path);
                    clang_available = false;
                }
                Err(err) => {
                    let _ = std::fs::remove_file(&out_path);
                    panic!("kernel #{idx} bare-metal C99 failed: {err}\nsrc:\n{src}");
                }
            }
        }
    }

    if clang_available {
        assert_eq!(c99_verified_count, 12);
    }
}

#[test]
fn fuzz_ai_dsl_parser_never_panics() {
    let mut rng = Xorshift64::new(0xFA22_A1D5_1000_0002);

    let seeds = [
        "@bare @noalloc @tile(64)\nfn ffn[B,D,H](x:f16[B,D], w1:t158[D,H], w2:t158[H,D]) -> f16[B,D]:\n    rms(x) |> (w1 ⊕ silu) |> w2",
        "@tile(16) fn p[B,D,H](x:f32[B,D], w1:t158[D,H]) -> f32[B,H]: rms(x) |> (w1 +^ relu)",
        "@bare @tile(128)\nfn s[B,D](x:f16[B,D], w1:sp24[D,D]) -> f16[B,D]:\n    rms(x) |> w1 |> softmax",
        "",
        "   \n\t// comment only\n# hash comment\n",
        "@tile(0) fn z[B,D](x:f16[B,D]) -> f16[B,D]: rms(x)",
        "@tile(99999999999999999999999) fn big[B,D](x:f16[B,D]) -> f16[B,D]: rms(x)",
        "@tile(-16) fn neg[B,D](x:f16[B,D]) -> f16[B,D]: rms(x)",
        "@bare(1) @noalloc(true) @unknown fn u() -> f16[B]: x",
        "fn zero_dim[0,0](x:f16[0,0]) -> f16[0,0]: rms(x)",
        "fn deep[B,D](x:f16[B,D]) -> f16[B,D]: ((((((((((((rms(x)))))))))))) |> (w1 ⊕ gelu)",
        "fn unicode_💀[B,D](x:f16[B,D], w1:t158[D,H]) -> f16[B,H]: rms(x) |> (w1 ⊕ ğüşiöç)",
        "fn missing_colon[B,D](x:f16[B,D]) -> f16[B,D]",
        "fn empty_body[B,D](x:f16[B,D]) -> f16[B,D]:   ",
        "fn unclosed[B,D(x:f16[B,D] -> f16[B,D]: rms(x) |>",
        "fn bad_dims[B,D](x:f16[B,D,K], w1:t158[D]) -> f16[]: rms(x) |> w1 |> w2 |> w3",
    ];

    let mut inputs: Vec<String> = seeds.iter().map(|s| (*s).to_string()).collect();

    let fragments = [
        "@bare ",
        "@noalloc ",
        "@tile(0) ",
        "@tile(24) ",
        "@tile(64) ",
        "@",
        "fn ",
        "->",
        "|>",
        "⊕",
        "+^",
        "rms(",
        "(((",
        ")))",
        "[[[",
        "]]]",
        ":::",
        "f16[B,D]",
        "t158[0,0]",
        "sp24[B,H]",
        "ğüşiöç",
        "🚀",
        "\0",
        "\n",
    ];

    while inputs.len() < 150 {
        let base = &seeds[rng.next_usize(seeds.len())];
        let mut chars: Vec<char> = base.chars().collect();
        let mutation_kind = rng.next_usize(6);

        match mutation_kind {
            0 if !chars.is_empty() => {
                // Truncation at a random char boundary
                let cut = rng.next_usize(chars.len());
                chars.truncate(cut);
            }
            1 if !chars.is_empty() => {
                // Random deletions
                let count = rng.range_inclusive(1, 6.min(chars.len()));
                for _ in 0..count {
                    if !chars.is_empty() {
                        let idx = rng.next_usize(chars.len());
                        chars.remove(idx);
                    }
                }
            }
            2 => {
                // Random fragment insertion
                let frag = fragments[rng.next_usize(fragments.len())];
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
                // Deep nesting stress
                let depth = rng.range_inclusive(20, 80);
                let open: String = "(".repeat(depth);
                let close: String = ")".repeat(depth);
                let s = format!(
                    "@bare @tile(64)\nfn nest[B,D,H](x:f16[B,D], w1:t158[D,H]) -> f16[B,H]:\n    {open}rms(x){close} |> {open}w1 ⊕ silu{close}"
                );
                inputs.push(s);
                continue;
            }
            4 => {
                // Weird tile / zero dims / unmatched brackets
                let weird_tile = rng.next_u64();
                let s = format!(
                    "@tile({weird_tile})\nfn weird[0,D](x:f16[0,D], w1:t158[D,0]) -> f16[0,0]:\n    rms(x) |> (w1 ⊕ softmax)"
                );
                inputs.push(s);
                continue;
            }
            _ => {
                // Random byte/char scramble
                for _ in 0..rng.range_inclusive(1, 12) {
                    let ch = match rng.next_usize(8) {
                        0 => '(',
                        1 => ')',
                        2 => '[',
                        3 => ']',
                        4 => ':',
                        5 => '⊕',
                        6 => 'ö',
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

    assert!(inputs.len() >= 150);

    for (idx, src) in inputs.iter().enumerate() {
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if let Ok(kernel) = parse_ai_kernel(src) {
                let _ = verify_shapes(&kernel);
                let _ = lower_to_ir(&kernel);
                let _ = emit_bare_metal_c(&kernel);
            }
        }));
        assert!(
            res.is_ok(),
            "AI-DSL pipeline panicked on fuzz input #{idx}:\n{src:?}"
        );
    }
}
