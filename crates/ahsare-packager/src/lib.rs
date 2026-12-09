//! Packager crate for Ahsare applications, bundles, and deployment targets.

use ahsare_ast::{AstModule, FnDef};
use ahsare_mlir::compile_native_executable;
use std::path::{Path, PathBuf};
use thiserror::Error;

/// Errors produced during packaging operations.
#[derive(Debug, Error)]
pub enum PackagerError {
    /// Standard I/O error.
    #[cfg_attr(test, allow(dead_code))]
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// AST serialization or decoding error.
    #[error("AST error: {0}")]
    Ast(#[from] ahsare_ast::AstError),

    /// MLIR or native compilation error.
    #[error("MLIR error: {0}")]
    Mlir(#[from] ahsare_mlir::MlirError),
}

/// Report produced after packaging any target.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PackageReport {
    /// Name or description of the packaging target.
    pub target_name: String,
    /// Path where the packaged artifact was written.
    pub output_path: PathBuf,
    /// Size of the packaged artifact in bytes.
    pub size_bytes: u64,
    /// Summary description of the packaging result.
    pub summary: String,
}

/// Specification for interactive widgets in standalone web apps.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum WebWidgetSpec {
    /// A section title header.
    Title(String),
    /// Static or descriptive text paragraph.
    Text(String),
    /// A status badge or pill.
    Badge(String),
    /// An interactive counter displaying a variable state.
    Counter {
        /// Label for the counter.
        label: String,
        /// State variable name in JS.
        var_name: String,
        /// Initial integer value.
        initial: i64,
    },
    /// An interactive button that updates a counter variable state.
    Button {
        /// Button label.
        label: String,
        /// State variable name to update.
        var_name: String,
        /// Delta value to add on click.
        delta: i64,
    },
}

/// Generates a clean, responsive, self-contained HTML5 + CSS + vanilla JS single-file app
/// (`index.html`) with live interactive state (`state[var_name]`) updated on button clicks,
/// writes to `output_path`, and returns a `PackageReport`.
pub fn package_standalone_web_app(
    app_title: &str,
    widgets: &[WebWidgetSpec],
    output_path: &Path,
) -> Result<PackageReport, PackagerError> {
    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    let mut initial_states = std::collections::HashMap::new();
    for widget in widgets {
        match widget {
            WebWidgetSpec::Counter { var_name, initial, .. } => {
                initial_states.insert(var_name.clone(), *initial);
            }
            WebWidgetSpec::Button { var_name, .. } => {
                initial_states.entry(var_name.clone()).or_insert(0);
            }
            _ => {}
        }
    }

    let mut state_json_parts = Vec::new();
    for (k, v) in &initial_states {
        state_json_parts.push(format!("\"{k}\": {v}"));
    }
    let state_json_str = format!("{{{}}}", state_json_parts.join(", "));

    let mut html_widgets = Vec::new();
    for widget in widgets {
        match widget {
            WebWidgetSpec::Title(t) => {
                html_widgets.push(format!("<h2 class=\"text-2xl font-bold mb-4 text-indigo-700\">{t}</h2>"));
            }
            WebWidgetSpec::Text(txt) => {
                html_widgets.push(format!("<p class=\"text-gray-600 mb-4\">{txt}</p>"));
            }
            WebWidgetSpec::Badge(b) => {
                html_widgets.push(format!(
                    "<span class=\"inline-block bg-indigo-100 text-indigo-800 text-xs font-semibold px-2.5 py-0.5 rounded mb-4\">{b}</span>"
                ));
            }
            WebWidgetSpec::Counter { label, var_name, .. } => {
                html_widgets.push(format!(
                    "<div class=\"bg-white shadow rounded-lg p-4 mb-4 flex items-center justify-between\">\n  <span class=\"font-medium text-gray-700\">{label}:</span>\n  <span id=\"val_{var_name}\" class=\"text-xl font-bold text-indigo-600\">0</span>\n</div>"
                ));
            }
            WebWidgetSpec::Button { label, var_name, delta } => {
                html_widgets.push(format!(
                    "<button onclick=\"updateState('{var_name}', {delta})\" class=\"bg-indigo-600 hover:bg-indigo-700 text-white font-semibold py-2 px-4 rounded-lg shadow mr-2 mb-2 transition\">{label}</button>"
                ));
            }
        }
    }

    let html_content = format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width, initial-scale=1.0">
    <title>{app_title}</title>
    <script src="https://cdn.tailwindcss.com"></script>
    <style>
        body {{ font-family: system-ui, -apple-system, sans-serif; }}
    </style>
</head>
<body class="bg-gray-50 min-h-screen flex flex-col items-center justify-center p-6">
    <div class="max-w-xl w-full bg-white shadow-xl rounded-2xl p-8 border border-gray-100">
        <h1 class="text-3xl font-extrabold text-gray-900 mb-6 text-center">{app_title}</h1>
        <div id="widget-container">
            {}
        </div>
        <div class="mt-8 pt-4 border-t border-gray-100 text-center text-xs text-gray-400">
            Powered by Ahsare Packager &bull; Standalone Web App
        </div>
    </div>

    <script>
        const state = {state_json_str};

        function renderState() {{
            for (const [key, val] of Object.entries(state)) {{
                const el = document.getElementById('val_' + key);
                if (el) {{
                    el.textContent = val;
                }}
            }}
        }}

        function updateState(varName, delta) {{
            if (state[varName] !== undefined) {{
                state[varName] += delta;
                renderState();
            }}
        }}

        // Initial render
        renderState();
    </script>
</body>
</html>
"#,
        html_widgets.join("\n        ")
    );

    std::fs::write(output_path, &html_content)?;
    let size_bytes = std::fs::metadata(output_path)?.len();

    Ok(PackageReport {
        target_name: app_title.to_string(),
        output_path: output_path.to_path_buf(),
        size_bytes,
        summary: format!("Successfully packaged standalone web app '{app_title}' ({size_bytes} bytes)"),
    })
}

