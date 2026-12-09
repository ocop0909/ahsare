//! Symbolic interval-based contract verifier with bounded solver budget
//! and deterministic property-based runtime fallback.

use ahsare_ast::{BinOp, Expr, FnDef, NodeHash, TypeExpr};
use std::time::{Duration, Instant};

/// Input domain and output postcondition bounds for [`ContractVerifier`].
#[derive(Clone, Copy, Eq, PartialEq, Hash, Debug)]
pub struct ContractSpec {
    /// Minimum inclusive value for parameter 0 (and default lower bound for integer params).
    pub min_param0: i64,
    /// Maximum inclusive value for parameter 0 (and default upper bound for integer params).
    pub max_param0: i64,
    /// Optional minimum inclusive postcondition on the function return value.
    pub min_result: Option<i64>,
    /// Optional maximum inclusive postcondition on the function return value.
    pub max_result: Option<i64>,
    /// Maximum solver time budget in milliseconds (`0` forces runtime fuzz fallback).
    pub max_solver_ms: u64,
}

/// Outcome returned by [`ContractVerifier::verify`].
#[derive(Clone, Eq, PartialEq, Debug)]
pub enum VerificationOutcome {
    /// Symbolic interval analysis proved the postcondition holds for all inputs in the spec.
    Proven {
        /// Semantic BLAKE3 hash of the verified [`FnDef`].
        proof_hash: NodeHash,
        /// Solver wall-clock duration in microseconds.
        elapsed_us: u64,
    },
    /// Symbolic interval analysis (or concrete fallback) found a contract violation.
    Counterexample {
        /// Human-readable description of the violating input or input domain.
        input_desc: String,
        /// Explanation of the contract violation.
        detail: String,
    },
    /// Solver exceeded budget or encountered an unsupported dynamic expression,
    /// falling back to deterministic property-based fuzzing.
    FallbackRuntime {
        /// Reason why symbolic proof could not complete.
        reason: String,
        /// Number of deterministic fuzz samples that satisfied the contract.
        fuzz_passed: usize,
    },
}

/// Symbolic interval contract verifier for Ahsare functions.
pub struct ContractVerifier;

