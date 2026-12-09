//! Self-contained HTML5 + embedded WebAssembly 1.0 web app packager.

use crate::{emit_wasm_binary, BuildReport, CompilerError};
use ahsare_ast::FnDef;
use std::path::Path;

const BASE64_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Compiles `func` to a WebAssembly 1.0 binary, encodes it as Base64 in pure Rust,
/// and writes a standalone responsive HTML5 application to `output_path` that
/// instantiates the `.wasm` module and executes the exported function interactively.
pub fn package_wasm_web_app(
    title: &str,
    func: &FnDef,
    output_path: &Path,
) -> Result<BuildReport, CompilerError> {
    let wasm_bytes = emit_wasm_binary(func)?;
    let wasm_base64 = encode_base64(&wasm_bytes);

    let escaped_title = escape_html(title);
    let escaped_fn = escape_html(&func.name);
    let js_fn_name = escape_js_string(&func.name);

    let inputs_html = build_inputs_html(func);
    let html = format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1.0" />
  <title>{escaped_title}</title>
  <style>
    :root {{
      color-scheme: dark;
      --bg: #0f172a;
      --card: #1e293b;
      --border: #334155;
      --text: #f8fafc;
      --muted: #94a3b8;
      --accent: #38bdf8;
      --accent-hover: #0ea5e9;
    }}
    * {{ box-sizing: border-box; }}
    body {{
      margin: 0;
      min-height: 100vh;
      font-family: system-ui, -apple-system, Segoe UI, Roboto, sans-serif;
      background: radial-gradient(circle at top, #1e293b 0%, var(--bg) 65%);
      color: var(--text);
      display: grid;
      place-items: center;
      padding: 1.5rem;
    }}
    .card {{
      width: 100%;
      max-width: 520px;
      background: var(--card);
      border: 1px solid var(--border);
      border-radius: 16px;
      padding: 1.75rem;
      box-shadow: 0 20px 40px rgba(0, 0, 0, 0.35);
    }}
    h1 {{
      margin: 0 0 0.25rem;
      font-size: 1.5rem;
    }}
    .subtitle {{
      margin: 0 0 1.25rem;
      color: var(--muted);
      font-size: 0.925rem;
    }}
    .field {{
      margin-bottom: 1rem;
    }}
    label {{
      display: block;
      margin-bottom: 0.35rem;
      font-size: 0.875rem;
      color: var(--muted);
    }}
    input {{
      width: 100%;
      padding: 0.65rem 0.8rem;
      border-radius: 10px;
      border: 1px solid var(--border);
      background: #0f172a;
      color: var(--text);
      font-size: 1rem;
    }}
    button {{
      width: 100%;
      margin-top: 0.5rem;
      padding: 0.75rem 1rem;
      border: 0;
      border-radius: 10px;
      background: var(--accent);
      color: #082f49;
      font-weight: 700;
      font-size: 1rem;
      cursor: pointer;
    }}
    button:hover {{
      background: var(--accent-hover);
    }}
    .result-box {{
      margin-top: 1.25rem;
      padding: 0.9rem 1rem;
      border-radius: 10px;
      background: #0f172a;
      border: 1px solid var(--border);
      font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
      word-break: break-all;
    }}
    .meta {{
      margin-top: 0.75rem;
      font-size: 0.8rem;
      color: var(--muted);
    }}
  </style>
</head>
<body>
  <main class="card">
    <h1>{escaped_title}</h1>
    <p class="subtitle">Exported WebAssembly function: <code>{escaped_fn}</code> ({wasm_len} bytes)</p>
    <form id="wasm-form">
      {inputs_html}
      <button type="submit" id="execute-btn">Execute</button>
    </form>
    <div class="result-box" id="result">Loading WebAssembly module...</div>
    <div class="meta">Powered by Ahsare Binary WebAssembly 1.0 Encoder</div>
  </main>
  <script>
    const WASM_BASE64 = "{wasm_base64}";
    const FN_NAME = "{js_fn_name}";
    const PARAM_COUNT = {param_count};

    function decodeBase64(b64) {{
      const bin = atob(b64);
      const bytes = new Uint8Array(bin.length);
      for (let i = 0; i < bin.length; i++) {{
        bytes[i] = bin.charCodeAt(i);
      }}
      return bytes;
    }}

    let wasmInstance = null;
    const resultEl = document.getElementById("result");

    async function initWasm() {{
      try {{
        const bytes = decodeBase64(WASM_BASE64);
        const instantiated = await WebAssembly.instantiate(bytes, {{}});
        wasmInstance = instantiated.instance;
        resultEl.textContent = "Ready. Enter inputs and click Execute.";
      }} catch (err) {{
        resultEl.textContent = "WebAssembly load failed: " + err.message;
      }}
    }}

    document.getElementById("wasm-form").addEventListener("submit", (event) => {{
      event.preventDefault();
      if (!wasmInstance) {{
        resultEl.textContent = "WebAssembly module not ready yet.";
        return;
      }}
      try {{
        const args = [];
        for (let i = 0; i < PARAM_COUNT; i++) {{
          const raw = document.getElementById("arg-" + i).value.trim() || "0";
          args.push(BigInt(raw));
        }}
        const fn = wasmInstance.exports[FN_NAME];
        const output = fn(...args);
        resultEl.textContent = "Result: " + output.toString();
      }} catch (err) {{
        resultEl.textContent = "Execution error: " + err.message;
      }}
    }});

    initWasm();
  </script>
</body>
</html>
"#,
        wasm_len = wasm_bytes.len(),
        param_count = func.params.len(),
    );

    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(output_path, html.as_bytes())?;
    let size_bytes = std::fs::metadata(output_path)?.len();

    Ok(BuildReport {
        target: "wasm32-web".to_string(),
        output_path: Some(output_path.to_path_buf()),
        size_bytes,
        summary: format!(
            "Packaged {} bytes of WebAssembly into standalone HTML app '{}' ({} bytes total)",
            wasm_bytes.len(),
            output_path.display(),
            size_bytes
        ),
    })
}

fn build_inputs_html(func: &FnDef) -> String {
    if func.params.is_empty() {
        return String::from(r#"<p class="subtitle">No parameters required.</p>"#);
    }

    let mut out = String::new();
    for (idx, param) in func.params.iter().enumerate() {
        let fallback_name = if idx == 0 {
            "a"
        } else if idx == 1 {
            "b"
        } else {
            "arg"
        };
        let label_name = if param.name.is_empty() {
            fallback_name.to_string()
        } else {
            escape_html(&param.name)
        };
        let default_val = if idx == 0 { "19" } else if idx == 1 { "23" } else { "0" };
        out.push_str(&format!(
            r#"<div class="field"><label for="arg-{idx}">Input {label_name} (i64)</label><input id="arg-{idx}" name="{label_name}" type="number" step="1" value="{default_val}" required /></div>"#
        ));
    }
    out
}

/// Encodes arbitrary bytes into standard RFC 4648 Base64 with `=` padding.
pub(crate) fn encode_base64(input: &[u8]) -> String {
    if input.is_empty() {
        return String::new();
    }

    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;

        out.push(BASE64_ALPHABET[((triple >> 18) & 0x3f) as usize] as char);
        out.push(BASE64_ALPHABET[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(BASE64_ALPHABET[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(BASE64_ALPHABET[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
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

fn escape_js_string(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '<' => out.push_str("\\u003c"),
            _ => out.push(ch),
        }
    }
    out
}
