//! Regression tests for kernel-signature soundness and concrete dimension binding.
//!
//! Every case here used to be accepted by the shape prover and then compiled into code whose
//! behaviour contradicted the source (a fresh unconstrained dimension, a dense weight executed
//! as packed ternary, an output of the wrong width, ...). They must now be rejected with a
//! precise error, or compile into code that matches the reference interpreter.

use crate::{
    compile_and_capture_bare_metal_outputs, compute_error_metrics, deterministic_test_inputs,
    emit_bare_metal_c, eval_ir_reference, lower_to_ir, parse_ai_kernel, verify_shapes, AiDslError,
};

fn signature_error(src: &str) -> String {
    let kernel = parse_ai_kernel(src).expect("source must be syntactically valid");
    match verify_shapes(&kernel) {
        Err(AiDslError::InvalidSignature(msg)) => msg,
        other => panic!("expected InvalidSignature for `{src}`, got {other:?}"),
    }
}

fn lowering_error(src: &str) -> String {
    let kernel = parse_ai_kernel(src).expect("source must be syntactically valid");
    verify_shapes(&kernel).expect("shape proof must succeed before lowering is attempted");
    match lower_to_ir(&kernel) {
        Err(AiDslError::UnsupportedOperation(msg)) => msg,
        other => panic!("expected UnsupportedOperation for `{src}`, got {other:?}"),
    }
}

#[test]
fn undeclared_symbolic_dimension_is_rejected() {
    let msg = signature_error("fn f[B,D](x:f32[B,D], w1:t158[D,Q]) -> f32[B,Q]: rms(x) |> w1");
    assert!(msg.contains("`Q`"), "{msg}");
    assert!(msg.contains("not declared"), "{msg}");

    // No symbolic dimension list at all means every symbol is undeclared.
    let msg = signature_error("fn f(x:f32[B,D], w1:t158[D,H]) -> f32[B,H]: rms(x) |> w1");
    assert!(msg.contains("`B`"), "{msg}");

    // The return type is checked with the same rule as the parameters.
    let msg = signature_error("fn f[B,D,H](x:f32[B,D], w1:t158[D,H]) -> f32[B,Z]: rms(x) |> w1");
    assert!(msg.contains("`Z`") && msg.contains("return type"), "{msg}");
}

#[test]
fn duplicate_and_malformed_declarations_are_rejected() {
    let msg = signature_error("fn f[B,B,D](x:f32[B,D], w1:t158[D,D]) -> f32[B,D]: rms(x) |> w1");
    assert!(msg.contains("declared more than once"), "{msg}");

    let msg = signature_error("fn f[B,D,H](x:f32[B,D], x:t158[D,H]) -> f32[B,H]: rms(x) |> x");
    assert!(msg.contains("parameter `x`"), "{msg}");

    let msg = signature_error("fn f[0,D](x:f32[0,D], w1:t158[D,D]) -> f32[0,D]: rms(x) |> w1");
    assert!(msg.contains("must start with a letter"), "{msg}");

    let msg = signature_error("fn f[B,D](x:f32[B,D], 9w:t158[D,D]) -> f32[B,D]: rms(x) |> 9w");
    assert!(msg.contains("parameter name `9w`"), "{msg}");

    // A zero-sized literal dimension is never a valid tensor extent.
    let msg = signature_error("fn f[B,D](x:f32[B,0], w1:t158[0,D]) -> f32[B,D]: rms(x) |> w1");
    assert!(msg.contains("positive integer literal"), "{msg}");
}

#[test]
fn non_float_activations_and_return_types_are_rejected() {
    let msg = lowering_error("fn f[B,D,H](x:t158[B,D], w1:t158[D,H]) -> f32[B,H]: rms(x) |> w1");
    assert!(
        msg.contains("rms() input `x`") && msg.contains("t158"),
        "{msg}"
    );

    let msg = lowering_error("fn f[B,D,H](x:i8[B,D], w1:t158[D,H]) -> f32[B,H]: rms(x) |> w1");
    assert!(msg.contains("i8"), "{msg}");

    let msg = lowering_error(
        "fn f[B,D,H](x:f32[B,D], w1:t158[D,H], w2:t158[H,D]) -> i8[B,D]: rms(x) |> w1 |> w2",
    );
    assert!(msg.contains("return dtype i8"), "{msg}");
}

