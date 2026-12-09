//! Worst-Case Execution Time (WCET) analyzer for real-time Ahsare profiles.

use ahsare_ast::{BinOp, CapabilityMask, Expr, FnDef, Ownership};
use thiserror::Error;

/// Target CPU architecture and nominal clock frequency for WCET scaling.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug)]
pub enum TargetCpu {
    /// ARM Cortex-M4 microcontroller running at 168 MHz.
    CortexM4,
    /// 64-bit ARM application processor running at 2400 MHz.
    Arm64,
    /// 64-bit x86 processor running at 3600 MHz.
    X86_64,
}

impl TargetCpu {
    /// Nominal clock frequency in MHz (equivalent to cycles per microsecond).
    pub const fn frequency_mhz(self) -> f64 {
        match self {
            Self::CortexM4 => 168.0,
            Self::Arm64 => 2400.0,
            Self::X86_64 => 3600.0,
        }
    }
}

/// Real-time execution constraints for [`WcetAnalyzer`].
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug)]
pub struct RealtimeProfile {
    /// Target CPU used to convert cycle counts to microseconds.
    pub target: TargetCpu,
    /// Maximum allowed execution latency in microseconds.
    pub max_us: u64,
    /// When `true`, rejects functions taking [`Ownership::Shared`] parameters.
    pub forbid_alloc: bool,
}

/// Successful WCET analysis report.
#[derive(Clone, PartialEq, Debug)]
pub struct WcetReport {
    /// Target CPU evaluated.
    pub target: TargetCpu,
    /// Upper-bound cycle count across all execution paths in the AST.
    pub worst_case_cycles: u64,
    /// Upper-bound execution time in microseconds.
    pub worst_case_us: f64,
    /// Whether `worst_case_us` is within the profile budget.
    pub within_budget: bool,
}

/// Errors produced when a function violates a [`RealtimeProfile`].
#[derive(Error, Clone, PartialEq, Debug)]
pub enum WcetError {
    /// Function accepts a heap/reference-counted [`Ownership::Shared`] parameter under `forbid_alloc`.
    #[error("shared ownership parameter is forbidden when forbid_alloc is enabled")]
    SharedOwnershipForbidden,

    /// Function requires non-deterministic I/O capabilities (`NET`, `DB`, `MESH`, `FS`).
    #[error("non-deterministic I/O capability `{0}` is forbidden in realtime profile")]
    NonDeterministicCapability(CapabilityMask),

    /// Estimated worst-case execution time exceeds `max_us`.
    #[error("worst-case execution time {estimated_us:.4} us exceeds budget {max_us} us")]
    BudgetExceeded {
        /// Estimated worst-case time in microseconds.
        estimated_us: f64,
        /// Configured budget in microseconds.
        max_us: u64,
    },
}

/// Static worst-case execution time analyzer over Ahsare ASTs.
pub struct WcetAnalyzer;

impl WcetAnalyzer {
    /// Analyzes `func` against `profile`, verifying ownership, capability determinism,
    /// and worst-case cycle latency.
    pub fn analyze(func: &FnDef, profile: &RealtimeProfile) -> Result<WcetReport, WcetError> {
        if profile.forbid_alloc
            && func
                .params
                .iter()
                .any(|param| param.ownership == Ownership::Shared)
        {
            return Err(WcetError::SharedOwnershipForbidden);
        }

        let forbidden_caps = CapabilityMask::NET
            | CapabilityMask::DB
            | CapabilityMask::MESH
            | CapabilityMask::FS;
        let nondet = func.capabilities & forbidden_caps;
        if !nondet.is_pure() {
            return Err(WcetError::NonDeterministicCapability(nondet));
        }

        let worst_case_cycles = expr_cycles(&func.body);
        let worst_case_us = worst_case_cycles as f64 / profile.target.frequency_mhz();

        if worst_case_us > profile.max_us as f64 {
            return Err(WcetError::BudgetExceeded {
                estimated_us: worst_case_us,
                max_us: profile.max_us,
            });
        }

        Ok(WcetReport {
            target: profile.target,
            worst_case_cycles,
            worst_case_us,
            within_budget: true,
        })
    }
}

fn expr_cycles(expr: &Expr) -> u64 {
    match expr {
        Expr::IntLit(_) | Expr::FloatLit(_) | Expr::BoolLit(_) | Expr::LocalVar { .. } => 1,
        Expr::Let { value, .. } => 1u64.saturating_add(expr_cycles(value)),
        Expr::BinOp { op, left, right } => {
            let op_cost = match op {
                BinOp::Add
                | BinOp::Sub
                | BinOp::Eq
                | BinOp::Lt
                | BinOp::Gt
                | BinOp::And
                | BinOp::Or => 1,
                BinOp::Mul => 3,
                BinOp::Div => 12,
            };
            expr_cycles(left)
                .saturating_add(expr_cycles(right))
                .saturating_add(op_cost)
        }
        Expr::If {
            cond,
            then_branch,
            else_branch,
        } => {
            let branch_max = expr_cycles(then_branch).max(expr_cycles(else_branch));
            expr_cycles(cond)
                .saturating_add(2)
                .saturating_add(branch_max)
        }
        Expr::Call { args, .. } => {
            let args_cost = args
                .iter()
                .fold(0u64, |acc, arg| acc.saturating_add(expr_cycles(arg)));
            20u64.saturating_add(args_cost)
        }
        Expr::SecretWrap(inner) | Expr::Return(inner) => 1u64.saturating_add(expr_cycles(inner)),
        Expr::CtEq(lhs, rhs) => 4u64
            .saturating_add(expr_cycles(lhs))
            .saturating_add(expr_cycles(rhs)),
        Expr::Log(inner) => 50u64.saturating_add(expr_cycles(inner)),
        Expr::QubitNew => 10,
        Expr::QubitMeasure(inner) => 100u64.saturating_add(expr_cycles(inner)),
        Expr::SyncRead { .. } => 500,
        Expr::SyncWrite { value, .. } => 500u64.saturating_add(expr_cycles(value)),
        Expr::Block(exprs) => {
            if exprs.is_empty() {
                1
            } else {
                exprs
                    .iter()
                    .fold(0u64, |acc, item| acc.saturating_add(expr_cycles(item)))
            }
        }
    }
}