/// Calls `ahsare_mlir::compile_native_executable(func, sample_a, sample_b, output_path)`
/// and returns a `PackageReport`.
pub fn package_native_binary(
    func: &FnDef,
    sample_a: i64,
    sample_b: i64,
    output_path: &Path,
) -> Result<PackageReport, PackagerError> {
    let native_report = compile_native_executable(func, sample_a, sample_b, output_path)?;
    Ok(PackageReport {
        target_name: func.name.clone(),
        output_path: native_report.output_path,
        size_bytes: native_report.binary_size_bytes,
        summary: format!(
            "Successfully packaged native binary for '{}' (size: {} bytes, stdout: {})",
            func.name, native_report.binary_size_bytes, native_report.stdout_output.trim()
        ),
    })
}

/// Encodes `module.encode_ahsr()?`, writes to `output_path`, and returns a `PackageReport`.
pub fn package_ahsr_bundle(
    module: &AstModule,
    output_path: &Path,
) -> Result<PackageReport, PackagerError> {
    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let encoded = module.encode_ahsr()?;
    std::fs::write(output_path, &encoded)?;
    let size_bytes = encoded.len() as u64;

    Ok(PackageReport {
        target_name: module.name.clone(),
        output_path: output_path.to_path_buf(),
        size_bytes,
        summary: format!(
            "Successfully packaged .ahsr bundle '{}' ({size_bytes} bytes)",
            module.name
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ahsare_ast::{BinOp, CapabilityMask, Expr, FnDef, Ownership, Param, TypeExpr};

    #[test]
    fn test_package_standalone_web_app() {
        let tmp_dir = std::env::temp_dir().join(format!("ahsare_test_web_{}", std::process::id()));
        let out_path = tmp_dir.join("index.html");

        let widgets = vec![
            WebWidgetSpec::Title("Ahsare Counter Demo".to_string()),
            WebWidgetSpec::Text("Interactive single-file web app test.".to_string()),
            WebWidgetSpec::Badge("v0.2.0".to_string()),
            WebWidgetSpec::Counter {
                label: "Current Count".to_string(),
                var_name: "counter".to_string(),
                initial: 10,
            },
            WebWidgetSpec::Button {
                label: "Increment (+1)".to_string(),
                var_name: "counter".to_string(),
                delta: 1,
            },
            WebWidgetSpec::Button {
                label: "Decrement (-1)".to_string(),
                var_name: "counter".to_string(),
                delta: -1,
            },
        ];

        let report = package_standalone_web_app("Test App", &widgets, &out_path).unwrap();
        assert_eq!(report.target_name, "Test App");
        assert!(out_path.exists());

        let html = std::fs::read_to_string(&out_path).unwrap();
        assert!(html.contains("Test App"));
        assert!(html.contains("Ahsare Counter Demo"));
        assert!(html.contains("counter"));
        assert!(html.contains("updateState"));

        let _ = std::fs::remove_dir_all(tmp_dir);
    }

    #[test]
    fn test_package_ahsr_bundle_roundtrip() {
        let tmp_dir = std::env::temp_dir().join(format!("ahsare_test_bundle_{}", std::process::id()));
        let out_path = tmp_dir.join("test.ahsr");

        let module = AstModule {
            name: "math_mod".to_string(),
            functions: vec![FnDef {
                name: "add_one".to_string(),
                params: vec![Param {
                    name: "x".to_string(),
                    ownership: Ownership::Own,
                    ty: TypeExpr::Int64,
                }],
                return_type: TypeExpr::Int64,
                capabilities: CapabilityMask::PURE,
                body: Expr::BinOp {
                    op: BinOp::Add,
                    left: Box::new(Expr::LocalVar {
                        name: "x".to_string(),
                        debruijn_idx: 0,
                    }),
                    right: Box::new(Expr::IntLit(1)),
                },
            }],
        };

        let report = package_ahsr_bundle(&module, &out_path).unwrap();
        assert_eq!(report.target_name, "math_mod");
        assert!(out_path.exists());
        assert!(report.size_bytes > 0);

        // Decode round-trip
        let decoded_bytes = std::fs::read(&out_path).unwrap();
        let decoded_module = AstModule::decode_ahsr(&decoded_bytes).unwrap();
        assert_eq!(decoded_module.name, "math_mod");
        assert_eq!(decoded_module.functions.len(), 1);
        assert_eq!(decoded_module.functions[0].name, "add_one");

        let _ = std::fs::remove_dir_all(tmp_dir);
    }

    #[test]
    fn test_package_native_binary() {
        let tmp_dir = std::env::temp_dir().join(format!("ahsare_test_native_{}", std::process::id()));
        let out_path = tmp_dir.join("add_bin");

        let func = FnDef {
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
            capabilities: CapabilityMask::PURE,
            body: Expr::BinOp {
                op: BinOp::Add,
                left: Box::new(Expr::LocalVar {
                    name: "a".to_string(),
                    debruijn_idx: 1,
                }),
                right: Box::new(Expr::LocalVar {
                    name: "b".to_string(),
                    debruijn_idx: 0,
                }),
            },
        };

        match package_native_binary(&func, 40, 2, &out_path) {
            Ok(report) => {
                assert_eq!(report.target_name, "add");
                assert!(out_path.exists());
                assert!(report.size_bytes > 0);
            }
            Err(PackagerError::Mlir(ahsare_mlir::MlirError::ClangFailed(_))) => {
                eprintln!("Skipping native binary test: clang not available on PATH");
            }
            Err(e) => panic!("Unexpected packager error: {e:?}"),
        }

        let _ = std::fs::remove_dir_all(tmp_dir);
    }
}
