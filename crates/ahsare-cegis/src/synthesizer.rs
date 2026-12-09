//! Counterexample-guided inductive synthesizer (CEGIS) for Turkish and English intents.

use crate::CegisError;
use ahsare_ast::{BinOp, CapabilityMask, Expr, FnDef, NodeHash, Ownership, Param, TypeExpr};
use ahsare_contracts::{ContractSpec, ContractVerifier, VerificationOutcome};
use ahsare_types::TypeChecker;

/// Natural-language synthesis specification paired with a formal [`ContractSpec`].
#[derive(Clone, Eq, PartialEq, Hash, Debug)]
pub struct IntentSpec {
    /// Natural-language intent prompt in Turkish or English.
    pub prompt: String,
    /// Input domain and output postcondition bounds to satisfy.
    pub contract: ContractSpec,
    /// Target function name assigned to the synthesized [`FnDef`].
    pub fn_name: String,
}

/// Verified synthesis output produced by [`CegisSynthesizer::synthesize`].
#[derive(Clone, Eq, PartialEq, Debug)]
pub struct SynthesizedResult {
    /// Synthesized and verified Ahsare function definition.
    pub func: FnDef,
    /// Content-addressed BLAKE3 proof hash returned by [`ContractVerifier`].
    pub proof_hash: NodeHash,
    /// Total CEGIS candidate evaluations performed before finding a proof.
    pub iterations: usize,
    /// Number of candidates rejected because [`ContractVerifier`] produced a counterexample.
    pub counterexamples_pruned: usize,
    /// Human-readable synthesis summary.
    pub summary: String,
}

/// Counterexample-guided inductive synthesizer over Ahsare ASTs.
pub struct CegisSynthesizer;

impl CegisSynthesizer {
    /// Synthesizes an Ahsare [`FnDef`] from `spec`, pruning counterexample candidates via
    /// [`ContractVerifier::verify`] and validating the proven candidate with [`TypeChecker`].
    pub fn synthesize(spec: &IntentSpec) -> Result<SynthesizedResult, CegisError> {
        let candidates = build_candidates(spec);
        let mut iterations = 0usize;
        let mut counterexamples_pruned = 0usize;

        for candidate in candidates {
            iterations += 1;
            match ContractVerifier::verify(&candidate, &spec.contract) {
                VerificationOutcome::Proven { proof_hash, .. } => {
                    TypeChecker::new()
                        .check_fn(&candidate)
                        .map_err(|err| CegisError::TypeCheckFailed(err.to_string()))?;

                    return Ok(SynthesizedResult {
                        func: candidate,
                        proof_hash,
                        iterations,
                        counterexamples_pruned,
                        summary: format!(
                            "Synthesized `{}` in {iterations} iteration(s) ({counterexamples_pruned} counterexample(s) pruned); proof={proof_hash}",
                            spec.fn_name
                        ),
                    });
                }
                VerificationOutcome::Counterexample { .. } => {
                    counterexamples_pruned += 1;
                }
                VerificationOutcome::FallbackRuntime { .. } => {}
            }
        }

        Err(CegisError::NoSatisfyingCandidate {
            prompt: spec.prompt.clone(),
            pruned: counterexamples_pruned,
        })
    }
}

#[derive(Copy, Clone, Eq, PartialEq)]
enum IntentKind {
    AbsDiff,
    Abs,
    Add,
    Sub,
    Mul,
    Div,
    Max,
    Min,
}

fn normalize_prompt(prompt: &str) -> String {
    prompt.replace('İ', "i").to_lowercase()
}

fn has_any(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|needle| haystack.contains(needle))
}

fn classify_intent(prompt: &str) -> Option<IntentKind> {
    let norm = normalize_prompt(prompt);
    let wants_abs = has_any(&norm, &["mutlak", "abs", "absolute"]);
    let wants_sub = has_any(&norm, &["fark", "sub", "subtract", "diff", "difference"]);

    if wants_abs && wants_sub {
        return Some(IntentKind::AbsDiff);
    }
    if wants_abs {
        return Some(IntentKind::Abs);
    }
    if wants_sub {
        return Some(IntentKind::Sub);
    }
    if has_any(&norm, &["topla", "add", "sum"]) {
        return Some(IntentKind::Add);
    }
    if has_any(&norm, &["çarp", "carp", "multiply", "product"]) {
        return Some(IntentKind::Mul);
    }
    if has_any(&norm, &["böl", "divide", "div"]) {
        return Some(IntentKind::Div);
    }
    if has_any(&norm, &["maksimum", "max"]) {
        return Some(IntentKind::Max);
    }
    if has_any(&norm, &["minimum", "min"]) {
        return Some(IntentKind::Min);
    }
    None
}

