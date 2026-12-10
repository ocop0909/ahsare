use std::path::Path;
use std::sync::{Arc, Mutex};
use thiserror::Error;

use ahsare_ast::AstModule;
use ahsare_codegen::{emit_c89, emit_openqasm3, OptimizeProfile, QGate};
use ahsare_compiler::{emit_wasm_binary, package_wasm_web_app};
use ahsare_lang::{AhsareInterpreter, LangError, UiNode};
use ahsare_llvm::{compile_llvm_ir_native, export_cross_target, CrossTarget, LlvmOptLevel};
use ahsare_mlir::{emit_llvm_ir, emit_mlir_dialects};
use ahsare_net::{AhsareHttpServer, NetError, RouteHandler};
use ahsare_packager::package_ahsr_bundle;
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

    #[error("Network error: {0}")]
    Net(#[from] NetError),

    #[error("File not found: {0}")]
    FileNotFound(String),
}

pub type Result<T> = std::result::Result<T, CliError>;

/// Prints bilingual usage and version information.
pub fn print_help() {
    println!("ahsare 3.0.1 - The Ahsare Programming Language & Workspace");
    println!("Ahsare Programlama Dili ve Çalışma Alanı v3.0.1\n");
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
    println!("  ahsare serve <file.ahs> [--port 8080]    Serve interactive UI & API routes / Sunucu başlat");
    println!("  ahsare bench                             Run full Ahsare v3.0 CPU T-MAC benchmark suite / CPU testi");
    println!("  ahsare ai-check <file.ahs>               Parse and verify an AI-DSL kernel / Yapay zeka çekirdek kontrolü");
    println!("  ahsare gpu-emit <file.ahs> --target wgsl|cuda [-o out] Emit WebGPU WGSL or CUDA .cu kernel");
    println!("  ahsare gpu-bench                         Run real WebGPU (wgpu) 1.58-bit compute benchmark");
    println!("  ahsare quantize <file.safetensors|--demo> Quantize SafeTensors weights to 1.58-bit t158");
    println!("  ahsare mcp                               Start stdio MCP JSON-RPC 2.0 server for AI agents");
    println!("  ahsare version                           Print version information / Sürüm bilgisi");
}