#[test]
fn weight_aliasing_is_rejected() {
    // The rms() input cannot double as a projection weight.
    let msg = lowering_error("fn f[D](x:f32[D,D]) -> f32[D,D]: rms(x) |> x");
    assert!(msg.contains("cannot also be used as a weight"), "{msg}");

    // One weight feeding two projections would need the same matrix in both weight slots.
    let msg = lowering_error("fn f[B,D](x:f32[B,D], w1:t158[D,D]) -> f32[B,D]: rms(x) |> w1 |> w1");
    assert!(msg.contains("more than one projection"), "{msg}");
}

#[test]
fn second_projection_must_map_back_to_input_dimension() {
    let msg = lowering_error(
        "fn f[B,D,H,K](x:f32[B,D], w1:t158[D,H], w2:t158[H,K]) -> f32[B,K]: rms(x) |> w1 |> w2",
    );
    assert!(msg.contains("`w2`") && msg.contains("`K`"), "{msg}");
}

#[test]
fn non_ternary_weights_are_rejected_by_c99_but_evaluated_by_the_reference() {
    for dtype in ["f32", "f16", "i8", "sp24", "lr"] {
        let src = format!("fn f[B,D,H](x:f32[B,D], w1:{dtype}[D,H]) -> f32[B,H]: rms(x) |> w1");
        let kernel = parse_ai_kernel(&src).unwrap();
        let ir = lower_to_ir(&kernel).expect("dense weights lower to IR");

        match emit_bare_metal_c(&kernel) {
            Err(AiDslError::UnsupportedOperation(msg)) => {
                assert!(msg.contains("`w1`") && msg.contains(dtype), "{msg}");
            }
            other => panic!("C99 must refuse a {dtype} weight, got {other:?}"),
        }

        let (x, w1, _) = deterministic_test_inputs(2, 4, 6);
        let out = eval_ir_reference(&ir, &x, 2, 4, 6, &w1, None).unwrap();
        assert_eq!(out.len(), 2 * 6);
    }
}

#[test]
fn shared_symbol_forces_equal_concrete_sizes() {
    let src = "@tile(64)\nfn sq[B,D](x:f32[B,D], w1:t158[D,D]) -> f32[B,D]: rms(x) |> (w1 +^ relu)";
    let kernel = parse_ai_kernel(src).unwrap();
    let ir = lower_to_ir(&kernel).unwrap();
    assert_eq!(ir.dim_symbol, "D");
    assert_eq!(ir.hidden_symbol, "D");

    // dim != hidden contradicts `w1:t158[D,D]` in every backend entry point.
    let (x, w1, _) = deterministic_test_inputs(2, 8, 16);
    let err = eval_ir_reference(&ir, &x, 2, 8, 16, &w1, None).unwrap_err();
    assert!(
        matches!(&err, AiDslError::ShapeMismatch { step, .. } if step == "dimension binding"),
        "{err:?}"
    );
    let out_path = std::env::temp_dir().join(format!("ahsare_sq_bad_{}", std::process::id()));
    let err = compile_and_capture_bare_metal_outputs(&kernel, 2, 8, 16, &out_path).unwrap_err();
    assert!(matches!(err, AiDslError::ShapeMismatch { .. }), "{err:?}");
    assert!(
        !out_path.exists(),
        "no binary may be produced for a rejected binding"
    );

    // The emitted C carries the same constraint for standalone builds.
    let c_src = emit_bare_metal_c(&kernel).unwrap();
    assert!(c_src.contains("#define AHSARE_HIDDEN AHSARE_DIM"));
    assert!(c_src.contains("ahsare_assert_dim_eq_hidden[(AHSARE_DIM == AHSARE_HIDDEN) ? 1 : -1]"));

    // dim == hidden compiles and matches the reference with the declared [B,D] output width.
    let (batch, dim) = (3, 33);
    let (x, w1, _) = deterministic_test_inputs(batch, dim, dim);
    let ref_out = eval_ir_reference(&ir, &x, batch, dim, dim, &w1, None).unwrap();
    let out_path = std::env::temp_dir().join(format!("ahsare_sq_ok_{}", std::process::id()));
    let (report, c_out) =
        compile_and_capture_bare_metal_outputs(&kernel, batch, dim, dim, &out_path).unwrap();
    assert_eq!(c_out.len(), batch * dim);
    let metrics = compute_error_metrics(&c_out, &ref_out);
    assert_eq!(metrics.nan_count + metrics.inf_count, 0);
    assert!(metrics.cosine_sim > 0.995, "{metrics:?}");
    let _ = std::fs::remove_file(&report.output_path);
}