fn build_candidates(spec: &IntentSpec) -> Vec<FnDef> {
    let Some(intent) = classify_intent(&spec.prompt) else {
        return Vec::new();
    };

    let has_bounds = spec.contract.min_result.is_some() || spec.contract.max_result.is_some();

    match intent {
        IntentKind::AbsDiff => {
            if has_bounds {
                vec![
                    make_binary_fn(&spec.fn_name, binop(BinOp::Sub, var("a", 0), var("b", 1))),
                    make_binary_fn(&spec.fn_name, binop(BinOp::Sub, var("b", 1), var("a", 0))),
                    make_binary_fn(&spec.fn_name, abs_diff_expr()),
                ]
            } else {
                vec![make_binary_fn(&spec.fn_name, abs_diff_expr())]
            }
        }
        IntentKind::Abs => {
            if has_bounds {
                vec![
                    make_unary_fn(&spec.fn_name, var("a", 0)),
                    make_unary_fn(&spec.fn_name, abs_unary_expr()),
                ]
            } else {
                vec![make_unary_fn(&spec.fn_name, abs_unary_expr())]
            }
        }
        IntentKind::Sub => vec![
            make_binary_fn(&spec.fn_name, binop(BinOp::Sub, var("a", 0), var("b", 1))),
            make_binary_fn(&spec.fn_name, abs_diff_expr()),
        ],
        IntentKind::Add => vec![make_binary_fn(
            &spec.fn_name,
            binop(BinOp::Add, var("a", 0), var("b", 1)),
        )],
        IntentKind::Mul => vec![make_binary_fn(
            &spec.fn_name,
            binop(BinOp::Mul, var("a", 0), var("b", 1)),
        )],
        IntentKind::Div => vec![
            make_binary_fn(&spec.fn_name, binop(BinOp::Div, var("a", 0), var("b", 1))),
            make_binary_fn(&spec.fn_name, safe_div_expr()),
        ],
        IntentKind::Max => vec![make_binary_fn(
            &spec.fn_name,
            Expr::If {
                cond: Box::new(binop(BinOp::Gt, var("a", 0), var("b", 1))),
                then_branch: Box::new(var("a", 0)),
                else_branch: Box::new(var("b", 1)),
            },
        )],
        IntentKind::Min => vec![make_binary_fn(
            &spec.fn_name,
            Expr::If {
                cond: Box::new(binop(BinOp::Lt, var("a", 0), var("b", 1))),
                then_branch: Box::new(var("a", 0)),
                else_branch: Box::new(var("b", 1)),
            },
        )],
    }
}

fn var(name: &str, debruijn_idx: u32) -> Expr {
    Expr::LocalVar {
        name: name.to_string(),
        debruijn_idx,
    }
}

fn binop(op: BinOp, left: Expr, right: Expr) -> Expr {
    Expr::BinOp {
        op,
        left: Box::new(left),
        right: Box::new(right),
    }
}

fn abs_unary_expr() -> Expr {
    Expr::If {
        cond: Box::new(binop(BinOp::Lt, var("a", 0), Expr::IntLit(0))),
        then_branch: Box::new(binop(BinOp::Sub, Expr::IntLit(0), var("a", 0))),
        else_branch: Box::new(var("a", 0)),
    }
}

fn abs_diff_expr() -> Expr {
    Expr::Block(vec![
        Expr::Let {
            name: "diff".to_string(),
            ty: Some(TypeExpr::Int64),
            value: Box::new(binop(BinOp::Sub, var("a", 0), var("b", 1))),
        },
        Expr::If {
            cond: Box::new(binop(BinOp::Lt, var("diff", 0), Expr::IntLit(0))),
            then_branch: Box::new(binop(BinOp::Sub, Expr::IntLit(0), var("diff", 0))),
            else_branch: Box::new(var("diff", 0)),
        },
    ])
}

fn safe_div_expr() -> Expr {
    Expr::If {
        cond: Box::new(binop(BinOp::Lt, var("b", 1), Expr::IntLit(0))),
        then_branch: Box::new(binop(BinOp::Div, var("a", 0), var("b", 1))),
        else_branch: Box::new(Expr::If {
            cond: Box::new(binop(BinOp::Gt, var("b", 1), Expr::IntLit(0))),
            then_branch: Box::new(binop(BinOp::Div, var("a", 0), var("b", 1))),
            else_branch: Box::new(Expr::IntLit(0)),
        }),
    }
}

fn make_unary_fn(name: &str, body: Expr) -> FnDef {
    FnDef {
        name: name.to_string(),
        params: vec![Param {
            name: "a".to_string(),
            ownership: Ownership::Own,
            ty: TypeExpr::Int64,
        }],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::PURE,
        body,
    }
}

fn make_binary_fn(name: &str, body: Expr) -> FnDef {
    FnDef {
        name: name.to_string(),
        params: vec![
            Param {
                name: "a".to_string(),
                ownership: Ownership::Own,
                ty: TypeExpr::Int64,
            },
            Param {
                name: "b".to_string(),
                ownership: Ownership::Own,
                ty: TypeExpr::Int64,
            },
        ],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::PURE,
        body,
    }
}
