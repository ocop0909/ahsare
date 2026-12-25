use crate::commands::{CliError, Result};
use crate::way_back;
use ahsare_lang::{context, disk};
use std::path::Path;

pub fn command(args: &[String]) -> Result<()> {
    if let [cmd, target, rest @ ..] = args {
        if cmd == "context" && target.starts_with('@') && !target.ends_with(".ahs") {
            let name = &target[1..];
            let path = crate::project_memory::resolve(name)?;
            let mut expanded = vec![cmd.clone(), path.to_string_lossy().into_owned(), name.into()];
            expanded.extend_from_slice(rest);
            return command(&expanded);
        }
    }
    let usage = || {
        CliError::InvalidArgs(
            "context FILE.ahs FN [BYTES] | delta FILE.ahs FN 'amount>=500' 300 [--apply REV]"
                .into(),
        )
    };
    let [cmd, file, name, rest @ ..] = args else {
        return Err(usage());
    };
    let path = Path::new(file);
    if path.extension().and_then(|e| e.to_str()) != Some("ahs") {
        return Err(usage());
    }
    let read =
        || std::fs::read_to_string(path).map_err(|e| CliError::Diagnostic(format!("E_READ {e}")));
    let source = read()?;
    if cmd == "context" {
        let budget: usize = match rest {
            [] => 1024,
            [n] => n.parse().map_err(|_| usage())?,
            _ => return Err(usage()),
        };
        let text = context::describe_line(&source, name, budget)
            .map_err(CliError::Diagnostic)?;
        println!("{text}");
        return Ok(());
    }
    let [key, value, opts @ ..] = rest else {
        return Err(usage());
    };
    let change = context::delta(&source, name, key, value.parse().map_err(|_| usage())?)
        .map_err(CliError::Diagnostic)?;
    match opts {
        [] => println!("{}", change.report),
        [flag, rev] if flag == "--apply" => {
            if rev != &change.revision || read()? != source {
                return Err(CliError::Diagnostic("E_STALE".into()));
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