pub fn print_version() {
    println!("ahsare 3.0.1");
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

fn resolve_native_out_path(out: &Path) -> std::path::PathBuf {
    if cfg!(windows) && out.extension().is_none() {
        out.with_extension("exe")
    } else {
        out.to_path_buf()
    }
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
    let need_fn = || -> Result<&ahsare_ast::FnDef> {
        module.functions.first().ok_or_else(|| {
            CliError::InvalidArgs("No functions found in module".to_string())
        })
    };

    match target {
        "wasm" => {
            let first_fn = need_fn()?;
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
            let first_fn = need_fn()?;
            let report = package_wasm_web_app("Ahsare Web App", first_fn, out)?;
            println!("{}", report.summary);
        }
        "native" => {
            let first_fn = need_fn()?;
            let report = ahsare_compiler::compile_fn_to_native(first_fn, 19, 23, out)?;
            let actual = report
                .output_path
                .as_deref()
                .filter(|p| p.exists())
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| {
                    if out.exists() {
                        out.to_path_buf()
                    } else {
                        resolve_native_out_path(out)
                    }
                });
            let size = std::fs::metadata(&actual)?.len();
            println!(
                "Successfully compiled native executable to '{}' ({} bytes)",
                actual.display(),
                size
            );
        }
        "c89" => {
            let first_fn = need_fn()?;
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
            let first_fn = need_fn()?;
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
            let first_fn = need_fn()?;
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
            let actual = if out.exists() {
                out.to_path_buf()
            } else {
                resolve_native_out_path(out)
            };
            let size = std::fs::metadata(&actual).map(|m| m.len()).unwrap_or(0);
            println!(
                "Successfully compiled LLVM native export to '{}' ({} bytes)",
                actual.display(),
                size
            );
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

/// Starts an embedded HTTP/1.1 server for an Ahsare source program, rendering `ekran`/`view`
/// UI at `GET /`, handling interactive actions at `POST /__action/<id>` and slider updates at
/// `POST /__slider/<var>`, and dispatching `rota`/`route` handlers for all other paths.
pub fn start_app_server(source: &str, bind_addr: &str) -> Result<AhsareHttpServer> {
    let interp = Arc::new(Mutex::new(AhsareInterpreter::from_source(source)?));

    let handler: RouteHandler = Arc::new(move |method, raw_path, body| {
        let (path, query) = match raw_path.split_once('?') {
            Some((p, q)) => (p, Some(q)),
            None => (raw_path, None),
        };

        let Ok(mut guard) = interp.lock() else {
            return (
                500,
                "text/plain; charset=utf-8".to_string(),
                "Interpreter state lock poisoned".to_string(),
            );
        };

        if method.eq_ignore_ascii_case("GET") && path == "/" {
            return render_ui_http_response(&mut guard);
        }

        if method.eq_ignore_ascii_case("POST") {
            if let Some(id_str) = path.strip_prefix("/__action/") {
                let Ok(action_id) = id_str.parse::<usize>() else {
                    return (
                        400,
                        "text/plain; charset=utf-8".to_string(),
                        format!("Invalid UI action id: {id_str}"),
                    );
                };
                return match guard.dispatch_ui_action(action_id) {
                    Ok(()) => render_ui_http_response(&mut guard),
                    Err(LangError::UnknownSymbol(msg)) => {
                        (404, "text/plain; charset=utf-8".to_string(), msg)
                    }
                    Err(err) => (
                        500,
                        "text/plain; charset=utf-8".to_string(),
                        format!("UI action failed: {err}"),
                    ),
                };
            }

            if let Some(var_name) = path.strip_prefix("/__slider/") {
                if var_name.is_empty() || var_name.contains('/') {
                    return (
                        400,
                        "text/plain; charset=utf-8".to_string(),
                        "Invalid slider variable name".to_string(),
                    );
                }
                let Some(val) = parse_slider_value(query, body) else {
                    return (
                        400,
                        "text/plain; charset=utf-8".to_string(),
                        "Missing or invalid integer `val` for slider".to_string(),
                    );
                };
                guard.set_var_i64(var_name, val);
                return render_ui_http_response(&mut guard);
            }
        }

        match guard.eval_route(method, path) {
            Ok(resp) => (200, "text/plain; charset=utf-8".to_string(), resp),
            Err(LangError::UnknownSymbol(msg)) => (
                404,
                "text/plain; charset=utf-8".to_string(),
                format!("Not Found: {msg}"),
            ),
            Err(err) => (
                500,
                "text/plain; charset=utf-8".to_string(),
                format!("Route error: {err}"),
            ),
        }
    });

    Ok(AhsareHttpServer::start(bind_addr, handler)?)
}

/// Serves an Ahsare source file on `127.0.0.1:<port>` until interrupted.
pub fn cmd_serve(file_path: &str, port: u16) -> Result<()> {
    let path = Path::new(file_path);
    if !path.exists() {
        return Err(CliError::FileNotFound(file_path.to_string()));
    }
    let source = std::fs::read_to_string(path)?;
    let bind_addr = format!("127.0.0.1:{port}");
    let server = start_app_server(&source, &bind_addr)?;

    println!("Listening on {}", server.url());
    println!("Press Ctrl+C to stop / Durdurmak için Ctrl+C'ye basın");

    loop {
        std::thread::park();
    }
}

fn render_ui_http_response(interp: &mut AhsareInterpreter) -> (u16, String, String) {
    match interp.render_ui() {
        Ok(nodes) => (
            200,
            "text/html; charset=utf-8".to_string(),
            render_html_page(&nodes),
        ),
        Err(err) => (
            500,
            "text/plain; charset=utf-8".to_string(),
            format!("UI render error: {err}"),
        ),
    }
}

fn parse_slider_value(query: Option<&str>, body: &str) -> Option<i64> {
    if let Some(q) = query {
        for pair in q.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                if k == "val" {
                    if let Ok(parsed) = v.trim().parse::<i64>() {
                        return Some(parsed);
                    }
                }
            }
        }
    }
    let trimmed = body.trim();
    if let Some(v) = trimmed.strip_prefix("val=") {
        return v.trim().parse::<i64>().ok();
    }
    trimmed.parse::<i64>().ok()
}

fn render_html_page(nodes: &[UiNode]) -> String {
    let page_title = nodes
        .iter()
        .find_map(|n| match n {
            UiNode::Title(t) => Some(t.as_str()),
            _ => None,
        })
        .unwrap_or("Ahsare Live App");

    let mut body = String::new();
    for node in nodes {
        render_ui_node(node, &mut body);
    }

    format!(
        r#"<!DOCTYPE html>
<html lang="tr">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<style>
  :root {{ color-scheme: light dark; --bg: #0f172a; --card: #1e293b; --fg: #f8fafc; --muted: #94a3b8; --accent: #f59e0b; --accent-fg: #0f172a; --border: #334155; }}
  * {{ box-sizing: border-box; }}
  body {{ margin: 0; font-family: system-ui, -apple-system, Segoe UI, Roboto, sans-serif; background: var(--bg); color: var(--fg); min-height: 100vh; display: flex; justify-content: center; padding: 2rem 1rem; }}
  main {{ width: 100%; max-width: 600px; display: flex; flex-direction: column; gap: 1rem; }}
  h1 {{ margin: 0 0 0.25rem; font-size: 1.75rem; line-height: 1.2; }}
  .text {{ margin: 0; color: var(--muted); }}
  .badge {{ display: inline-block; padding: 0.45rem 0.85rem; border-radius: 999px; background: #1e293b; border: 1px solid var(--border); font-weight: 600; font-size: 0.95rem; }}
  .progress-block, .slider-block {{ background: var(--card); border: 1px solid var(--border); border-radius: 0.75rem; padding: 0.9rem 1rem; }}
  .progress-header, .slider-header {{ display: flex; justify-content: space-between; margin-bottom: 0.5rem; font-size: 0.95rem; }}
  progress {{ width: 100%; height: 0.85rem; accent-color: var(--accent); }}
  .slider-controls {{ display: flex; align-items: center; gap: 0.6rem; }}
  .slider-controls input[type="range"] {{ flex: 1; accent-color: var(--accent); }}
  .card {{ background: var(--card); border: 1px solid var(--border); border-radius: 0.9rem; padding: 1rem; display: flex; flex-direction: column; gap: 0.65rem; }}
  .hstack {{ display: flex; flex-wrap: wrap; gap: 0.65rem; }}
  .vstack {{ display: flex; flex-direction: column; gap: 0.65rem; }}
  .action-form {{ margin: 0; }}
  button {{ cursor: pointer; font: inherit; font-weight: 600; border: 1px solid var(--border); border-radius: 0.6rem; padding: 0.7rem 1rem; background: var(--accent); color: var(--accent-fg); width: 100%; transition: opacity 0.15s; }}
  button:hover {{ opacity: 0.9; }}
  .btn-step {{ width: 2.25rem; padding: 0.35rem 0; background: #334155; color: var(--fg); }}
</style>
</head>
<body>
<main>
{body}
</main>
<script>if (window.location.pathname !== '/') {{ window.history.replaceState(null, '', '/'); }}</script>
</body>
</html>
"#,
        title = escape_html(page_title),
        body = body
    )
}

fn render_ui_node(node: &UiNode, out: &mut String) {
    match node {
        UiNode::Title(text) => {
            out.push_str("<h1>");
            out.push_str(&escape_html(text));
            out.push_str("</h1>\n");
        }
        UiNode::Text(text) => {
            out.push_str("<p class=\"text\">");
            out.push_str(&escape_html(text));
            out.push_str("</p>\n");
        }
        UiNode::Badge(text) => {
            out.push_str("<div><span class=\"badge\">");
            out.push_str(&escape_html(text));
            out.push_str("</span></div>\n");
        }
        UiNode::Button { id, label } => {
            out.push_str(&format!(
                "<form method=\"POST\" action=\"/__action/{id}\" class=\"action-form\"><button type=\"submit\">{}</button></form>\n",
                escape_html(label)
            ));
        }
        UiNode::Slider {
            var_name,
            label,
            current,
            min,
            max,
        } => {
            let dec = (*current - 1).max(*min);
            let inc = (*current + 1).min(*max);
            let var_esc = escape_html(var_name);
            out.push_str(&format!(
                "<div class=\"slider-block\"><div class=\"slider-header\"><span>{}</span><strong>{current}</strong></div>\
                 <div class=\"slider-controls\">\
                 <form method=\"POST\" action=\"/__slider/{var_esc}?val={dec}\" class=\"action-form\"><button type=\"submit\" class=\"btn-step\">-</button></form>\
                 <input type=\"range\" min=\"{min}\" max=\"{max}\" value=\"{current}\" onchange=\"fetch('/__slider/{var_esc}?val='+encodeURIComponent(this.value),{{method:'POST'}}).then(()=>location.reload())\">\
                 <form method=\"POST\" action=\"/__slider/{var_esc}?val={inc}\" class=\"action-form\"><button type=\"submit\" class=\"btn-step\">+</button></form>\
                 </div></div>\n",
                escape_html(label)
            ));
        }
        UiNode::Progress { label, value, max } => {
            let safe_max = if *max > 0.0 { *max } else { 1.0 };
            out.push_str(&format!(
                "<div class=\"progress-block\"><div class=\"progress-header\"><span>{}</span><span>{value} / {max}</span></div>\
                 <progress value=\"{value}\" max=\"{safe_max}\"></progress></div>\n",
                escape_html(label)
            ));
        }
        UiNode::Container { kind, children } => {
            let class_name = match kind.as_str() {
                "Card" => "card",
                "HStack" => "hstack",
                _ => "vstack",
            };
            out.push_str(&format!("<div class=\"{class_name}\">\n"));
            for child in children {
                render_ui_node(child, out);
            }
            out.push_str("</div>\n");
        }
    }
}

fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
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
            assert!(
                out_file.exists() || (t == "native" && resolve_native_out_path(&out_file).exists()),
                "expected built artifact for target '{t}'"
            );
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
            assert!(
                out_p.exists() || (t == "llvm-native" && resolve_native_out_path(&out_p).exists()),
                "expected exported artifact for target '{t}'"
            );
        }

        let _ = std::fs::remove_dir_all(&tmp);
    }

    fn send_http_request(addr: std::net::SocketAddr, method: &str, path: &str, body: &str) -> (String, String) {
        use std::io::{Read, Write};
        use std::net::TcpStream;

        let mut stream = TcpStream::connect(addr).unwrap();
        let req = format!(
            "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(req.as_bytes()).unwrap();
        stream.flush().unwrap();

        let mut raw = String::new();
        stream.read_to_string(&mut raw).unwrap();
        let (headers, resp_body) = raw.split_once("\r\n\r\n").unwrap();
        (headers.to_string(), resp_body.to_string())
    }

    #[test]
    fn test_kafe_siparis_check_and_build() {
        let example_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/kafe_siparis.ahs");
        assert!(example_path.exists(), "examples/kafe_siparis.ahs should exist");

        cmd_check(example_path.to_str().unwrap()).unwrap();

        let tmp = std::env::temp_dir().join(format!("ahsare_kafe_build_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let out_ahsr = tmp.join("kafe_siparis.ahsr");
        cmd_build(
            example_path.to_str().unwrap(),
            "ahsr",
            out_ahsr.to_str().unwrap(),
        )
        .unwrap();
        assert!(out_ahsr.exists());
        assert!(std::fs::metadata(&out_ahsr).unwrap().len() > 0);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_start_app_server_kafe_siparis() {
        let source = include_str!("../../../examples/kafe_siparis.ahs");
        let mut server = start_app_server(source, "127.0.0.1:0").unwrap();
        let addr = server.local_addr();

        // 1. GET / renders live HTML5 UI
        let (hdr, body) = send_http_request(addr, "GET", "/", "");
        assert!(hdr.starts_with("HTTP/1.1 200 OK"), "unexpected headers: {hdr}");
        assert!(hdr.contains("text/html; charset=utf-8"));
        assert!(body.contains("<!DOCTYPE html>"));
        assert!(body.contains("☕ Ahsare Kafe — Canlı Kasa"));
        assert!(body.contains("Sipariş: 0 | Brüt: 0 USD | İndirim: 0 USD"));
        assert!(body.contains("<progress"));
        assert!(body.contains("action=\"/__action/0\""));
        assert!(body.contains("☕ Kahve Ekle (+12 USD)"));

        // 2. POST /__action/0 clicks Coffee button (+12 USD, adet +1)
        let (hdr, body) = send_http_request(addr, "POST", "/__action/0", "");
        assert!(hdr.starts_with("HTTP/1.1 200 OK"));
        assert!(body.contains("Sipariş: 1 | Brüt: 12 USD | İndirim: 0 USD"));

        // 3. GET /api/ciro reflects live state
        let (hdr, body) = send_http_request(addr, "GET", "/api/ciro", "");
        assert!(hdr.starts_with("HTTP/1.1 200 OK"));
        assert_eq!(body, "Ciro: 12 USD | Sipariş: 1");

        // 4. POST /__action/1 clicks Croissant button (+5 USD, adet +1)
        let (hdr, body) = send_http_request(addr, "POST", "/__action/1", "");
        assert!(hdr.starts_with("HTTP/1.1 200 OK"));
        assert!(body.contains("Sipariş: 2 | Brüt: 17 USD | İndirim: 0 USD"));

        // 5. POST /__action/2 applies 2 USD discount
        let (hdr, body) = send_http_request(addr, "POST", "/__action/2", "");
        assert!(hdr.starts_with("HTTP/1.1 200 OK"));
        assert!(body.contains("Sipariş: 2 | Brüt: 17 USD | İndirim: 2 USD"));

        // 6. POST /__action/3 resets register
        let (hdr, body) = send_http_request(addr, "POST", "/__action/3", "");
        assert!(hdr.starts_with("HTTP/1.1 200 OK"));
        assert!(body.contains("Sipariş: 0 | Brüt: 0 USD | İndirim: 0 USD"));

        // 8. Unknown route and unknown action return 404
        let (hdr, _) = send_http_request(addr, "GET", "/api/unknown", "");
        assert!(hdr.starts_with("HTTP/1.1 404 Not Found"));
        let (hdr, _) = send_http_request(addr, "POST", "/__action/99", "");
        assert!(hdr.starts_with("HTTP/1.1 404 Not Found"));

        server.shutdown();
    }
}

/// Runs the full benchmark suite and prints the summary report table.
pub fn cmd_bench() -> Result<()> {
    let report = ahsare_bench::run_full_benchmark();
    print!("{}", report.format_table());
    Ok(())
}

/// Parses an AI-DSL file, verifies symbolic shapes, computes BLAKE3 hash, token savings, and C preview.
pub fn cmd_ai_check(file_path: &str) -> Result<()> {
    let path = Path::new(file_path);
    if !path.exists() {
        return Err(CliError::FileNotFound(file_path.to_string()));
    }
    let source = std::fs::read_to_string(path)?;
    let kernel = ahsare_ai_dsl::parse_ai_kernel(&source).map_err(|e| CliError::InvalidArgs(e.to_string()))?;
    let proof = ahsare_ai_dsl::verify_shapes(&kernel).map_err(|e| CliError::InvalidArgs(e.to_string()))?;
    let tokens = ahsare_ai_dsl::compare_tokens(ahsare_ai_dsl::PYTORCH_FFN_REF, &source);
    let c_preview = ahsare_ai_dsl::emit_bare_metal_c(&kernel);

    let hash_hex = kernel.kernel_hash.iter().map(|b| format!("{b:02x}")).collect::<String>();

    println!("AI-DSL Kernel Check Passed for '{}'", path.display());
    println!("  Kernel Name: {}", kernel.name);
    println!("  Kernel Hash (BLAKE3): 0x{hash_hex}");
    println!("  Verified Steps ({}):", proof.steps.len());
    for step in &proof.steps {
        println!("    - {step}");
    }
    println!("  Token Savings vs PyTorch: {:.2}% ({}/{})", tokens.savings_percent, tokens.ahsare_tokens, tokens.pytorch_tokens);
    println!("  Generated Bare-Metal C Preview (first 10 lines):");
    for line in c_preview.lines().take(10) {
        println!("    {line}");
    }

    Ok(())
}

/// Emits standalone WebGPU WGSL or NVIDIA CUDA `.cu` code for a verified AI-DSL kernel.
pub fn cmd_gpu_emit(file_path: &str, target: &str, out_path: Option<&str>) -> Result<()> {
    let path = Path::new(file_path);
    if !path.exists() {
        return Err(CliError::FileNotFound(file_path.to_string()));
    }
    let source = std::fs::read_to_string(path)?;
    let kernel = ahsare_ai_dsl::parse_ai_kernel(&source)
        .map_err(|e| CliError::InvalidArgs(e.to_string()))?;
    ahsare_ai_dsl::verify_shapes(&kernel).map_err(|e| CliError::InvalidArgs(e.to_string()))?;

    let code = match target.to_ascii_lowercase().as_str() {
        "wgsl" | "webgpu" => ahsare_gpu::emit_wgsl_shader(&kernel),
        "cuda" | "cu" => ahsare_gpu::emit_cuda_kernel(&kernel),
        other => {
            return Err(CliError::InvalidArgs(format!(
                "unsupported gpu-emit target '{other}' (expected 'wgsl' or 'cuda')"
            )));
        }
    };

    if let Some(out) = out_path {
        if let Some(parent) = Path::new(out).parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        std::fs::write(out, &code)?;
        println!(
            "Emitted {target} GPU kernel ({} bytes) -> {}",
            code.len(),
            out
        );
    } else {
        print!("{code}");
    }
    Ok(())
}

/// Runs a real WebGPU (`wgpu`) 1.58-bit FFN compute benchmark on the local GPU adapter.
pub fn cmd_gpu_bench() -> Result<()> {
    let batch = 8;
    let dim = 256;
    let hidden = 512;
    let w1_dense = ahsare_matrix::DenseMatF32::deterministic_init(dim, hidden, 42);
    let w2_dense = ahsare_matrix::DenseMatF32::deterministic_init(hidden, dim, 43);
    let x_mat = ahsare_matrix::DenseMatF32::deterministic_init(batch, dim, 7);
    let w1 = ahsare_matrix::BitMat158::from_f32_absmean(&w1_dense.data, dim, hidden)
        .map_err(|e| CliError::InvalidArgs(e.to_string()))?;
    let w2 = ahsare_matrix::BitMat158::from_f32_absmean(&w2_dense.data, hidden, dim)
        .map_err(|e| CliError::InvalidArgs(e.to_string()))?;

    match ahsare_gpu::run_wgsl_gpu_benchmark(&w1, &w2, &x_mat.data, batch) {
        Ok(rep) => {
            println!("========================================================================================");
            println!("                      AHSARE v3.0 REAL WEBGPU (WGSL) GPU BENCHMARK                      ");
            println!("========================================================================================");
            println!("  GPU Adapter:    {}", rep.adapter_name);
            println!("  GPU Backend:    {}", rep.backend);
            println!("  Shape:          batch={}, dim={}, hidden={}", rep.batch, rep.dim, rep.hidden);
            println!("  WGSL Size:      {} bytes", rep.wgsl_bytes);
            println!("  GPU Dispatch:   {} µs (full RMSNorm -> t158 W1 -> SiLU -> t158 W2)", rep.elapsed_us);
            println!("  Cosine vs CPU:  {:.6}", rep.cosine_sim_vs_cpu);
            println!("  Checksum:       {:.6}", rep.checksum);
            println!("========================================================================================");
            Ok(())
        }
        Err(ahsare_gpu::GpuError::NoAdapter) => {
            println!("No GPU hardware adapter available in this environment (headless/CI mode).");
            Ok(())
        }
        Err(e) => Err(CliError::InvalidArgs(format!("GPU benchmark error: {e}"))),
    }
}

/// Loads a Hugging Face `.safetensors` file (or `--demo`) and quantizes weights to 1.58-bit `BitMat158`.
pub fn cmd_quantize(path_or_demo: &str) -> Result<()> {
    let bytes = if path_or_demo == "--demo" || path_or_demo == "demo" {
        ahsare_safetensors::write_demo_safetensors(256, 512)
    } else {
        let p = Path::new(path_or_demo);
        if !p.exists() {
            return Err(CliError::FileNotFound(path_or_demo.to_string()));
        }
        std::fs::read(p)?
    };

    let report = ahsare_safetensors::quantize_safetensors_to_t158(&bytes)
        .map_err(|e| CliError::InvalidArgs(e.to_string()))?;

    println!("========================================================================================");
    println!("               AHSARE v3.0 SAFETENSORS -> 1.58-BIT (t158) QUANTIZATION                  ");
    println!("========================================================================================");
    println!("  Layers Quantized: {}", report.layers.len());
    for layer in &report.layers {
        println!(
            "  - {:<36} {:?} {:?}: {} B -> {} B ({:.2}x vs FP32, cos_sim={:.6})",
            layer.name,
            layer.source_dtype,
            layer.shape,
            layer.source_bytes,
            layer.t158_bytes,
            layer.ram_reduction_vs_fp32,
            layer.cosine_sim_tmac_vs_dense
        );
    }
    println!("----------------------------------------------------------------------------------------");
    println!(
        "  Total Source Bytes: {} B | FP32 Equivalent: {} B | t158 Packed: {} B",
        report.total_source_bytes, report.total_fp32_bytes, report.total_t158_bytes
    );
    println!(
        "  Overall RAM Reduction (vs FP32): {:.2}x | Min Cosine Similarity: {:.6}",
        report.overall_ram_reduction_vs_fp32, report.min_cosine_sim
    );
    println!("========================================================================================");
    Ok(())
}

/// Starts the stdio MCP JSON-RPC 2.0 server for AI coding agents.
pub fn cmd_mcp() -> Result<()> {
    ahsare_mcp::run_stdio_server()?;
    Ok(())
}

#[cfg(test)]
mod v3_tests {
    use super::*;

    #[test]
    fn test_cmd_bench_and_ai_check() {
        // 1. Test cmd_bench
        assert!(cmd_bench().is_ok());

        // 2. Test cmd_ai_check with examples/ffn_t158.ahs and temporary .ahs file
        let ffn_example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/ffn_t158.ahs");
        assert!(ffn_example.exists());
        assert!(cmd_ai_check(ffn_example.to_str().unwrap()).is_ok());

        let tmp = std::env::temp_dir().join(format!("ahsare_test_{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let ahs_file = tmp.join("ffn.ahs");
        std::fs::write(&ahs_file, ahsare_ai_dsl::AHSARE_FFN_V2).unwrap();

        assert!(cmd_ai_check(ahs_file.to_str().unwrap()).is_ok());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_cmd_gpu_emit_and_quantize_demo() {
        let ffn_example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/ffn_t158.ahs");
        let tmp = std::env::temp_dir().join(format!("ahsare_v3_cli_{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();

        let wgsl_out = tmp.join("ffn.wgsl");
        let cuda_out = tmp.join("ffn.cu");
        cmd_gpu_emit(ffn_example.to_str().unwrap(), "wgsl", Some(wgsl_out.to_str().unwrap())).unwrap();
        cmd_gpu_emit(ffn_example.to_str().unwrap(), "cuda", Some(cuda_out.to_str().unwrap())).unwrap();

        let wgsl = std::fs::read_to_string(&wgsl_out).unwrap();
        let cuda = std::fs::read_to_string(&cuda_out).unwrap();
        assert!(wgsl.contains("@compute"));
        assert!(cuda.contains("__global__"));

        assert!(cmd_quantize("--demo").is_ok());
        assert!(cmd_gpu_bench().is_ok());

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
