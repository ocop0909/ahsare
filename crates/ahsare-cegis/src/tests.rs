//! Unit tests for `ahsare-cegis`.

use crate::{CegisError, CegisSynthesizer, IntentSpec};
use ahsare_ast::{BinOp, Expr, TypeExpr};
use ahsare_contracts::{ContractSpec, ContractVerifier, VerificationOutcome};
use ahsare_types::TypeChecker;

fn default_contract(min_param0: i64, max_param0: i64, min_result: Option<i64>) -> ContractSpec {
    ContractSpec {
        min_param0,
        max_param0,
        min_result,
        max_result: None,
        max_solver_ms: 200,
    }
}

#[test]
fn synthesizes_turkish_multiply_intent() {
    let spec = IntentSpec {
        prompt: "iki sayıyı çarp".to_string(),
        contract: default_contract(1, 10, Some(1)),
        fn_name: "carp".to_string(),
    };

    let result = CegisSynthesizer::synthesize(&spec).expect("multiply synthesis should succeed");
    assert_eq!(result.func.name, "carp");
    assert_eq!(result.proof_hash, result.func.semantic_hash());
    assert!(matches!(
        result.func.body,
        Expr::BinOp { op: BinOp::Mul, .. }
    ));

    let checked_ty = TypeChecker::new()
        .check_fn(&result.func)
        .expect("synthesized function must pass TypeChecker");
    assert_eq!(checked_ty, TypeExpr::Int64);

    assert!(matches!(
        ContractVerifier::verify(&result.func, &spec.contract),
        VerificationOutcome::Proven { .. }
    ));
}

#[test]
fn synthesizes_turkish_abs_diff_and_prunes_naive_subtraction() {
    let spec = IntentSpec {
        prompt: "iki sayının mutlak farkını al".to_string(),
        contract: default_contract(-10, 10, Some(0)),
        fn_name: "mutlak_fark".to_string(),
    };

    let result =
        CegisSynthesizer::synthesize(&spec).expect("abs diff synthesis should succeed");
    assert_eq!(result.func.name, "mutlak_fark");
    assert!(
        result.counterexamples_pruned >= 1,
        "expected naive subtraction candidate(s) to be pruned, got {}",
        result.counterexamples_pruned
    );
    assert!(result.iterations > result.counterexamples_pruned);
    assert_eq!(result.proof_hash, result.func.semantic_hash());
    assert!(matches!(result.func.body, Expr::Block(_)));

    let checked_ty = TypeChecker::new()
        .check_fn(&result.func)
        .expect("synthesized abs diff must pass TypeChecker");
    assert_eq!(checked_ty, TypeExpr::Int64);

    assert!(matches!(
        ContractVerifier::verify(&result.func, &spec.contract),
        VerificationOutcome::Proven { .. }
    ));
}

#[test]
fn narrow_contract_on_difference_prunes_subtraction_and_selects_abs_diff() {
    let spec = IntentSpec {
        prompt: "subtract two numbers".to_string(),
        contract: default_contract(-25, 25, Some(0)),
        fn_name: "non_neg_diff".to_string(),
    };

    let result = CegisSynthesizer::synthesize(&spec)
        .expect("narrow contract should prune a - b and select |a - b|");
    assert_eq!(result.counterexamples_pruned, 1);
    assert_eq!(result.iterations, 2);
    assert!(matches!(result.func.body, Expr::Block(_)));

    TypeChecker::new()
        .check_fn(&result.func)
        .expect("type check must succeed");
}

#[test]
fn supports_turkish_and_english_arithmetic_and_guarded_division() {
    let cases = [
        ("topla", default_contract(-5, 5, None)),
        ("sum two ints", default_contract(0, 10, Some(0))),
        ("maksimum değer", default_contract(-5, 5, None)),
        ("minimum value", default_contract(-5, 5, None)),
        ("absolute value", default_contract(-10, 10, Some(0))),
        ("iki sayıyı böl", default_contract(-10, 10, None)),
    ];

    for (prompt, contract) in cases {
        let spec = IntentSpec {
            prompt: prompt.to_string(),
            contract,
            fn_name: "synth_fn".to_string(),
        };
        let res = CegisSynthesizer::synthesize(&spec)
            .unwrap_or_else(|e| panic!("prompt `{prompt}` failed: {e}"));
        TypeChecker::new()
            .check_fn(&res.func)
            .expect("synthesized function must pass TypeChecker");
        assert!(matches!(
            ContractVerifier::verify(&res.func, &spec.contract),
            VerificationOutcome::Proven { .. }
        ));
    }

    // Division over [-10, 10] specifically prunes unguarded `a / b` due to division by zero.
    let div_spec = IntentSpec {
        prompt: "divide a by b".to_string(),
        contract: default_contract(-10, 10, None),
        fn_name: "safe_div".to_string(),
    };
    let div_res = CegisSynthesizer::synthesize(&div_spec).expect("guarded division succeeds");
    assert_eq!(div_res.counterexamples_pruned, 1);
}

#[test]
fn returns_no_satisfying_candidate_when_contract_is_impossible() {
    let spec = IntentSpec {
        prompt: "iki sayıyı topla".to_string(),
        contract: ContractSpec {
            min_param0: 5,
            max_param0: 10,
            min_result: None,
            max_result: Some(4),
            max_solver_ms: 200,
        },
        fn_name: "impossible_add".to_string(),
    };

    let err = CegisSynthesizer::synthesize(&spec).expect_err("impossible contract must fail");
    assert_eq!(
        err,
        CegisError::NoSatisfyingCandidate {
            prompt: "iki sayıyı topla".to_string(),
            pruned: 1,
        }
    );
}
