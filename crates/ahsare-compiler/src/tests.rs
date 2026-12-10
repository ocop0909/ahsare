use super::*;
use crate::web::encode_base64;
use ahsare_ast::{BinOp, CapabilityMask, DimVec, Expr, FnDef, NodeHash, Ownership, Param, TypeExpr};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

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

fn parse_uleb128(bytes: &[u8], offset: &mut usize) -> u32 {
    let mut result = 0u32;
    let mut shift = 0u32;
    loop {
        let byte = bytes[*offset];
        *offset += 1;
        result |= ((byte & 0x7f) as u32) << shift;
        if (byte & 0x80) == 0 {
            return result;
        }
        shift += 7;
    }
}

fn parse_wasm_sections(wasm: &[u8]) -> Vec<(u8, Vec<u8>)> {
    assert!(wasm.len() >= 8);
    assert_eq!(&wasm[0..8], b"\0asm\x01\x00\x00\x00");

    let mut sections = Vec::new();
    let mut pos = 8usize;
    while pos < wasm.len() {
        let id = wasm[pos];
        pos += 1;
        let len = parse_uleb128(wasm, &mut pos) as usize;
        assert!(pos + len <= wasm.len(), "section {id} truncated");
        sections.push((id, wasm[pos..pos + len].to_vec()));
        pos += len;
    }
    assert_eq!(pos, wasm.len());
    sections
}

fn decode_base64(input: &str) -> Vec<u8> {
    fn val(b: u8) -> u8 {
        match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => panic!("invalid base64 char: {b}"),
        }
    }

    let bytes = input.as_bytes();
    assert_eq!(bytes.len() % 4, 0, "base64 length must be a multiple of 4");
    let mut out = Vec::with_capacity((bytes.len() / 4) * 3);
    for chunk in bytes.chunks_exact(4) {
        let a = val(chunk[0]) as u32;
        let b = val(chunk[1]) as u32;
        let c = if chunk[2] == b'=' { 0 } else { val(chunk[2]) as u32 };
        let d = if chunk[3] == b'=' { 0 } else { val(chunk[3]) as u32 };
        let triple = (a << 18) | (b << 12) | (c << 6) | d;
        out.push(((triple >> 16) & 0xff) as u8);
        if chunk[2] != b'=' {
            out.push(((triple >> 8) & 0xff) as u8);
        }
        if chunk[3] != b'=' {
            out.push((triple & 0xff) as u8);
        }
    }
    out
}

