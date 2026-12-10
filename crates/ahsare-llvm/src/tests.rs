use super::*;
use ahsare_ast::{BinOp, CapabilityMask, Expr, FnDef, Ownership, Param, TypeExpr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_test_path(label: &str) -> PathBuf {
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "ahsare_llvm_test_{}_{}_{}",
        std::process::id(),
        seq,
        label
    ))
}

fn make_add_fn() -> FnDef {
    FnDef {
        name: "add".to_string(),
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
        capabilities: CapabilityMask(0),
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

fn make_const_fn() -> FnDef {
    FnDef {
        name: "answer".to_string(),
        params: vec![],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask(0),
        body: Expr::Return(Box::new(Expr::IntLit(77))),
    }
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
fn test_compile_llvm_ir_native_o3_and_oz() {
    let add_fn = make_add_fn();

    let out_o3 = temp_test_path("add_o3");
    let report_o3 = compile_llvm_ir_native(&add_fn, 19, 23, LlvmOptLevel::LatencyO3, &out_o3)
        .expect("O3 native LLVM compilation should succeed");
    assert!(report_o3.output_path.exists());
    assert!(report_o3.binary_size_bytes > 0);
    assert!(report_o3.llvm_ir_bytes > 0);
    assert_eq!(report_o3.stdout_output.trim(), "42");
    let magic_o3 = std::fs::read(&report_o3.output_path).unwrap();
    assert!(has_native_exec_magic(&magic_o3), "unexpected native executable magic header");
    let _ = std::fs::remove_file(&report_o3.output_path);

    let out_oz = temp_test_path("add_oz");
    let report_oz = compile_llvm_ir_native(&add_fn, 19, 23, LlvmOptLevel::EnergyOz, &out_oz)
        .expect("Oz native LLVM compilation should succeed");
    assert!(report_oz.output_path.exists());
    assert!(report_oz.binary_size_bytes > 0);
    assert!(report_oz.llvm_ir_bytes > 0);
    assert_eq!(report_oz.stdout_output.trim(), "42");
    let magic_oz = std::fs::read(&report_oz.output_path).unwrap();
    assert!(has_native_exec_magic(&magic_oz), "unexpected native executable magic header");
    let _ = std::fs::remove_file(&report_oz.output_path);
}

#[test]
fn test_compile_llvm_ir_native_zero_args() {
    let const_fn = make_const_fn();
    let out_path = temp_test_path("const_zero_args");
    let report = compile_llvm_ir_native(&const_fn, 0, 0, LlvmOptLevel::LatencyO3, &out_path)
        .expect("0-arg native LLVM compilation should succeed");
    assert_eq!(report.stdout_output.trim(), "77");
    let _ = std::fs::remove_file(&report.output_path);
}

#[test]
fn test_compile_llvm_ir_native_bool_and_if() {
    let max_fn = FnDef {
        name: "max2".to_string(),
        params: vec![
            Param {
                name: "x".to_string(),
                ownership: Ownership::Own,
                ty: TypeExpr::Int64,
            },
            Param {
                name: "y".to_string(),
                ownership: Ownership::Own,
                ty: TypeExpr::Int64,
            },
        ],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask(0),
        body: Expr::If {
            cond: Box::new(Expr::BinOp {
                op: BinOp::Gt,
                left: Box::new(Expr::LocalVar {
                    name: "x".to_string(),
                    debruijn_idx: 0,
                }),
                right: Box::new(Expr::LocalVar {
                    name: "y".to_string(),
                    debruijn_idx: 1,
                }),
            }),
            then_branch: Box::new(Expr::LocalVar {
                name: "x".to_string(),
                debruijn_idx: 0,
            }),
            else_branch: Box::new(Expr::LocalVar {
                name: "y".to_string(),
                debruijn_idx: 1,
            }),
        },
    };
    let out_path = temp_test_path("max2");
    let report = compile_llvm_ir_native(&max_fn, 15, 99, LlvmOptLevel::EnergyOz, &out_path)
        .expect("branching LLVM IR native compilation should succeed");
    assert_eq!(report.stdout_output.trim(), "99");
    let _ = std::fs::remove_file(&out_path);
}

#[test]
fn test_export_cross_target_android_gradle() {
    let add_fn = make_add_fn();
    let dir = temp_test_path("android_gradle");
    let report = export_cross_target("AhsareCalc", &add_fn, CrossTarget::AndroidGradle, &dir)
        .expect("AndroidGradle export should succeed");

    assert_eq!(report.target, CrossTarget::AndroidGradle);
    assert_eq!(CrossTarget::AndroidGradle.label(), "android-gradle");
    assert!(report.total_bytes > 0);
    assert_eq!(
        report.generated_files,
        vec![
            "build.gradle.kts",
            "CMakeLists.txt",
            "src/main/cpp/native_ahsare.c",
            "src/main/java/dev/ahsare/MainActivity.kt",
        ]
    );

    for rel in &report.generated_files {
        assert!(dir.join(rel).is_file(), "missing {rel}");
    }
    let jni_c = std::fs::read_to_string(dir.join("src/main/cpp/native_ahsare.c")).unwrap();
    assert!(jni_c.contains("Java_dev_ahsare_MainActivity_nativeInvoke"));
    assert!(jni_c.contains("long add(long a, long b)"));
    let kt = std::fs::read_to_string(dir.join("src/main/java/dev/ahsare/MainActivity.kt")).unwrap();
    assert!(kt.contains("package dev.ahsare"));
    assert!(kt.contains("System.loadLibrary(\"ahsare_native\")"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_export_cross_target_ios_swiftui() {
    let add_fn = make_add_fn();
    let dir = temp_test_path("ios_swiftui");
    let report = export_cross_target("AhsareCalc", &add_fn, CrossTarget::IosSwiftUi, &dir)
        .expect("IosSwiftUi export should succeed");

    assert_eq!(report.target, CrossTarget::IosSwiftUi);
    assert_eq!(CrossTarget::IosSwiftUi.label(), "ios-swiftui");
    assert!(report.total_bytes > 0);
    assert_eq!(
        report.generated_files,
        vec![
            "Package.swift",
            "Sources/CAhsare/include/AhsareBridge.h",
            "Sources/CAhsare/ahsare_core.c",
            "Sources/AhsareApp/ContentView.swift",
        ]
    );

    for rel in &report.generated_files {
        assert!(dir.join(rel).is_file(), "missing {rel}");
    }
    let header = std::fs::read_to_string(dir.join("Sources/CAhsare/include/AhsareBridge.h")).unwrap();
    assert!(header.contains("long add(long a, long b);"));
    let core_c = std::fs::read_to_string(dir.join("Sources/CAhsare/ahsare_core.c")).unwrap();
    assert!(core_c.contains("long add(long a, long b)"));
    let swift = std::fs::read_to_string(dir.join("Sources/AhsareApp/ContentView.swift")).unwrap();
    assert!(swift.contains("import SwiftUI"));
    assert!(swift.contains("import CAhsare"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_export_cross_target_webgpu_wasm() {
    let add_fn = make_add_fn();
    let dir = temp_test_path("webgpu_wasm");
    let report = export_cross_target("AhsareWeb", &add_fn, CrossTarget::WebGpuWasm, &dir)
        .expect("WebGpuWasm export should succeed");

    assert_eq!(report.target, CrossTarget::WebGpuWasm);
    assert_eq!(CrossTarget::WebGpuWasm.label(), "webgpu-wasm");
    assert_eq!(report.generated_files, vec!["index.html"]);
    assert!(report.total_bytes > 0);

    let html = std::fs::read_to_string(dir.join("index.html")).unwrap();
    assert!(html.contains("navigator.gpu"));
    assert!(html.contains("canvas2d-wasm-fallback"));
    assert!(html.contains("WebAssembly.instantiate"));
    // Base64 of `\0asm\x01\0\0\0` starts with `AGFzbQEAAAA`
    assert!(html.contains("AGFzbQEAAAA"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_export_cross_target_embedded_cortex_m() {
    let add_fn = make_add_fn();
    let dir = temp_test_path("embedded_cortex_m");
    let report = export_cross_target("AhsareMcu", &add_fn, CrossTarget::EmbeddedCortexM, &dir)
        .expect("EmbeddedCortexM export should succeed");

    assert_eq!(report.target, CrossTarget::EmbeddedCortexM);
    assert_eq!(CrossTarget::EmbeddedCortexM.label(), "embedded-cortex-m");
    assert_eq!(
        report.generated_files,
        vec!["ahsare_mcu.c", "linker.ld", "Makefile"]
    );
    assert!(report.total_bytes > 0);

    for rel in &report.generated_files {
        assert!(dir.join(rel).is_file(), "missing {rel}");
    }
    let mcu_c = std::fs::read_to_string(dir.join("ahsare_mcu.c")).unwrap();
    assert!(mcu_c.contains("OptimizeProfile::RealtimeWcet") || mcu_c.contains("Profile: RealtimeWcet"));
    assert!(mcu_c.contains("Reset_Handler"));
    let ld = std::fs::read_to_string(dir.join("linker.ld")).unwrap();
    assert!(ld.contains("FLASH"));
    assert!(ld.contains("RAM"));
    let mk = std::fs::read_to_string(dir.join("Makefile")).unwrap();
    assert!(mk.contains("cortex-m4"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_compile_llvm_ir_native_one_arg_bool_return_and_param_limit() {
    let is_positive = FnDef {
        name: "is_pos".to_string(),
        params: vec![Param {
            name: "n".to_string(),
            ownership: Ownership::Own,
            ty: TypeExpr::Int64,
        }],
        return_type: TypeExpr::Bool,
        capabilities: CapabilityMask(0),
        body: Expr::BinOp {
            op: BinOp::Gt,
            left: Box::new(Expr::LocalVar {
                name: "n".to_string(),
                debruijn_idx: 0,
            }),
            right: Box::new(Expr::IntLit(0)),
        },
    };
    let out_path = temp_test_path("is_pos");
    let report = compile_llvm_ir_native(&is_positive, 5, 0, LlvmOptLevel::LatencyO3, &out_path)
        .expect("1-arg bool-returning LLVM IR compilation should succeed");
    assert_eq!(report.stdout_output.trim(), "1");
    let _ = std::fs::remove_file(&out_path);

    let three_params = FnDef {
        name: "sum3".to_string(),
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
            Param {
                name: "c".to_string(),
                ownership: Ownership::Own,
                ty: TypeExpr::Int64,
            },
        ],
        return_type: TypeExpr::Int64,
        capabilities: CapabilityMask(0),
        body: Expr::IntLit(0),
    };
    let err_out = temp_test_path("sum3_err");
    let err = compile_llvm_ir_native(&three_params, 1, 2, LlvmOptLevel::LatencyO3, &err_out)
        .expect_err("3-parameter function should fail native harness validation");
    assert!(matches!(err, LlvmError::ClangFailed(_)));
}
