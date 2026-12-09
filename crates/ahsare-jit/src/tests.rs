use super::*;
use ahsare_ast::{BinOp, CapabilityMask, Expr, FnDef, Ownership, Param, TypeExpr};

fn make_two_arg_fn(name: &str, body: Expr) -> FnDef {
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

fn var(name: &str, debruijn_idx: u32) -> Expr {
    Expr::LocalVar {
        name: name.to_string(),
        debruijn_idx,
    }
}

#[test]
fn compile_and_execute_add() {
    let mut jit = AhsareJit::new().expect("JIT init should succeed");
    let add_fn = make_two_arg_fn(
        "add",
        Expr::BinOp {
            op: BinOp::Add,
            left: Box::new(var("a", 0)),
            right: Box::new(var("b", 1)),
        },
    );

    let (compiled, _dur) = jit.compile_i64_fn(&add_fn).expect("compile should succeed");
    assert_eq!(compiled(19, 23), 42);
    assert_eq!(compiled(-10, 52), 42);
}

#[test]
fn compile_and_execute_if_branches() {
    let mut jit = AhsareJit::new().expect("JIT init should succeed");
    let abs_diff = make_two_arg_fn(
        "abs_diff",
        Expr::If {
            cond: Box::new(Expr::BinOp {
                op: BinOp::Gt,
                left: Box::new(var("a", 0)),
                right: Box::new(var("b", 1)),
            }),
            then_branch: Box::new(Expr::BinOp {
                op: BinOp::Sub,
                left: Box::new(var("a", 0)),
                right: Box::new(var("b", 1)),
            }),
            else_branch: Box::new(Expr::BinOp {
                op: BinOp::Sub,
                left: Box::new(var("b", 1)),
                right: Box::new(var("a", 0)),
            }),
        },
    );

    let (compiled, _dur) = jit
        .compile_i64_fn(&abs_diff)
        .expect("compile should succeed");
    // True branch: a > b
    assert_eq!(compiled(50, 8), 42);
    // False branch: a <= b
    assert_eq!(compiled(8, 50), 42);
    assert_eq!(compiled(7, 7), 0);
}

#[test]
fn compile_let_block_return_and_all_binops() {
    let mut jit = AhsareJit::new().expect("JIT init should succeed");
    // let sum = a + b;
    // let prod = a * b;
    // let q = prod / 2;
    // if (a < b) && !(a == b) || false { return sum + q; } else { return sum - q; }
    let complex_fn = make_two_arg_fn(
        "complex",
        Expr::Block(vec![
            Expr::Let {
                name: "sum".to_string(),
                ty: Some(TypeExpr::Int64),
                value: Box::new(Expr::BinOp {
                    op: BinOp::Add,
                    left: Box::new(var("a", 0)),
                    right: Box::new(var("b", 1)),
                }),
            },
            Expr::Let {
                name: "prod".to_string(),
                ty: Some(TypeExpr::Int64),
                value: Box::new(Expr::BinOp {
                    op: BinOp::Mul,
                    left: Box::new(var("a", 1)),
                    right: Box::new(var("b", 2)),
                }),
            },
            Expr::Let {
                name: "q".to_string(),
                ty: None,
                value: Box::new(Expr::BinOp {
                    op: BinOp::Div,
                    left: Box::new(var("prod", 0)),
                    right: Box::new(Expr::IntLit(2)),
                }),
            },
            Expr::If {
                cond: Box::new(Expr::BinOp {
                    op: BinOp::Or,
                    left: Box::new(Expr::BinOp {
                        op: BinOp::And,
                        left: Box::new(Expr::BinOp {
                            op: BinOp::Lt,
                            left: Box::new(var("a", 3)),
                            right: Box::new(var("b", 4)),
                        }),
                        right: Box::new(Expr::BinOp {
                            op: BinOp::Eq,
                            left: Box::new(var("a", 3)),
                            right: Box::new(var("a", 3)),
                        }),
                    }),
                    right: Box::new(Expr::BoolLit(false)),
                }),
                then_branch: Box::new(Expr::Return(Box::new(Expr::BinOp {
                    op: BinOp::Add,
                    left: Box::new(var("sum", 2)),
                    right: Box::new(var("q", 0)),
                }))),
                else_branch: Box::new(Expr::Return(Box::new(Expr::BinOp {
                    op: BinOp::Sub,
                    left: Box::new(var("sum", 2)),
                    right: Box::new(var("q", 0)),
                }))),
            },
        ]),
    );

    let (compiled, _) = jit
        .compile_i64_fn(&complex_fn)
        .expect("compile should succeed");
    // a=4 < b=6 => sum=10, prod=24, q=12 => 10 + 12 = 22
    assert_eq!(compiled(4, 6), 22);
    // a=6 >= b=4 => sum=10, prod=24, q=12 => 10 - 12 = -2
    assert_eq!(compiled(6, 4), -2);
}

#[test]
fn live_hot_patch_via_atomic_dispatch_table() {
    let mut jit = AhsareJit::new().expect("JIT init should succeed");
    let table = AtomicDispatchTable::new();

    assert_eq!(table.call_i64_i64("op", 6, 7), None);

    let v1 = make_two_arg_fn(
        "op",
        Expr::BinOp {
            op: BinOp::Add,
            left: Box::new(var("a", 0)),
            right: Box::new(var("b", 1)),
        },
    );
    let (v1_fn, _) = jit.compile_i64_fn(&v1).expect("compile v1 should succeed");
    table.register("op", v1_fn as *const u8);
    assert_eq!(table.call_i64_i64("op", 6, 7), Some(13));

    let v2 = make_two_arg_fn(
        "op",
        Expr::BinOp {
            op: BinOp::Mul,
            left: Box::new(var("a", 0)),
            right: Box::new(var("b", 1)),
        },
    );
    let (v2_fn, _) = jit.compile_i64_fn(&v2).expect("compile v2 should succeed");
    table.hot_patch("op", v2_fn as *const u8);
    assert_eq!(table.call_i64_i64("op", 6, 7), Some(42));
}

#[test]
fn incremental_compile_latency_under_budget() {
    let mut jit = AhsareJit::new().expect("JIT init should succeed");
    let func = make_two_arg_fn(
        "latency_probe",
        Expr::If {
            cond: Box::new(Expr::BinOp {
                op: BinOp::Gt,
                left: Box::new(var("a", 0)),
                right: Box::new(var("b", 1)),
            }),
            then_branch: Box::new(Expr::BinOp {
                op: BinOp::Sub,
                left: Box::new(var("a", 0)),
                right: Box::new(var("b", 1)),
            }),
            else_branch: Box::new(Expr::BinOp {
                op: BinOp::Add,
                left: Box::new(var("a", 0)),
                right: Box::new(var("b", 1)),
            }),
        },
    );

    let (compiled, compile_duration) = jit.compile_i64_fn(&func).expect("compile should succeed");
    assert_eq!(compiled(10, 3), 7);
    let compile_ms = compile_duration.as_secs_f64() * 1000.0;
    println!("incremental_compile_latency_ms={compile_ms:.3}");
    assert!(
        compile_ms < 50.0,
        "expected incremental compile latency < 50 ms, got {compile_ms:.3} ms"
    );
}

#[test]
fn rejects_invalid_arity_and_unbound_vars() {
    let mut jit = AhsareJit::new().expect("JIT init should succeed");
    let nullary = FnDef {
        name: "zero".to_string(),
        params: vec![],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::PURE,
        body: Expr::IntLit(42),
    };
    assert!(matches!(
        jit.compile_i64_fn(&nullary),
        Err(JitError::InvalidArity {
            expected: 2,
            actual: 0
        })
    ));

    let (nullary_fn, _) = jit
        .compile_i64_nullary_fn(&nullary)
        .expect("nullary compile should succeed");
    assert_eq!(nullary_fn(), 42);

    let unbound = make_two_arg_fn("bad", var("missing", 5));
    assert!(matches!(
        jit.compile_i64_fn(&unbound),
        Err(JitError::UnboundVariable {
            debruijn_idx: 5,
            ..
        })
    ));
}

#[test]
fn early_return_in_one_if_branch_falls_through_in_other() {
    let mut jit = AhsareJit::new().expect("JIT init should succeed");
    // if a == 0 { return 999; } else { 0 }; a + b
    let func = make_two_arg_fn(
        "early_ret_one_branch",
        Expr::Block(vec![
            Expr::If {
                cond: Box::new(Expr::BinOp {
                    op: BinOp::Eq,
                    left: Box::new(var("a", 0)),
                    right: Box::new(Expr::IntLit(0)),
                }),
                then_branch: Box::new(Expr::Return(Box::new(Expr::IntLit(999)))),
                else_branch: Box::new(Expr::IntLit(0)),
            },
            Expr::BinOp {
                op: BinOp::Add,
                left: Box::new(var("a", 0)),
                right: Box::new(var("b", 1)),
            },
        ]),
    );

    let (compiled, _) = jit.compile_i64_fn(&func).expect("compile should succeed");
    assert_eq!(compiled(0, 5), 999);
    assert_eq!(compiled(10, 5), 15);
}

#[test]
fn concurrent_readers_observe_clean_hot_patch() {
    use std::sync::Arc;
    use std::thread;

    let mut jit = AhsareJit::new().expect("JIT init should succeed");
    let v1 = make_two_arg_fn(
        "calc",
        Expr::BinOp {
            op: BinOp::Add,
            left: Box::new(var("a", 0)),
            right: Box::new(var("b", 1)),
        },
    );
    let v2 = make_two_arg_fn(
        "calc",
        Expr::BinOp {
            op: BinOp::Mul,
            left: Box::new(var("a", 0)),
            right: Box::new(var("b", 1)),
        },
    );

    let (v1_fn, _) = jit.compile_i64_fn(&v1).expect("v1 compile should succeed");
    let (v2_fn, _) = jit.compile_i64_fn(&v2).expect("v2 compile should succeed");

    let table = Arc::new(AtomicDispatchTable::new());
    table.register("calc", v1_fn as *const u8);

    let handles: Vec<_> = (0..4)
        .map(|_| {
            let t = Arc::clone(&table);
            thread::spawn(move || {
                for _ in 0..2_000 {
                    let out = t.call_i64_i64("calc", 6, 7).expect("slot registered");
                    assert!(out == 13 || out == 42, "unexpected value {out}");
                }
            })
        })
        .collect();

    table.hot_patch("calc", v2_fn as *const u8);

    for h in handles {
        h.join().expect("reader thread should succeed");
    }

    assert_eq!(table.call_i64_i64("calc", 6, 7), Some(42));
}
