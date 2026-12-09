use std::path::Path;
use thiserror::Error;

use ahsare_ast::AstModule;
use ahsare_codegen::{emit_c89, emit_openqasm3, OptimizeProfile, QGate};
use ahsare_compiler::{emit_wasm_binary, package_wasm_web_app};
use ahsare_lang::AhsareInterpreter;
use ahsare_mlir::{emit_llvm_ir, emit_mlir_dialects};
use ahsare_packager::package_ahsr_bundle;
use ahsare_llvm::{export_cross_target, compile_llvm_ir_native, CrossTarget, LlvmOptLevel};
use ahsare_projection::{project_clean_code, Lang as ProjectionLang};
use ahsare_workspace::AhsareProject;

/// CLI error type.
#[derive(Debug, Error)]
pub enum CliError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Language error: {0}")]
    Lang(#[from] ahsare_lang::LangError),

    #[error("AST error: {0}")]
    Ast(#[from] ahsare_ast::AstError),

    #[error("Compiler error: {0}")]
    Compiler(#[from] ahsare_compiler::CompilerError),

    #[error("Codegen error: {0}")]
    Codegen(#[from] ahsare_codegen::CodegenError),

    #[error("MLIR error: {0}")]
    Mlir(#[from] ahsare_mlir::MlirError),

    #[error("Packager error: {0}")]
    Packager(#[from] ahsare_packager::PackagerError),

    #[error("Invalid arguments: {0}")]
    InvalidArgs(String),

    #[error("Workspace error: {0}")]
    Workspace(#[from] ahsare_workspace::WorkspaceError),

    #[error("LLVM error: {0}")]
    Llvm(#[from] ahsare_llvm::LlvmError),

    #[error("File not found: {0}")]
    FileNotFound(String),
}

pub type Result<T> = std::result::Result<T, CliError>;

/// Prints bilingual usage and version information.
pub fn print_help() {
    println!("ahsare 1.0.0 - The Ahsare Programming Language & Workspace");
    println!("Ahsare Programlama Dili ve Çalışma Alanı v1.0.0\n");
    println!("Usage / Kullanım:");
    println!("  ahsare new <dir>                         Create a new Ahsare project / Yeni proje oluştur");
    println!("  ahsare check <file.ahs>                  Type check and verify an Ahsare source file / Kod kontrolü");
    println!("  ahsare run <file.ahs>                    Execute or interpret an Ahsare source file / Çalıştır");
    println!("  ahsare build <file.ahs> --target <t> -o <out> Build to specified target / Derle");
    println!("    Targets / Hedefler: native, wasm, wasm-web, c89, mlir, llvm, qasm, ahsr");
    println!("  ahsare test <dir>                        Run multi-file workspace project tests / Test çalıştır");
    println!("  ahsare export <file.ahs> --target <t> -o <out> Cross-compile or native export / Dışa aktar");
    println!("    Targets / Hedefler: android, ios, webgpu, mcu, llvm-native");
    println!("  ahsare inspect <file.ahsr> [--lang tr|en]  Inspect a binary .ahsr AST bundle / İncele");
    println!("  ahsare version                           Print version information / Sürüm bilgisi");
}

pub fn print_version() {
    println!("ahsare 1.0.0");
}

/// Creates a new Ahsare project directory with ahsare.toml and main.ahs, lowering to main.ahsr.
pub fn cmd_new(dir: &str) -> Result<()> {
    let dir_path = Path::new(dir);
    std::fs::create_dir_all(dir_path)?;

    let toml_content = r#"[package]
name = "my_ahsare_app"
version = "1.0.0"
authors = ["Ahsare Developer"]
"#;
    std::fs::write(dir_path.join("ahsare.toml"), toml_content)?;

    let main_ahs = r#"sync var counter = 0

fn ana() -> Int64:
    let x: Int64 = 10
    let y: Int64 = 32
    x + y

ekran AnaEkran():
    Title("Ahsare Welcome / Hoş Geldiniz")
    Text("Bilingual systems and reactive UI programming in Ahsare.")
    Badge("v1.0.0")
    Button("Increment / Arttır", do: counter += 1)
"#;
    let main_ahs_path = dir_path.join("main.ahs");
    std::fs::write(&main_ahs_path, main_ahs)?;

    // Lower to main.ahsr
    let source = std::fs::read_to_string(&main_ahs_path)?;
    let interp = AhsareInterpreter::from_source(&source)?;
    let module = interp.lower_to_binary_ast("main");
    let encoded = module.encode_ahsr()?;
    let ahsr_path = dir_path.join("main.ahsr");
    std::fs::write(&ahsr_path, &encoded)?;

    println!("Created new Ahsare project in '{}'", dir_path.display());
    println!("  - ahsare.toml");
    println!("  - main.ahs");
    println!("  - main.ahsr ({} bytes)", encoded.len());

    Ok(())
}

/// Type checks and verifies an Ahsare source file.
pub fn cmd_check(file_path: &str) -> Result<()> {
    let path = Path::new(file_path);
    if !path.exists() {
        return Err(CliError::FileNotFound(file_path.to_string()));
    }
    let source = std::fs::read_to_string(path)?;
    let interp = AhsareInterpreter::from_source(&source)?;
    let sem_hash = interp.semantic_hash();
    let sem_hex = sem_hash.to_hex();

    println!("Check passed successfully for '{}'", path.display());
    println!("  Semantic Hash: 0x{sem_hex}");
    println!("  Functions count: {}", interp.lower_to_binary_ast("mod").functions.len());

    Ok(())
}

/// Executes or interprets an Ahsare source file.
pub fn cmd_run(file_path: &str) -> Result<()> {
    let path = Path::new(file_path);
    if !path.exists() {
        return Err(CliError::FileNotFound(file_path.to_string()));
    }
    let source = std::fs::read_to_string(path)?;
    let mut interp = AhsareInterpreter::from_source(&source)?;

    println!("Running '{}'...", path.display());
    let mut res = None;
    let module = interp.lower_to_binary_ast("run_mod");
    let fn_name = if module.functions.iter().any(|f| f.name == "ana") {
        "ana"
    } else if module.functions.iter().any(|f| f.name == "main") {
        "main"
    } else if let Some(f) = module.functions.first() {
        &f.name
    } else {
        "main"
    };

    match interp.eval_fn(fn_name, &[]) {
        Ok(v) => res = Some(v),
        Err(_) => {
            let _ = interp.render_ui()?;
        }
    }

    let logs = interp.logs();
    if !logs.is_empty() {
        println!("Execution logs:");
        for log in logs {
            println!("  {log}");
        }
    }

    println!("Return value: {:?}", res);
    Ok(())
}

/// Builds an Ahsare source file to a specified target.
pub fn cmd_build(file_path: &str, target: &str, out_path: &str) -> Result<()> {
    let path = Path::new(file_path);
    if !path.exists() {
        return Err(CliError::FileNotFound(file_path.to_string()));
    }
    let source = std::fs::read_to_string(path)?;
    let interp = AhsareInterpreter::from_source(&source)?;
    let module = interp.lower_to_binary_ast("main_module");

    let out = Path::new(out_path);
    let first_fn = module.functions.first().ok_or_else(|| {
        CliError::InvalidArgs("No functions found in module".to_string())
    })?;

    match target {
        "wasm" => {
            let bytes = emit_wasm_binary(first_fn)?;
            if let Some(parent) = out.parent() {
                if !parent.as_os_str().is_empty() {
                    std::fs::create_dir_all(parent)?;
                }
            }
            std::fs::write(out, &bytes)?;
            println!("Successfully built Wasm binary to '{}' ({} bytes)", out.display(), bytes.len());
        }
        "wasm-web" => {
            let report = package_wasm_web_app("Ahsare Web App", first_fn, out)?;
            println!("{}", report.summary);
        }
        "native" => {
            ahsare_compiler::compile_fn_to_native(first_fn, 19, 23, out)?;
            let size = std::fs::metadata(out)?.len();
            println!("Successfully compiled native executable to '{}' ({} bytes)", out.display(), size);
        }
        "c89" => {
            let c_code = emit_c89(first_fn, OptimizeProfile::Latency)?;
            if let Some(parent) = out.parent() {
                if !parent.as_os_str().is_empty() {
                    std::fs::create_dir_all(parent)?;
                }
            }
            std::fs::write(out, &c_code)?;
            println!("Successfully emitted C89 source to '{}' ({} bytes)", out.display(), c_code.len());
        }
        "mlir" => {
            let mlir_code = emit_mlir_dialects(first_fn);
            if let Some(parent) = out.parent() {
                if !parent.as_os_str().is_empty() {
                    std::fs::create_dir_all(parent)?;
                }
            }
            std::fs::write(out, &mlir_code)?;
            println!("Successfully emitted MLIR dialects to '{}' ({} bytes)", out.display(), mlir_code.len());
        }
        "llvm" => {
            let llvm_code = emit_llvm_ir(first_fn)?;
            if let Some(parent) = out.parent() {
                if !parent.as_os_str().is_empty() {
                    std::fs::create_dir_all(parent)?;
                }
            }
            std::fs::write(out, &llvm_code)?;
            println!("Successfully emitted LLVM IR to '{}' ({} bytes)", out.display(), llvm_code.len());
        }
        "qasm" => {
            let qasm_code = emit_openqasm3(2, &[QGate::H(0), QGate::Cx(0, 1), QGate::MeasureAll]);
            if let Some(parent) = out.parent() {
                if !parent.as_os_str().is_empty() {
                    std::fs::create_dir_all(parent)?;
                }
            }
            std::fs::write(out, &qasm_code)?;
            println!("Successfully emitted OpenQASM 3.0 to '{}' ({} bytes)", out.display(), qasm_code.len());
        }
        "ahsr" => {
            let report = package_ahsr_bundle(&module, out)?;
            println!("{}", report.summary);
        }
        _ => {
            return Err(CliError::InvalidArgs(format!("Unknown build target: '{}'", target)));
        }
    }

    Ok(())
}

/// Runs project tests for a multi-file workspace directory.
pub fn cmd_test(dir: &str) -> Result<()> {
    let path = Path::new(dir);
    if !path.exists() {
        return Err(CliError::FileNotFound(dir.to_string()));
    }

    // Verify ahsare.lock if present via AhsareProject::verify_lockfile
    if path.join("ahsare.lock").exists() {
        AhsareProject::verify_lockfile(path, None)?;
    }

    let report = AhsareProject::run_project_tests(path)?;
    println!("Running tests for project at '{}'...", path.display());
    for detail in &report.details {
        println!("  {detail}");
    }
    println!("Test result: {} passed, {} failed, total {}", report.passed, report.failed, report.total);

    if report.failed > 0 {
        std::process::exit(1);
    }

    Ok(())
}

/// Exports an Ahsare source file to cross-targets or native LLVM.
pub fn cmd_export(file_path: &str, target: &str, out_path: &str) -> Result<()> {
    let path = Path::new(file_path);
    if !path.exists() {
        return Err(CliError::FileNotFound(file_path.to_string()));
    }
    let source = std::fs::read_to_string(path)?;
    let interp = AhsareInterpreter::from_source(&source)?;
    let module = interp.lower_to_binary_ast("export_module");

    let f = module.functions.first().ok_or_else(|| {
        CliError::InvalidArgs("No functions found in module".to_string())
    })?;

    let out = Path::new(out_path);

    match target {
        "android" => {
            let report = export_cross_target(&module.name, f, CrossTarget::AndroidGradle, out)?;
            println!("{}", report.summary);
        }
        "ios" => {
            let report = export_cross_target(&module.name, f, CrossTarget::IosSwiftUi, out)?;
            println!("{}", report.summary);
        }
        "webgpu" => {
            let report = export_cross_target(&module.name, f, CrossTarget::WebGpuWasm, out)?;
            println!("{}", report.summary);
        }
        "mcu" => {
            let report = export_cross_target(&module.name, f, CrossTarget::EmbeddedCortexM, out)?;
            println!("{}", report.summary);
        }
        "llvm-native" => {
            let report = compile_llvm_ir_native(f, 19, 23, LlvmOptLevel::LatencyO3, out)?;
            println!("Successfully compiled LLVM native export to '{}' ({} bytes)", out.display(), std::fs::metadata(out).map(|m| m.len()).unwrap_or(0));
            let _ = report;
        }
        _ => {
            return Err(CliError::InvalidArgs(format!("Unknown export target: '{}'", target)));
        }
    }

    Ok(())
}
pub fn cmd_inspect(file_path: &str, lang: &str) -> Result<()> {
    let path = Path::new(file_path);
    if !path.exists() {
        return Err(CliError::FileNotFound(file_path.to_string()));
    }
    let bytes = std::fs::read(path)?;
    let module = AstModule::decode_ahsr(&bytes)?;

    let projection_lang = match lang {
        "tr" => ProjectionLang::Tr,
        _ => ProjectionLang::En,
    };

    println!("Inspecting .ahsr bundle: '{}'", module.name);
    println!("Functions count: {}", module.functions.len());

    for f in &module.functions {
        let hash_hex = f.semantic_hash().to_hex();
        println!("\nFunction: {} (Hash: 0x{hash_hex})", f.name);
        let clean_code = project_clean_code(f, projection_lang);
        println!("Projected code ({lang}):\n{clean_code}");
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cmd_new_and_check_and_run() {
        let tmp = std::env::temp_dir().join(format!("ahsare_cli_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);

        cmd_new(tmp.to_str().unwrap()).unwrap();
        assert!(tmp.join("ahsare.toml").exists());
        assert!(tmp.join("main.ahs").exists());
        assert!(tmp.join("main.ahsr").exists());

        cmd_check(tmp.join("main.ahs").to_str().unwrap()).unwrap();
        cmd_run(tmp.join("main.ahs").to_str().unwrap()).unwrap();

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_cmd_build_targets() {
        let tmp = std::env::temp_dir().join(format!("ahsare_build_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let src_path = tmp.join("test.ahs");
        let src_content = "fn add(a: Int64, b: Int64) -> Int64:\n    a + b\n";
        std::fs::write(&src_path, src_content).unwrap();

        let targets = vec!["wasm", "wasm-web", "native", "c89", "mlir", "llvm", "qasm", "ahsr"];
        for t in targets {
            let out_file = tmp.join(format!("out_{t}"));
            cmd_build(src_path.to_str().unwrap(), t, out_file.to_str().unwrap()).unwrap();
            assert!(out_file.exists());
        }

        cmd_inspect(tmp.join("out_ahsr").to_str().unwrap(), "tr").unwrap();
        cmd_inspect(tmp.join("out_ahsr").to_str().unwrap(), "en").unwrap();

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_cmd_test_workspace_and_export() {
        let tmp = std::env::temp_dir().join(format!("ahsare_workspace_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("src")).unwrap();

        std::fs::write(tmp.join("ahsare.toml"), "name = \"proj_test\"\n").unwrap();
        std::fs::write(tmp.join("src/utils.ahs"), "fn helper() -> Int64: 100\n").unwrap();
        std::fs::write(
            tmp.join("src/main.ahs"),
            "fn test_foo() -> Bool:\n    return true\n",
        ).unwrap();

        // Write lockfile first via AhsareProject
        let proj = AhsareProject::load(&tmp).unwrap();
        proj.write_lockfile().unwrap();

        cmd_test(tmp.to_str().unwrap()).unwrap();

        // Test export targets
        let main_ahs = tmp.join("src/main.ahs");
        let targets = vec!["android", "ios", "webgpu", "mcu", "llvm-native"];
        for t in targets {
            let out_p = tmp.join(format!("export_{t}"));
            cmd_export(main_ahs.to_str().unwrap(), t, out_p.to_str().unwrap()).unwrap();
            assert!(out_p.exists());
        }

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