impl ContractVerifier {
    /// Verifies `func` against `spec` using bounded symbolic interval arithmetic,
    /// falling back to deterministic property-based fuzz checks when `max_solver_ms == 0`,
    /// the solver budget expires, or an unsupported dynamic expression is reached.
    pub fn verify(func: &FnDef, spec: &ContractSpec) -> VerificationOutcome {
        let start = Instant::now();

        if spec.min_param0 > spec.max_param0 {
            return VerificationOutcome::Counterexample {
                input_desc: format!(
                    "param0 in [{}..={}]",
                    spec.min_param0, spec.max_param0
                ),
                detail: "invalid input interval: min_param0 > max_param0".to_string(),
            };
        }

        if spec.max_solver_ms == 0 {
            return run_fuzz_fallback(
                func,
                spec,
                "solver time budget is 0 ms".to_string(),
            );
        }

        let budget = Duration::from_millis(spec.max_solver_ms);
        let mut env = build_initial_interval_env(func, spec);

        match eval_interval(&func.body, &mut env, start, budget) {
            Ok(flow) => {
                let Some(out) = flow.combined_result() else {
                    // Empty block / Unit result represented as 0.
                    return check_output_interval(
                        func,
                        spec,
                        Interval::point(0),
                        start.elapsed(),
                    );
                };
                check_output_interval(func, spec, out, start.elapsed())
            }
            Err(EvalAbort::DivisionByZero { divisor }) => {
                let witness = find_concrete_violation(func, spec);
                let input_desc = witness
                    .map(|(inputs, _)| format_inputs(&inputs))
                    .unwrap_or_else(|| {
                        format!("param0 in [{}..={}]", spec.min_param0, spec.max_param0)
                    });
                VerificationOutcome::Counterexample {
                    input_desc,
                    detail: format!(
                        "potential division by zero: divisor interval [{}, {}] contains 0",
                        divisor.min, divisor.max
                    ),
                }
            }
            Err(EvalAbort::BudgetExceeded) => run_fuzz_fallback(
                func,
                spec,
                format!("solver exceeded {} ms budget", spec.max_solver_ms),
            ),
            Err(EvalAbort::Unsupported(kind)) => run_fuzz_fallback(
                func,
                spec,
                format!("unsupported dynamic expression `{kind}`"),
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Interval {
    min: i128,
    max: i128,
}

impl Interval {
    const fn new(min: i128, max: i128) -> Self {
        Self { min, max }
    }

    const fn point(v: i128) -> Self {
        Self { min: v, max: v }
    }

    const fn contains_zero(self) -> bool {
        self.min <= 0 && self.max >= 0
    }

    const fn is_empty(self) -> bool {
        self.min > self.max
    }

    fn join(self, other: Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }

    fn add(self, rhs: Self) -> Option<Self> {
        Some(Self {
            min: self.min.checked_add(rhs.min)?,
            max: self.max.checked_add(rhs.max)?,
        })
    }

    fn sub(self, rhs: Self) -> Option<Self> {
        Some(Self {
            min: self.min.checked_sub(rhs.max)?,
            max: self.max.checked_sub(rhs.min)?,
        })
    }

    fn mul(self, rhs: Self) -> Option<Self> {
        let products = [
            self.min.checked_mul(rhs.min)?,
            self.min.checked_mul(rhs.max)?,
            self.max.checked_mul(rhs.min)?,
            self.max.checked_mul(rhs.max)?,
        ];
        let min = *products.iter().min().unwrap_or(&0);
        let max = *products.iter().max().unwrap_or(&0);
        Some(Self { min, max })
    }

    fn div(self, rhs: Self) -> Option<Self> {
        let quotients = [
            self.min.checked_div(rhs.min)?,
            self.min.checked_div(rhs.max)?,
            self.max.checked_div(rhs.min)?,
            self.max.checked_div(rhs.max)?,
        ];
        let min = *quotients.iter().min().unwrap_or(&0);
        let max = *quotients.iter().max().unwrap_or(&0);
        Some(Self { min, max })
    }
}

#[derive(Clone, Copy, Debug)]
struct EvalFlow {
    fallthrough: Option<Interval>,
    early_return: Option<Interval>,
}

impl EvalFlow {
    const fn value(v: Interval) -> Self {
        Self {
            fallthrough: Some(v),
            early_return: None,
        }
    }

    fn combined_result(self) -> Option<Interval> {
        join_opt(self.fallthrough, self.early_return)
    }
}

fn join_opt(a: Option<Interval>, b: Option<Interval>) -> Option<Interval> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.join(y)),
        (Some(x), None) | (None, Some(x)) => Some(x),
        (None, None) => None,
    }
}

enum EvalAbort {
    BudgetExceeded,
    DivisionByZero { divisor: Interval },
    Unsupported(&'static str),
}

fn build_initial_interval_env(func: &FnDef, spec: &ContractSpec) -> Vec<Interval> {
    let mut env = Vec::with_capacity(func.params.len() + 8);
    // Push parameters in reverse order so param[0] is at De Bruijn index 0.
    for param in func.params.iter().rev() {
        let interval = match &param.ty {
            TypeExpr::Bool => Interval::new(0, 1),
            TypeExpr::Unit => Interval::point(0),
            _ => Interval::new(spec.min_param0 as i128, spec.max_param0 as i128),
        };
        env.push(interval);
    }
    env
}

fn resolve_debruijn<T: Copy>(env: &[T], debruijn_idx: u32) -> Option<T> {
    let idx = debruijn_idx as usize;
    env.len()
        .checked_sub(1 + idx)
        .and_then(|pos| env.get(pos).copied())
}

fn set_debruijn<T>(env: &mut [T], debruijn_idx: u32, val: T) {
    let idx = debruijn_idx as usize;
    if let Some(pos) = env.len().checked_sub(1 + idx) {
        if let Some(slot) = env.get_mut(pos) {
            *slot = val;
        }
    }
}

fn eval_interval(
    expr: &Expr,
    env: &mut Vec<Interval>,
    start: Instant,
    budget: Duration,
) -> Result<EvalFlow, EvalAbort> {
    if start.elapsed() >= budget {
        return Err(EvalAbort::BudgetExceeded);
    }

    match expr {
        Expr::IntLit(v) => Ok(EvalFlow::value(Interval::point(*v as i128))),
        Expr::BoolLit(b) => Ok(EvalFlow::value(Interval::point(i128::from(*b)))),
        Expr::LocalVar { debruijn_idx, .. } => {
            let interval = resolve_debruijn(env, *debruijn_idx)
                .ok_or(EvalAbort::Unsupported("unbound LocalVar"))?;
            Ok(EvalFlow::value(interval))
        }
        Expr::Let { value, .. } => {
            let flow = eval_interval(value, env, start, budget)?;
            let Some(val) = flow.fallthrough else {
                return Ok(flow);
            };
            env.push(val);
            Ok(EvalFlow {
                fallthrough: Some(Interval::point(0)),
                early_return: flow.early_return,
            })
        }
        Expr::BinOp { op, left, right } => {
            let l_flow = eval_interval(left, env, start, budget)?;
            let Some(lhs) = l_flow.fallthrough else {
                return Ok(l_flow);
            };
            let r_flow = eval_interval(right, env, start, budget)?;
            let early = join_opt(l_flow.early_return, r_flow.early_return);
            let Some(rhs) = r_flow.fallthrough else {
                return Ok(EvalFlow {
                    fallthrough: None,
                    early_return: early,
                });
            };
            let val = eval_binop_interval(*op, lhs, rhs)?;
            Ok(EvalFlow {
                fallthrough: Some(val),
                early_return: early,
            })
        }
        Expr::If {
            cond,
            then_branch,
            else_branch,
        } => {
            let cond_flow = eval_interval(cond, env, start, budget)?;
            let Some(cond_iv) = cond_flow.fallthrough else {
                return Ok(cond_flow);
            };

            let mut then_env = env.clone();
            let mut else_env = env.clone();
            narrow_env_for_cond(cond, &mut then_env, &mut else_env);

            let can_take_then = !(cond_iv.min == 0 && cond_iv.max == 0)
                && !has_empty_slot(&then_env);
            let can_take_else = cond_iv.contains_zero() && !has_empty_slot(&else_env);

            let then_flow = if can_take_then {
                Some(eval_interval(then_branch, &mut then_env, start, budget)?)
            } else {
                None
            };
            let else_flow = if can_take_else {
                Some(eval_interval(else_branch, &mut else_env, start, budget)?)
            } else {
                None
            };

            let (fallthrough, branch_early) = match (then_flow, else_flow) {
                (Some(t), Some(e)) => (
                    join_opt(t.fallthrough, e.fallthrough),
                    join_opt(t.early_return, e.early_return),
                ),
                (Some(t), None) => (t.fallthrough, t.early_return),
                (None, Some(e)) => (e.fallthrough, e.early_return),
                (None, None) => (None, None),
            };

            Ok(EvalFlow {
                fallthrough,
                early_return: join_opt(cond_flow.early_return, branch_early),
            })
        }
        Expr::Return(inner) => {
            let flow = eval_interval(inner, env, start, budget)?;
            let combined = flow.combined_result();
            Ok(EvalFlow {
                fallthrough: None,
                early_return: combined,
            })
        }
        Expr::Block(exprs) => {
            let saved_len = env.len();
            let mut last = Interval::point(0);
            let mut early: Option<Interval> = None;

            for item in exprs {
                let flow = eval_interval(item, env, start, budget)?;
                early = join_opt(early, flow.early_return);
                match flow.fallthrough {
                    Some(val) => last = val,
                    None => {
                        env.truncate(saved_len);
                        return Ok(EvalFlow {
                            fallthrough: None,
                            early_return: early,
                        });
                    }
                }
            }

            env.truncate(saved_len);
            Ok(EvalFlow {
                fallthrough: Some(last),
                early_return: early,
            })
        }
        Expr::FloatLit(_) => Err(EvalAbort::Unsupported("FloatLit")),
        Expr::Call { .. } => Err(EvalAbort::Unsupported("Call")),
        Expr::SecretWrap(_) => Err(EvalAbort::Unsupported("SecretWrap")),
        Expr::CtEq(_, _) => Err(EvalAbort::Unsupported("CtEq")),
        Expr::Log(_) => Err(EvalAbort::Unsupported("Log")),
        Expr::QubitNew => Err(EvalAbort::Unsupported("QubitNew")),
        Expr::QubitMeasure(_) => Err(EvalAbort::Unsupported("QubitMeasure")),
        Expr::SyncRead { .. } => Err(EvalAbort::Unsupported("SyncRead")),
        Expr::SyncWrite { .. } => Err(EvalAbort::Unsupported("SyncWrite")),
    }
}

fn has_empty_slot(env: &[Interval]) -> bool {
    env.iter().any(|iv| iv.is_empty())
}

fn narrow_env_for_cond(cond: &Expr, then_env: &mut [Interval], else_env: &mut [Interval]) {
    let Expr::BinOp { op, left, right } = cond else {
        return;
    };
    let (debruijn_idx, normalized_op, bound) = match (left.as_ref(), right.as_ref()) {
        (Expr::LocalVar { debruijn_idx, .. }, Expr::IntLit(c)) => (*debruijn_idx, *op, *c as i128),
        (Expr::IntLit(c), Expr::LocalVar { debruijn_idx, .. }) => {
            let flipped = match *op {
                BinOp::Lt => BinOp::Gt,
                BinOp::Gt => BinOp::Lt,
                BinOp::Eq => BinOp::Eq,
                _ => return,
            };
            (*debruijn_idx, flipped, *c as i128)
        }
        _ => return,
    };

    let Some(cur) = resolve_debruijn(then_env, debruijn_idx) else {
        return;
    };

    match normalized_op {
        BinOp::Lt => {
            set_debruijn(
                then_env,
                debruijn_idx,
                Interval::new(cur.min, cur.max.min(bound.saturating_sub(1))),
            );
            set_debruijn(
                else_env,
                debruijn_idx,
                Interval::new(cur.min.max(bound), cur.max),
            );
        }
        BinOp::Gt => {
            set_debruijn(
                then_env,
                debruijn_idx,
                Interval::new(cur.min.max(bound.saturating_add(1)), cur.max),
            );
            set_debruijn(
                else_env,
                debruijn_idx,
                Interval::new(cur.min, cur.max.min(bound)),
            );
        }
        BinOp::Eq => {
            set_debruijn(
                then_env,
                debruijn_idx,
                Interval::new(cur.min.max(bound), cur.max.min(bound)),
            );
            let mut else_iv = cur;
            if else_iv.min == bound {
                else_iv.min = else_iv.min.saturating_add(1);
            }
            if else_iv.max == bound {
                else_iv.max = else_iv.max.saturating_sub(1);
            }
            set_debruijn(else_env, debruijn_idx, else_iv);
        }
        _ => {}
    }
}

fn eval_binop_interval(op: BinOp, lhs: Interval, rhs: Interval) -> Result<Interval, EvalAbort> {
    match op {
        BinOp::Add => lhs.add(rhs).ok_or(EvalAbort::Unsupported("i128 overflow")),
        BinOp::Sub => lhs.sub(rhs).ok_or(EvalAbort::Unsupported("i128 overflow")),
        BinOp::Mul => lhs.mul(rhs).ok_or(EvalAbort::Unsupported("i128 overflow")),
        BinOp::Div => {
            if rhs.contains_zero() {
                return Err(EvalAbort::DivisionByZero { divisor: rhs });
            }
            lhs.div(rhs).ok_or(EvalAbort::Unsupported("i128 overflow"))
        }
        BinOp::Eq => {
            if lhs.min == lhs.max && rhs.min == rhs.max && lhs.min == rhs.min {
                Ok(Interval::point(1))
            } else if lhs.max < rhs.min || rhs.max < lhs.min {
                Ok(Interval::point(0))
            } else {
                Ok(Interval::new(0, 1))
            }
        }
        BinOp::Lt => {
            if lhs.max < rhs.min {
                Ok(Interval::point(1))
            } else if lhs.min >= rhs.max {
                Ok(Interval::point(0))
            } else {
                Ok(Interval::new(0, 1))
            }
        }
        BinOp::Gt => {
            if lhs.min > rhs.max {
                Ok(Interval::point(1))
            } else if lhs.max <= rhs.min {
                Ok(Interval::point(0))
            } else {
                Ok(Interval::new(0, 1))
            }
        }
        BinOp::And => {
            if (lhs.min == 0 && lhs.max == 0) || (rhs.min == 0 && rhs.max == 0) {
                Ok(Interval::point(0))
            } else if !lhs.contains_zero() && !rhs.contains_zero() {
                Ok(Interval::point(1))
            } else {
                Ok(Interval::new(0, 1))
            }
        }
        BinOp::Or => {
            if !lhs.contains_zero() || !rhs.contains_zero() {
                Ok(Interval::point(1))
            } else if lhs.min == 0 && lhs.max == 0 && rhs.min == 0 && rhs.max == 0 {
                Ok(Interval::point(0))
            } else {
                Ok(Interval::new(0, 1))
            }
        }
    }
}

fn check_output_interval(
    func: &FnDef,
    spec: &ContractSpec,
    out: Interval,
    elapsed: Duration,
) -> VerificationOutcome {
    if let Some(min_res) = spec.min_result {
        if out.min < min_res as i128 {
            let witness = find_concrete_violation(func, spec);
            let input_desc = witness
                .as_ref()
                .map(|(inputs, _)| format_inputs(inputs))
                .unwrap_or_else(|| {
                    format!("param0 in [{}..={}]", spec.min_param0, spec.max_param0)
                });
            let detail = match witness {
                Some((_, ConcreteOutcome::Value(v))) => {
                    format!("result {v} is below min_result {min_res} (interval [{}, {}])", out.min, out.max)
                }
                _ => format!(
                    "output interval [{}, {}] violates min_result {min_res}",
                    out.min, out.max
                ),
            };
            return VerificationOutcome::Counterexample { input_desc, detail };
        }
    }

    if let Some(max_res) = spec.max_result {
        if out.max > max_res as i128 {
            let witness = find_concrete_violation(func, spec);
            let input_desc = witness
                .as_ref()
                .map(|(inputs, _)| format_inputs(inputs))
                .unwrap_or_else(|| {
                    format!("param0 in [{}..={}]", spec.min_param0, spec.max_param0)
                });
            let detail = match witness {
                Some((_, ConcreteOutcome::Value(v))) => {
                    format!("result {v} exceeds max_result {max_res} (interval [{}, {}])", out.min, out.max)
                }
                _ => format!(
                    "output interval [{}, {}] exceeds max_result {max_res}",
                    out.min, out.max
                ),
            };
            return VerificationOutcome::Counterexample { input_desc, detail };
        }
    }

    VerificationOutcome::Proven {
        proof_hash: func.semantic_hash(),
        elapsed_us: elapsed.as_micros() as u64,
    }
}

#[derive(Clone, Copy, Debug)]
enum ConcreteOutcome {
    Value(i128),
    DivByZero,
}

fn find_concrete_violation(
    func: &FnDef,
    spec: &ContractSpec,
) -> Option<(Vec<i64>, ConcreteOutcome)> {
    let samples = generate_fuzz_samples(func, spec, 64);
    for inputs in samples {
        match eval_concrete_fn(func, &inputs) {
            Ok(val) => {
                if spec.min_result.is_some_and(|m| val < m as i128)
                    || spec.max_result.is_some_and(|m| val > m as i128)
                {
                    return Some((inputs, ConcreteOutcome::Value(val)));
                }
            }
            Err(EvalAbort::DivisionByZero { .. }) => {
                return Some((inputs, ConcreteOutcome::DivByZero));
            }
            Err(_) => {}
        }
    }
    None
}

fn run_fuzz_fallback(func: &FnDef, spec: &ContractSpec, reason: String) -> VerificationOutcome {
    let samples = generate_fuzz_samples(func, spec, 64);
    let mut fuzz_passed = 0usize;

    for inputs in samples {
        match eval_concrete_fn(func, &inputs) {
            Ok(val) => {
                if let Some(min_res) = spec.min_result {
                    if val < min_res as i128 {
                        return VerificationOutcome::Counterexample {
                            input_desc: format_inputs(&inputs),
                            detail: format!("fuzz sample returned {val}, below min_result {min_res}"),
                        };
                    }
                }
                if let Some(max_res) = spec.max_result {
                    if val > max_res as i128 {
                        return VerificationOutcome::Counterexample {
                            input_desc: format_inputs(&inputs),
                            detail: format!("fuzz sample returned {val}, exceeds max_result {max_res}"),
                        };
                    }
                }
                fuzz_passed += 1;
            }
            Err(EvalAbort::DivisionByZero { .. }) => {
                return VerificationOutcome::Counterexample {
                    input_desc: format_inputs(&inputs),
                    detail: "fuzz sample triggered division by zero".to_string(),
                };
            }
            Err(EvalAbort::Unsupported(_)) | Err(EvalAbort::BudgetExceeded) => {}
        }
    }

    VerificationOutcome::FallbackRuntime {
        reason,
        fuzz_passed,
    }
}

fn generate_fuzz_samples(func: &FnDef, spec: &ContractSpec, count: usize) -> Vec<Vec<i64>> {
    if spec.min_param0 > spec.max_param0 {
        return Vec::new();
    }
    let n_params = func.params.len();
    if n_params == 0 {
        return vec![Vec::new()];
    }

    let lo = spec.min_param0;
    let hi = spec.max_param0;
    let mid = lo.saturating_add(hi.saturating_sub(lo) / 2);

    let mut anchors = vec![lo, hi, mid];
    for candidate in [0i64, 1, -1] {
        if candidate >= lo && candidate <= hi {
            anchors.push(candidate);
        }
    }

    let mut out = Vec::with_capacity(count);
    for &a in &anchors {
        if out.len() >= count {
            break;
        }
        out.push(vec![a; n_params]);
    }

    let mut state: u64 = 0x517c_c1b7_2722_0a95 ^ (lo as u64) ^ ((hi as u64).rotate_left(17));
    let span = (hi as i128 - lo as i128) as u128 + 1;

    while out.len() < count {
        let mut tuple = Vec::with_capacity(n_params);
        for p in &func.params {
            state = splitmix64(state);
            let val = match p.ty {
                TypeExpr::Bool => (state & 1) as i64,
                TypeExpr::Unit => 0,
                _ => {
                    let offset = (state as u128) % span;
                    (lo as i128 + offset as i128) as i64
                }
            };
            tuple.push(val);
        }
        out.push(tuple);
    }

    out
}

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

fn format_inputs(inputs: &[i64]) -> String {
    if inputs.is_empty() {
        return "()".to_string();
    }
    inputs
        .iter()
        .enumerate()
        .map(|(idx, val)| format!("param{idx}={val}"))
        .collect::<Vec<_>>()
        .join(", ")
}

#[derive(Clone, Copy)]
enum ConcreteFlow {
    Fallthrough(i128),
    Return(i128),
}

fn eval_concrete_fn(func: &FnDef, inputs: &[i64]) -> Result<i128, EvalAbort> {
    let mut env = Vec::with_capacity(inputs.len() + 8);
    for &val in inputs.iter().rev() {
        env.push(val as i128);
    }
    match eval_concrete_expr(&func.body, &mut env)? {
        ConcreteFlow::Fallthrough(v) | ConcreteFlow::Return(v) => Ok(v),
    }
}

fn eval_concrete_expr(expr: &Expr, env: &mut Vec<i128>) -> Result<ConcreteFlow, EvalAbort> {
    match expr {
        Expr::IntLit(v) => Ok(ConcreteFlow::Fallthrough(*v as i128)),
        Expr::BoolLit(b) => Ok(ConcreteFlow::Fallthrough(i128::from(*b))),
        Expr::LocalVar { debruijn_idx, .. } => {
            let v = resolve_debruijn(env, *debruijn_idx)
                .ok_or(EvalAbort::Unsupported("unbound LocalVar"))?;
            Ok(ConcreteFlow::Fallthrough(v))
        }
        Expr::Let { value, .. } => match eval_concrete_expr(value, env)? {
            ConcreteFlow::Fallthrough(v) => {
                env.push(v);
                Ok(ConcreteFlow::Fallthrough(0))
            }
            ret @ ConcreteFlow::Return(_) => Ok(ret),
        },
        Expr::BinOp { op, left, right } => {
            let lhs = match eval_concrete_expr(left, env)? {
                ConcreteFlow::Fallthrough(v) => v,
                ret @ ConcreteFlow::Return(_) => return Ok(ret),
            };
            let rhs = match eval_concrete_expr(right, env)? {
                ConcreteFlow::Fallthrough(v) => v,
                ret @ ConcreteFlow::Return(_) => return Ok(ret),
            };
            let val = match op {
                BinOp::Add => lhs.checked_add(rhs).ok_or(EvalAbort::Unsupported("overflow"))?,
                BinOp::Sub => lhs.checked_sub(rhs).ok_or(EvalAbort::Unsupported("overflow"))?,
                BinOp::Mul => lhs.checked_mul(rhs).ok_or(EvalAbort::Unsupported("overflow"))?,
                BinOp::Div => {
                    if rhs == 0 {
                        return Err(EvalAbort::DivisionByZero {
                            divisor: Interval::point(0),
                        });
                    }
                    lhs.checked_div(rhs).ok_or(EvalAbort::Unsupported("overflow"))?
                }
                BinOp::Eq => i128::from(lhs == rhs),
                BinOp::Lt => i128::from(lhs < rhs),
                BinOp::Gt => i128::from(lhs > rhs),
                BinOp::And => i128::from(lhs != 0 && rhs != 0),
                BinOp::Or => i128::from(lhs != 0 || rhs != 0),
            };
            Ok(ConcreteFlow::Fallthrough(val))
        }
        Expr::If {
            cond,
            then_branch,
            else_branch,
        } => {
            let c = match eval_concrete_expr(cond, env)? {
                ConcreteFlow::Fallthrough(v) => v,
                ret @ ConcreteFlow::Return(_) => return Ok(ret),
            };
            if c != 0 {
                eval_concrete_expr(then_branch, env)
            } else {
                eval_concrete_expr(else_branch, env)
            }
        }
        Expr::Return(inner) => match eval_concrete_expr(inner, env)? {
            ConcreteFlow::Fallthrough(v) | ConcreteFlow::Return(v) => Ok(ConcreteFlow::Return(v)),
        },
        Expr::Block(exprs) => {
            let saved = env.len();
            let mut last = 0i128;
            for item in exprs {
                match eval_concrete_expr(item, env)? {
                    ConcreteFlow::Fallthrough(v) => last = v,
                    ret @ ConcreteFlow::Return(_) => {
                        env.truncate(saved);
                        return Ok(ret);
                    }
                }
            }
            env.truncate(saved);
            Ok(ConcreteFlow::Fallthrough(last))
        }
        _ => Err(EvalAbort::Unsupported("dynamic expr")),
    }
}
