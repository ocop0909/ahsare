use crate::commands::{CliError, Result};
use crate::way_back;
use ahsare_lang::{context, disk};
use std::path::Path;

pub fn command(args: &[String]) -> Result<()> {
    let usage = || {
        CliError::InvalidArgs(
            "context (FILE.ahs FN | @FN) [BYTES] | delta (FILE.ahs FN | @FN) TEST NEW [--preserve POLICY] [--apply REV]"
                .into(),
        )
    };
    let [cmd, target, tail @ ..] = args else {
        return Err(usage());
    };
    let query = target
        .strip_prefix('@')
        .filter(|_| !target.ends_with(".ahs"));
    let address = query.map(crate::project_memory::resolve).transpose()?;
    let (path, name, rest) = if let Some(addr) = &address {
        (addr.path.as_path(), addr.name.as_str(), tail)
    } else {
        let [name, rest @ ..] = tail else {
            return Err(usage());
        };
        (Path::new(target), name.as_str(), rest)
    };
    if path.extension().and_then(|e| e.to_str()) != Some("ahs") {
        return Err(usage());
    }
    let read =
        || std::fs::read_to_string(path).map_err(|e| CliError::Diagnostic(format!("E_READ {e}")));
    let source = read()?;
    if address.as_ref().is_some_and(|a| a.source() != source) {
        return Err(CliError::Diagnostic("E_STALE".into()));
    }
    let module = address.as_ref().map(|a| a.module()).transpose()?;
    if cmd == "context" {
        let budget: usize = match rest {
            [] => 1024,
            [n] => n.parse().map_err(|_| usage())?,
            _ => return Err(usage()),
        };
        let text = match &module {
            Some(m) => m.describe_line(name, budget),
            None => context::describe_line(&source, name, budget),
        }
        .map_err(CliError::Diagnostic)?;
        println!("{text}");
        return Ok(());
    }
    let [key, value, opts @ ..] = rest else {
        return Err(usage());
    };
    let (policy, opts) = match opts {
        [flag, spec, rest @ ..] if flag == "--preserve" => (Some(spec.as_str()), rest),
        _ => (None, opts),
    };
    let new = value.parse().map_err(|_| usage())?;
    let change = match &module {
        Some(m) => m.delta_with_policy(name, key, new, policy),
        None => context::delta_with_policy(&source, name, key, new, policy),
    }
    .map_err(CliError::Diagnostic)?;
    match opts {
        [] => println!("{}", change.report),
        [flag, rev] if flag == "--apply" => {
            if rev != &change.revision || read()? != source {
                return Err(CliError::Diagnostic("E_STALE".into()));
            }
            if let Some(query) = query {
                let fresh = crate::project_memory::resolve(query)?;
                if fresh.path != path || fresh.name != name || fresh.module()?.revision() != *rev {
                    return Err(CliError::Diagnostic("E_STALE".into()));
                }
            }
            if way_back::active() || std::env::var("AHSARE_UNDO").is_ok_and(|s| s == "0") {
                return Err(CliError::Diagnostic(
                    "E_UNDO run delta directly with undo enabled".into(),
                ));
            }
            way_back::need_home()?;
            way_back::begin("delta");
            let result = disk::write(path, change.source.as_bytes());
            if let Some(note) = way_back::finish(result.is_err()) {
                eprintln!("{note}")
            }
            result.map_err(|e| CliError::Diagnostic(format!("E_WRITE {e}")))?;
            println!("applied {}", change.report);
        }
        _ => return Err(usage()),
    }
    Ok(())
}
