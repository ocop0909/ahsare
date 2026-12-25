//! Build the public project model without loading private session memory.
use super::{
    digest, directory, draft_sources, identities, project_key, root, CliError, Entry,
    ProjectModule, Result,
};
use serde_json::json;
use std::collections::BTreeMap;

pub(super) fn dna() -> Result<()> {
    let sources = draft_sources()?;
    let manifest = crate::exclusions::load(&root()?)?;
    let rules = manifest
        .as_deref()
        .map(ahsare_lang::context::never::parse)
        .transpose()
        .map_err(CliError::Diagnostic)?
        .unwrap_or_default();
    let mut remaining = 256 << 20;
    let mut entries = BTreeMap::new();
    let mut nodes = Vec::new();
    let mut modules = BTreeMap::new();
    for (path, text) in &sources {
        let mut entry = Entry::default();
        let mut record = json!({"hash":digest(text.as_bytes())});
        match ProjectModule::load(path, &sources, &mut remaining) {
            Ok(module) => {
                let interfaces = module.interfaces();
                let graph = module.graph();
                for (name, signature) in interfaces {
                    nodes.push(json!({"path":path,"name":name,"signature":signature,
                        "calls":graph.calls.get(&name).cloned().unwrap_or_default()}));
                }
                entry.lines = graph.lines;
            }
            Err(reason) => record["unchecked"] = json!(reason),
        }
        modules.insert(path, record);
        entries.insert(path.clone(), entry);
    }
    let ids = identities(&entries, &sources);
    let revision =
        ahsare_lang::context::never::stamp(&sources, manifest.as_deref().unwrap_or(""), "dna/v1");
    println!(
        "{}",
        json!({"schema":1,"revision":revision,"modules":modules,"nodes":nodes,"ids":ids,"rules":rules})
    );
    Ok(())
}

pub fn command(args: &[String]) -> Result<()> {
    if args.first().is_some_and(|v| v == "native") {
        return super::workflow::native(&args[1..]);
    }
    let root = root()?;
    let state = directory()?.join(project_key(&root)).join("agent.db");
    use std::io::Write;
    // Keep the embedded program out of platform-specific argument length limits.
    let mut child = std::process::Command::new(if cfg!(windows) { "python" } else { "python3" })
        .args([
            "-P",
            "-c",
            "import sys;api={};a,b=sys.stdin.buffer.read().split(b'\\0',1);exec(a,api);exec(b,dict(request_api=api))",
        ])
        .stdin(std::process::Stdio::piped())
        .arg(std::env::current_exe()?)
        .arg(state)
        .args(args)
        .spawn()
        .map_err(|e| CliError::Diagnostic(format!("E_AGENT Python 3.11+ {e}")))?;
    let script = concat!(include_str!("request.py"), "\0", include_str!("agent.py"));
    let sent = child
        .stdin
        .take()
        .unwrap()
        .write_all(script.as_bytes());
    let status = child.wait()?;
    sent?;
    if !status.success() {
        std::process::exit(status.code().unwrap_or(1));
    }
    Ok(())
}

/// Exact ordinary BPE with embedded ranks. Users can run this without a project.
pub fn tokens(args: &[String]) -> Result<()> {
    use std::io::Read;
    let [name] = args else {
        return Err(CliError::Diagnostic(
            "E_ARGS tokens cl100k_base|o200k_base < text".into(),
        ));
    };
    let mut text = String::new();
    std::io::stdin()
        .lock()
        .take(1_048_577)
        .read_to_string(&mut text)?;
    if text.len() > 1_048_576 {
        return Err(CliError::Diagnostic("E_LIMIT tokens".into()));
    }
    let bpe = match name.as_str() {
        "cl100k_base" => tiktoken_rs::cl100k_base_singleton(),
        "o200k_base" => tiktoken_rs::o200k_base_singleton(),
        _ => return Err(CliError::Diagnostic("E_TOKENIZER".into())),
    };
    println!("{}", bpe.encode_ordinary(&text).len());
    Ok(())
}