fn run_wasm_in_node(wasm: &[u8], fn_name: &str, args: &[i64]) -> Option<i64> {
    let b64 = encode_base64(wasm);
    let args_js = args
        .iter()
        .map(|v| format!("{v}n"))
        .collect::<Vec<_>>()
        .join(", ");
    let script = format!(
        "const bytes = Buffer.from('{b64}', 'base64');\n\
         WebAssembly.instantiate(bytes).then(({{instance}}) => {{\n\
           const res = instance.exports[{fn_name:?}]({args_js});\n\
           process.stdout.write(res.toString());\n\
         }}).catch((e) => {{ console.error(e); process.exit(1); }});"
    );

    let out = match Command::new("node").arg("-e").arg(script).output() {
        Ok(o) => o,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => panic!("failed to run node: {e}"),
    };
    assert!(
        out.status.success(),
        "node WebAssembly execution failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    Some(stdout.trim().parse::<i64>().expect("parse BigInt output"))
}

#[test]
fn emit_wasm_binary_header_sections_and_add() {
    let add_fn = make_add_fn();
    let wasm = emit_wasm_binary(&add_fn).expect("emit add wasm");

    assert_eq!(&wasm[0..8], b"\0asm\x01\x00\x00\x00");

    let sections = parse_wasm_sections(&wasm);
    let section_ids: Vec<u8> = sections.iter().map(|(id, _)| *id).collect();
    assert_eq!(section_ids, vec![1, 3, 7, 10]);

    // Section 1: 1 type, 0x60, 2 params (i64, i64), 1 result (i64)
    assert_eq!(sections[0].1, vec![0x01, 0x60, 0x02, 0x7e, 0x7e, 0x01, 0x7e]);
    // Section 3: 1 function of type 0
    assert_eq!(sections[1].1, vec![0x01, 0x00]);
    // Section 7: exports "add" as func 0
    assert_eq!(sections[2].1, vec![0x01, 0x03, b'a', b'd', b'd', 0x00, 0x00]);
    assert!(sections[2].1.windows(3).any(|w| w == b"add"));

    if let Some(res) = run_wasm_in_node(&wasm, "add", &[19, 23]) {
        assert_eq!(res, 42);
    }
    if let Some(res) = run_wasm_in_node(&wasm, "add", &[-100, 58]) {
        assert_eq!(res, -42);
    }
}

#[test]
fn emit_wasm_binary_if_binop_let_block_return() {
    let func = FnDef {
        name: "compute_branch".to_string(),
        params: vec![
            Param {
                name: "x".to_string(),
                ownership: Ownership::Own,
                ty: TypeExpr::Qty(Box::new(TypeExpr::Int64), DimVec::METER),
            },
            Param {
                name: "flag".to_string(),
                ownership: Ownership::Own,
                ty: TypeExpr::Bool,
            },
        ],
        return_type: TypeExpr::Qty(Box::new(TypeExpr::Int64), DimVec::METER),
        capabilities: CapabilityMask::PURE,
        body: Expr::Block(vec![
            Expr::Let {
                name: "doubled".to_string(),
                ty: Some(TypeExpr::Int64),
                value: Box::new(Expr::BinOp {
                    op: BinOp::Mul,
                    left: Box::new(Expr::LocalVar {
                        name: "x".to_string(),
                        debruijn_idx: 0, // param 0 (`x`)
                    }),
                    right: Box::new(Expr::IntLit(2)),
                }),
            },
            Expr::Let {
                name: "offset".to_string(),
                ty: None,
                value: Box::new(Expr::IntLit(-5)),
            },
            Expr::If {
                cond: Box::new(Expr::BinOp {
                    op: BinOp::And,
                    left: Box::new(Expr::LocalVar {
                        name: "flag".to_string(),
                        debruijn_idx: 3, // [flag, x, doubled, offset] -> idx 3 is flag
                    }),
                    right: Box::new(Expr::BinOp {
                        op: BinOp::Gt,
                        left: Box::new(Expr::LocalVar {
                            name: "doubled".to_string(),
                            debruijn_idx: 1, // idx 1 is doubled
                        }),
                        right: Box::new(Expr::IntLit(10)),
                    }),
                }),
                then_branch: Box::new(Expr::Return(Box::new(Expr::BinOp {
                    op: BinOp::Add,
                    left: Box::new(Expr::LocalVar {
                        name: "doubled".to_string(),
                        debruijn_idx: 1,
                    }),
                    right: Box::new(Expr::LocalVar {
                        name: "offset".to_string(),
                        debruijn_idx: 0,
                    }),
                }))),
                else_branch: Box::new(Expr::BinOp {
                    op: BinOp::Sub,
                    left: Box::new(Expr::LocalVar {
                        name: "doubled".to_string(),
                        debruijn_idx: 1,
                    }),
                    right: Box::new(Expr::LocalVar {
                        name: "offset".to_string(),
                        debruijn_idx: 0,
                    }),
                }),
            },
        ]),
    };

    let wasm = emit_wasm_binary(&func).expect("emit complex wasm");
    let sections = parse_wasm_sections(&wasm);
    assert_eq!(
        sections.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        vec![1, 3, 7, 10]
    );
    assert!(sections[2]
        .1
        .windows(b"compute_branch".len())
        .any(|w| w == b"compute_branch"));

    // Verify code section contains local.set (0x21), if (0x04 0x7e), else (0x05), return (0x0f), block (0x02 0x7e)
    let code_bytes = &sections[3].1;
    assert!(code_bytes.contains(&0x21));
    assert!(code_bytes.windows(2).any(|w| w == [0x04, 0x7e]));
    assert!(code_bytes.windows(2).any(|w| w == [0x02, 0x7e]));
    assert!(code_bytes.contains(&0x05));
    assert!(code_bytes.contains(&0x0f));
    assert!(code_bytes.contains(&0x0b));

    if let Some(res) = run_wasm_in_node(&wasm, "compute_branch", &[10, 1]) {
        // doubled = 20 > 10 && flag == 1 => 20 + (-5) = 15
        assert_eq!(res, 15);
    }
    if let Some(res) = run_wasm_in_node(&wasm, "compute_branch", &[3, 1]) {
        // doubled = 6 <= 10 => 6 - (-5) = 11
        assert_eq!(res, 11);
    }
    if let Some(res) = run_wasm_in_node(&wasm, "compute_branch", &[10, 0]) {
        // flag == 0 => 20 - (-5) = 25
        assert_eq!(res, 25);
    }
}

#[test]
fn emit_wasm_binary_all_binops_and_sleb128_extremes() {
    let ops_fn = FnDef {
        name: "ops".to_string(),
        params: vec![param_i64("a"), param_i64("b")],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::PURE,
        body: Expr::Block(vec![
            Expr::Let {
                name: "cmp_lt".to_string(),
                ty: Some(TypeExpr::Bool),
                value: Box::new(Expr::BinOp {
                    op: BinOp::Lt,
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
                name: "cmp_eq".to_string(),
                ty: Some(TypeExpr::Bool),
                value: Box::new(Expr::BinOp {
                    op: BinOp::Eq,
                    left: Box::new(Expr::LocalVar {
                        name: "a".to_string(),
                        debruijn_idx: 1, // a
                    }),
                    right: Box::new(Expr::IntLit(0)),
                }),
            },
            Expr::If {
                cond: Box::new(Expr::BinOp {
                    op: BinOp::Or,
                    left: Box::new(Expr::LocalVar {
                        name: "cmp_lt".to_string(),
                        debruijn_idx: 1,
                    }),
                    right: Box::new(Expr::LocalVar {
                        name: "cmp_eq".to_string(),
                        debruijn_idx: 0,
                    }),
                }),
                then_branch: Box::new(Expr::BoolLit(true)),
                else_branch: Box::new(Expr::BinOp {
                    op: BinOp::Div,
                    left: Box::new(Expr::LocalVar {
                        name: "a".to_string(),
                        debruijn_idx: 2,
                    }),
                    right: Box::new(Expr::LocalVar {
                        name: "b".to_string(),
                        debruijn_idx: 3,
                    }),
                }),
            },
        ]),
    };

    let wasm = emit_wasm_binary(&ops_fn).expect("emit ops wasm");
    if let Some(res) = run_wasm_in_node(&wasm, "ops", &[3, 7]) {
        assert_eq!(res, 1);
    }
    if let Some(res) = run_wasm_in_node(&wasm, "ops", &[0, -5]) {
        assert_eq!(res, 1);
    }
    if let Some(res) = run_wasm_in_node(&wasm, "ops", &[21, 5]) {
        assert_eq!(res, 4);
    }

    // Extreme i64 constants
    let min_fn = FnDef {
        name: "min_i64".to_string(),
        params: vec![],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::PURE,
        body: Expr::IntLit(i64::MIN),
    };
    let min_wasm = emit_wasm_binary(&min_fn).expect("emit i64::MIN");
    if let Some(res) = run_wasm_in_node(&min_wasm, "min_i64", &[]) {
        assert_eq!(res, i64::MIN);
    }

    let max_fn = FnDef {
        name: "max_i64".to_string(),
        params: vec![],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::PURE,
        body: Expr::IntLit(i64::MAX),
    };
    let max_wasm = emit_wasm_binary(&max_fn).expect("emit i64::MAX");
    if let Some(res) = run_wasm_in_node(&max_wasm, "max_i64", &[]) {
        assert_eq!(res, i64::MAX);
    }
}

#[test]
fn emit_wasm_binary_error_handling() {
    let unbound_fn = FnDef {
        name: "bad_var".to_string(),
        params: vec![param_i64("a")],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::PURE,
        body: Expr::LocalVar {
            name: "missing".to_string(),
            debruijn_idx: 1,
        },
    };
    assert!(matches!(
        emit_wasm_binary(&unbound_fn),
        Err(CompilerError::UnboundVariable(1))
    ));

    let bad_type_fn = FnDef {
        name: "bad_ty".to_string(),
        params: vec![Param {
            name: "f".to_string(),
            ownership: Ownership::Own,
            ty: TypeExpr::Float64,
        }],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::PURE,
        body: Expr::IntLit(0),
    };
    assert!(matches!(
        emit_wasm_binary(&bad_type_fn),
        Err(CompilerError::UnsupportedType(_))
    ));

    let bad_qty_fn = FnDef {
        name: "bad_qty".to_string(),
        params: vec![],
        return_type: TypeExpr::Qty(Box::new(TypeExpr::Float64), DimVec::METER),
        capabilities: CapabilityMask::PURE,
        body: Expr::IntLit(0),
    };
    assert!(matches!(
        emit_wasm_binary(&bad_qty_fn),
        Err(CompilerError::UnsupportedType(_))
    ));

    let bad_expr_fn = FnDef {
        name: "bad_expr".to_string(),
        params: vec![],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask::PURE,
        body: Expr::Call {
            target_hash: NodeHash::ZERO,
            args: vec![],
        },
    };
    assert!(matches!(
        emit_wasm_binary(&bad_expr_fn),
        Err(CompilerError::UnsupportedExpr(_))
    ));
}

#[test]
fn pure_rust_base64_rfc4648_vectors() {
    assert_eq!(encode_base64(b""), "");
    assert_eq!(encode_base64(b"f"), "Zg==");
    assert_eq!(encode_base64(b"fo"), "Zm8=");
    assert_eq!(encode_base64(b"foo"), "Zm9v");
    assert_eq!(encode_base64(b"foob"), "Zm9vYg==");
    assert_eq!(encode_base64(b"fooba"), "Zm9vYmE=");
    assert_eq!(encode_base64(b"foobar"), "Zm9vYmFy");
    assert_eq!(encode_base64(b"\0asm\x01\x00\x00\x00"), "AGFzbQEAAAA=");
}

#[test]
fn package_wasm_web_app_embeds_valid_wasm_and_html() {
    let add_fn = make_add_fn();
    let expected_wasm = emit_wasm_binary(&add_fn).unwrap();

    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let out_path = std::env::temp_dir().join(format!(
        "ahsare_compiler_web_{}_{}.html",
        std::process::id(),
        seq
    ));

    let report = package_wasm_web_app("Ahsare Adder <Demo>", &add_fn, &out_path)
        .expect("package wasm web app");
    assert_eq!(report.output_path.as_deref(), Some(out_path.as_path()));
    assert!(report.size_bytes > 0);

    let html = std::fs::read_to_string(&out_path).expect("read packaged html");
    let _ = std::fs::remove_file(&out_path);

    assert!(html.contains("<!DOCTYPE html>"));
    assert!(html.contains("Ahsare Adder &lt;Demo&gt;"));
    assert!(html.contains("WebAssembly.instantiate"));
    assert!(html.contains("Execute"));
    assert!(html.contains("arg-0"));
    assert!(html.contains("arg-1"));

    let marker = "const WASM_BASE64 = \"";
    let start = html.find(marker).expect("WASM_BASE64 constant") + marker.len();
    let end = html[start..].find('"').expect("closing quote") + start;
    let b64_payload = &html[start..end];
    assert!(!b64_payload.is_empty());

    let decoded = decode_base64(b64_payload);
    assert_eq!(decoded, expected_wasm);
    assert_eq!(&decoded[0..8], b"\0asm\x01\x00\x00\x00");
}

#[test]
fn compile_fn_to_native_builds_and_executes_elf() {
    let add_fn = make_add_fn();
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let base_out_path = std::env::temp_dir().join(format!(
        "ahsare_compiler_native_{}_{}",
        std::process::id(),
        seq
    ));
    #[cfg(target_os = "windows")]
    let out_path = base_out_path.with_extension("exe");
    #[cfg(not(target_os = "windows"))]
    let out_path = base_out_path;

    let report = compile_fn_to_native(&add_fn, 19, 23, &out_path).expect("compile native executable");
    let actual_out = report.output_path.as_deref().unwrap_or(&out_path);
    assert!(report.size_bytes > 0);
    assert!(report.summary.contains("42"));

    let binary = std::fs::read(actual_out).expect("read native executable");
    #[cfg(target_os = "linux")]
    assert!(binary.starts_with(b"\x7fELF"), "expected ELF header");
    #[cfg(target_os = "macos")]
    assert!(
        binary.starts_with(b"\xcf\xfa\xed\xfe")
            || binary.starts_with(b"\xfe\xed\xfa\xcf")
            || binary.starts_with(b"\xca\xfe\xba\xbe"),
        "expected Mach-O header"
    );
    #[cfg(target_os = "windows")]
    assert!(binary.starts_with(b"MZ"), "expected PE MZ header");

    let run_out = Command::new(actual_out).output().expect("execute native executable");
    let _ = std::fs::remove_file(actual_out);
    let _ = std::fs::remove_file(&out_path);
    assert!(run_out.status.success());
    assert_eq!(String::from_utf8_lossy(&run_out.stdout).trim(), "42");
}