#[test]
fn literal_dimensions_become_defaults_and_are_enforced() {
    let src =
        "@tile(32)\nfn lit[B](x:f32[B,24], w1:t158[24,40]) -> f32[B,40]: rms(x) |> (w1 +^ silu)";
    let kernel = parse_ai_kernel(src).unwrap();
    let ir = lower_to_ir(&kernel).unwrap();
    assert_eq!(
        (ir.dim_symbol.as_str(), ir.hidden_symbol.as_str()),
        ("24", "40")
    );

    let c_src = emit_bare_metal_c(&kernel).unwrap();
    assert!(c_src.contains("#define AHSARE_DIM 24"));
    assert!(c_src.contains("#define AHSARE_HIDDEN 40"));
    assert!(c_src.contains("ahsare_assert_dim_literal[(AHSARE_DIM == 24) ? 1 : -1]"));
    assert!(c_src.contains("ahsare_assert_hidden_literal[(AHSARE_HIDDEN == 40) ? 1 : -1]"));

    assert!(ir.check_concrete_dims(5, 24, 40).is_ok());
    for (batch, dim, hidden) in [(5, 25, 40), (5, 24, 41), (0, 24, 40)] {
        let err = ir.check_concrete_dims(batch, dim, hidden).unwrap_err();
        assert!(matches!(err, AiDslError::ShapeMismatch { .. }), "{err:?}");
    }

    // The standalone C build refuses contradicting -D sizes at compile time.
    let out_path = std::env::temp_dir().join(format!("ahsare_lit_{}", std::process::id()));
    let (x, w1, _) = deterministic_test_inputs(5, 24, 40);
    let ref_out = eval_ir_reference(&ir, &x, 5, 24, 40, &w1, None).unwrap();
    let (report, c_out) =
        compile_and_capture_bare_metal_outputs(&kernel, 5, 24, 40, &out_path).unwrap();
    assert_eq!(c_out.len(), 5 * 40);
    let metrics = compute_error_metrics(&c_out, &ref_out);
    assert!(metrics.cosine_sim > 0.995, "{metrics:?}");
    let _ = std::fs::remove_file(&report.output_path);

    let c_path = std::env::temp_dir().join(format!("ahsare_lit_{}.c", std::process::id()));
    std::fs::write(&c_path, &c_src).unwrap();
    let bad_bin = std::env::temp_dir().join(format!("ahsare_lit_bad_{}", std::process::id()));
    let status = std::process::Command::new("clang")
        .args(["-std=c99", "-O1", "-DAHSARE_DIM=25"])
        .arg(&c_path)
        .arg("-o")
        .arg(&bad_bin)
        .arg("-lm")
        .output()
        .expect("clang must be available for C99 backend tests");
    let _ = std::fs::remove_file(&c_path);
    let _ = std::fs::remove_file(&bad_bin);
    assert!(
        !status.status.success(),
        "clang must reject -DAHSARE_DIM=25 for a kernel declaring dim = 24"
    );
    assert!(String::from_utf8_lossy(&status.stderr).contains("ahsare_assert_dim_literal"));
}

#[test]
fn output_width_follows_the_projection_count() {
    let one = lower_to_ir(
        &parse_ai_kernel("fn p[B,D,H](x:f32[B,D], w1:t158[D,H]) -> f32[B,H]: rms(x) |> w1")
            .unwrap(),
    )
    .unwrap();
    assert_eq!(one.output_cols(256, 512), 512);

    let two = lower_to_ir(
        &parse_ai_kernel(
            "fn p[B,D,H](x:f32[B,D], w1:t158[D,H], w2:t158[H,D]) -> f32[B,D]: rms(x) |> w1 |> w2",
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(two.output_cols(256, 512), 256);
}
