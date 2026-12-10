use super::*;
use ahsare_ast::{BinOp, CapabilityMask, Expr, FnDef, NodeHash, Ownership, Param, TypeExpr};
use std::process::Command;

fn param_i64(name: &str) -> Param {
    Param {
        name: name.to_string(),
        ownership: Ownership::Own,
        ty: TypeExpr::Int64,
    }
}

fn make_add_fn() -> FnDef {
    FnDef {
        name: "add".to_string(),
        params: vec![param_i64("a"), param_i64("b")],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::PURE,
        body: Expr::Return(Box::new(Expr::BinOp {
            op: BinOp::Add,
            left: Box::new(Expr::LocalVar {
                name: "a".to_string(),
                debruijn_idx: 0,
            }),
            right: Box::new(Expr::LocalVar {
                name: "b".to_string(),
                debruijn_idx: 1,
            }),
        })),
    }
}

fn validate_llvm_with_llvm_as(ir: &str) {
    let mut child = match Command::new("llvm-as")
        .arg("-")
        .arg("-o")
        .arg("/dev/null")
        .stdin(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => panic!("failed to spawn llvm-as: {e}"),
    };

    use std::io::Write;
    child
        .stdin
        .as_mut()
        .expect("stdin piped")
        .write_all(ir.as_bytes())
        .expect("write IR");
    let out = child.wait_with_output().expect("wait llvm-as");
    assert!(
        out.status.success(),
        "llvm-as rejected IR:\n{}\nstderr: {}",
        ir,
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn mlir_dialects_pure_core_and_tensor() {
    let func = make_add_fn();
    let mlir = emit_mlir_dialects(&func);

    assert!(mlir.contains("ahsare.core"));
    assert!(mlir.contains("ahsare.tensor"));
    assert!(mlir.contains("ahsare.capabilities = \"PURE\""));
    assert!(mlir.contains("ahsare.core.func @add("));
    assert!(mlir.contains("ahsare.core.add %arg0, %arg1"));
    assert!(mlir.contains("ahsare.core.return"));
    assert!(!mlir.contains("ahsare.secret"));
    assert!(!mlir.contains("ahsare.quantum"));
}

#[test]
fn mlir_dialects_secret_and_quantum() {
    let secret_fn = FnDef {
        name: "ct_compare".to_string(),
        params: vec![param_i64("x"), param_i64("y")],
        return_type: TypeExpr::Bool,
        capabilities: CapabilityMask::ENCLAVE,
        body: Expr::Return(Box::new(Expr::CtEq(
            Box::new(Expr::SecretWrap(Box::new(Expr::LocalVar {
                name: "x".to_string(),
                debruijn_idx: 0,
            }))),
            Box::new(Expr::SecretWrap(Box::new(Expr::LocalVar {
                name: "y".to_string(),
                debruijn_idx: 1,
            }))),
        ))),
    };
    let secret_mlir = emit_mlir_dialects(&secret_fn);
    assert!(secret_mlir.contains("ahsare.secret"));
    assert!(secret_mlir.contains("ahsare.secret.wrap"));
    assert!(secret_mlir.contains("ahsare.secret.ct_eq"));
    assert!(secret_mlir.contains("ENCLAVE"));

    let quantum_fn = FnDef {
        name: "measure_bell".to_string(),
        params: vec![],
        return_type: TypeExpr::Bool,
        capabilities: CapabilityMask::QUANTUM | CapabilityMask::MESH,
        body: Expr::Block(vec![
            Expr::Let {
                name: "q".to_string(),
                ty: Some(TypeExpr::Qubit),
                value: Box::new(Expr::QubitNew),
            },
            Expr::SyncWrite {
                key: "qstate".to_string(),
                value: Box::new(Expr::IntLit(1)),
            },
            Expr::Return(Box::new(Expr::QubitMeasure(Box::new(Expr::LocalVar {
                name: "q".to_string(),
                debruijn_idx: 0,
            })))),
        ]),
    };
    let q_mlir = emit_mlir_dialects(&quantum_fn);
    assert!(q_mlir.contains("ahsare.quantum"));
    assert!(q_mlir.contains("ahsare.quantum.alloc"));
    assert!(q_mlir.contains("ahsare.quantum.measure"));
    assert!(q_mlir.contains("QUANTUM | MESH"));
    assert!(q_mlir.contains("ahsare.core.sync_write"));

    // CapabilityMask::QUANTUM alone also enables ahsare.quantum dialect.
    let cap_only = FnDef {
        name: "q_cap".to_string(),
        params: vec![],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::QUANTUM,
        body: Expr::Call {
            target_hash: NodeHash::ZERO,
            args: vec![Expr::IntLit(7)],
        },
    };
    let cap_mlir = emit_mlir_dialects(&cap_only);
    assert!(cap_mlir.contains("ahsare.quantum"));
    assert!(cap_mlir.contains("ahsare.core.call"));
}

#[test]
fn llvm_ir_arithmetic_and_control_flow() {
    let arith_fn = FnDef {
        name: "arith_ops".to_string(),
        params: vec![param_i64("a"), param_i64("b")],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::PURE,
        body: Expr::Block(vec![
            Expr::Let {
                name: "sum".to_string(),
                ty: Some(TypeExpr::Int64),
                value: Box::new(Expr::BinOp {
                    op: BinOp::Add,
                    left: Box::new(Expr::LocalVar {
                        name: "a".to_string(),
                        debruijn_idx: 0,
                    }),
                    right: Box::new(Expr::LocalVar {
                        name: "b".to_string(),
                        debruijn_idx: 1,
                    }),
                }),
            },
            Expr::Let {
                name: "diff".to_string(),
                ty: Some(TypeExpr::Int64),
                value: Box::new(Expr::BinOp {
                    op: BinOp::Sub,
                    left: Box::new(Expr::LocalVar {
                        name: "a".to_string(),
                        debruijn_idx: 0,
                    }),
                    right: Box::new(Expr::LocalVar {
                        name: "b".to_string(),
                        debruijn_idx: 1,
                    }),
                }),
            },
            Expr::Let {
                name: "prod".to_string(),
                ty: Some(TypeExpr::Int64),
                value: Box::new(Expr::BinOp {
                    op: BinOp::Mul,
                    left: Box::new(Expr::LocalVar {
                        name: "sum".to_string(),
                        debruijn_idx: 1,
                    }),
                    right: Box::new(Expr::LocalVar {
                        name: "diff".to_string(),
                        debruijn_idx: 0,
                    }),
                }),
            },
            Expr::Return(Box::new(Expr::BinOp {
                op: BinOp::Div,
                left: Box::new(Expr::LocalVar {
                    name: "prod".to_string(),
                    debruijn_idx: 0,
                }),
                right: Box::new(Expr::IntLit(2)),
            })),
        ]),
    };

    let ir = emit_llvm_ir(&arith_fn).unwrap();
    assert!(ir.contains("define i64 @arith_ops(i64 %a, i64 %b)"));
    assert!(ir.contains("add i64"));
    assert!(ir.contains("sub i64"));
    assert!(ir.contains("mul i64"));
    assert!(ir.contains("sdiv i64"));
    assert!(ir.contains("ret i64"));
    validate_llvm_with_llvm_as(&ir);

    // Branching with icmp eq/slt/sgt and phi
    let branch_fn = FnDef {
        name: "clamp_cmp".to_string(),
        params: vec![param_i64("x"), param_i64("y")],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::PURE,
        body: Expr::If {
            cond: Box::new(Expr::BinOp {
                op: BinOp::Lt,
                left: Box::new(Expr::LocalVar {
                    name: "x".to_string(),
                    debruijn_idx: 0,
                }),
                right: Box::new(Expr::LocalVar {
                    name: "y".to_string(),
                    debruijn_idx: 1,
                }),
            }),
            then_branch: Box::new(Expr::If {
                cond: Box::new(Expr::BinOp {
                    op: BinOp::Eq,
                    left: Box::new(Expr::LocalVar {
                        name: "x".to_string(),
                        debruijn_idx: 0,
                    }),
                    right: Box::new(Expr::IntLit(0)),
                }),
                then_branch: Box::new(Expr::IntLit(100)),
                else_branch: Box::new(Expr::LocalVar {
                    name: "x".to_string(),
                    debruijn_idx: 0,
                }),
            }),
            else_branch: Box::new(Expr::If {
                cond: Box::new(Expr::BinOp {
                    op: BinOp::Gt,
                    left: Box::new(Expr::LocalVar {
                        name: "x".to_string(),
                        debruijn_idx: 0,
                    }),
                    right: Box::new(Expr::IntLit(10)),
                }),
                then_branch: Box::new(Expr::IntLit(10)),
                else_branch: Box::new(Expr::LocalVar {
                    name: "y".to_string(),
                    debruijn_idx: 1,
                }),
            }),
        },
    };

    let branch_ir = emit_llvm_ir(&branch_fn).unwrap();
    assert!(branch_ir.contains("icmp slt i64"));
    assert!(branch_ir.contains("icmp eq i64"));
    assert!(branch_ir.contains("icmp sgt i64"));
    assert!(branch_ir.contains("br i1"));
    assert!(branch_ir.contains("label %then_"));
    assert!(branch_ir.contains("label %else_"));
    assert!(branch_ir.contains("phi i64"));
    validate_llvm_with_llvm_as(&branch_ir);
}

#[test]
fn llvm_ir_early_return_both_branches_and_unsupported() {
    let early_ret_fn = FnDef {
        name: "early_ret".to_string(),
        params: vec![param_i64("x")],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::PURE,
        body: Expr::If {
            cond: Box::new(Expr::BinOp {
                op: BinOp::Gt,
                left: Box::new(Expr::LocalVar {
                    name: "x".to_string(),
                    debruijn_idx: 0,
                }),
                right: Box::new(Expr::IntLit(0)),
            }),
            then_branch: Box::new(Expr::Return(Box::new(Expr::IntLit(1)))),
            else_branch: Box::new(Expr::Return(Box::new(Expr::IntLit(-1)))),
        },
    };
    let ir = emit_llvm_ir(&early_ret_fn).unwrap();
    validate_llvm_with_llvm_as(&ir);

    let unsupported_fn = FnDef {
        name: "q".to_string(),
        params: vec![],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::QUANTUM,
        body: Expr::QubitNew,
    };
    assert!(matches!(
        emit_llvm_ir(&unsupported_fn),
        Err(MlirError::UnsupportedExpr(_))
    ));
}

#[test]
fn tensor2d_ops_and_shape_checks() {
    let a = Tensor2D::new(2, 3, vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]).unwrap();
    let b = Tensor2D::new(3, 2, vec![7.0, 8.0, 9.0, 10.0, 11.0, 12.0]).unwrap();
    let c = a.matmul(&b).unwrap();
    assert_eq!(c.rows, 2);
    assert_eq!(c.cols, 2);
    assert_eq!(c.data, vec![58.0, 64.0, 139.0, 154.0]);

    let neg = Tensor2D::new(2, 2, vec![-3.0, 0.0, 2.5, -0.1]).unwrap();
    assert_eq!(neg.relu().data, vec![0.0, 0.0, 2.5, 0.0]);

    let z = Tensor2D::zeros(2, 4);
    assert_eq!(z.data, vec![0.0; 8]);

    assert!(matches!(
        Tensor2D::new(2, 2, vec![1.0, 2.0]),
        Err(MlirError::ShapeMismatch { .. })
    ));
    assert!(matches!(
        a.matmul(&a),
        Err(MlirError::ShapeMismatch { .. })
    ));
}

#[test]
fn autodiff_mse_linear_matches_finite_differences() {
    // Inputs (3x2), Weights (2x2), Targets (3x2) chosen so z = inputs @ weights
    // has both strictly positive and strictly negative entries (away from 0 kink).
    let inputs = Tensor2D::new(3, 2, vec![1.0, -0.5, 0.25, 1.5, -1.2, 0.8]).unwrap();
    let weights = Tensor2D::new(2, 2, vec![0.7, -0.4, 0.3, 0.9]).unwrap();
    let targets = Tensor2D::new(3, 2, vec![0.2, 0.1, 0.8, 1.0, -0.5, 0.4]).unwrap();

    let ad = autodiff_mse_linear(&inputs, &weights, &targets).unwrap();
    assert_eq!(ad.grad_weights.rows, weights.rows);
    assert_eq!(ad.grad_weights.cols, weights.cols);
    assert!(ad.loss > 0.0);

    let eps = 1e-6;
    for idx in 0..weights.data.len() {
        let mut w_plus = weights.clone();
        w_plus.data[idx] += eps;
        let loss_plus = autodiff_mse_linear(&inputs, &w_plus, &targets).unwrap().loss;

        let mut w_minus = weights.clone();
        w_minus.data[idx] -= eps;
        let loss_minus = autodiff_mse_linear(&inputs, &w_minus, &targets).unwrap().loss;

        let numerical_grad = (loss_plus - loss_minus) / (2.0 * eps);
        let analytical_grad = ad.grad_weights.data[idx];
        let diff = (analytical_grad - numerical_grad).abs();
        assert!(
            diff < 1e-5,
            "gradient mismatch at idx {idx}: analytical={analytical_grad}, numerical={numerical_grad}, diff={diff}"
        );
    }

    // Target shape mismatch check
    let bad_targets = Tensor2D::zeros(2, 2);
    assert!(matches!(
        autodiff_mse_linear(&inputs, &weights, &bad_targets),
        Err(MlirError::ShapeMismatch { .. })
    ));
}

fn has_native_exec_magic(bytes: &[u8]) -> bool {
    #[cfg(target_os = "linux")]
    {
        bytes.starts_with(b"\x7fELF")
    }
    #[cfg(target_os = "macos")]
    {
        bytes.starts_with(b"\xcf\xfa\xed\xfe")
            || bytes.starts_with(b"\xfe\xed\xfa\xcf")
            || bytes.starts_with(b"\xca\xfe\xba\xbe")
    }
    #[cfg(target_os = "windows")]
    {
        bytes.starts_with(b"MZ")
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        !bytes.is_empty()
    }
}

#[test]
fn compile_native_executable_produces_elf_and_runs() {
    let func = make_add_fn();
    let out_path = std::env::temp_dir().join(format!(
        "ahsare_mlir_test_bin_{}",
        std::process::id()
    ));

    let report = compile_native_executable(&func, 19, 23, &out_path).unwrap();
    assert!(report.clang_used);
    assert!(report.output_path.exists());
    assert!(report.binary_size_bytes > 0);
    assert_eq!(report.stdout_output.trim(), "42");

    let bytes = std::fs::read(&report.output_path).unwrap();
    assert!(has_native_exec_magic(&bytes), "unexpected native binary header");

    let _ = std::fs::remove_file(&report.output_path);
}
