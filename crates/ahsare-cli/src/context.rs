use crate::commands::{CliError, Result};
use crate::project_memory::cases;
use crate::way_back;
use ahsare_lang::{context, disk};
use std::path::Path;

pub fn command(args: &[String]) -> Result<()> {
    let usage = || {
        CliError::InvalidArgs(
            "context (FILE.ahs FN | @FN) [BYTES] | delta (FILE.ahs FN | @FN) TEST NEW [--preserve POLICY] [--caller @id:ID POLICY] [--remember | --apply REV]"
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
    let mut policy = None;
    let mut callers = Vec::new();
    let mut remember = false;
    let mut apply = None;
    let mut flags = opts.iter().map(String::as_str);
    while let Some(flag) = flags.next() {
        match flag {
            "--preserve" if policy.is_none() => policy = Some(flags.next().ok_or_else(usage)?),
            "--caller" if query.is_some() => {
                let id = flags
                    .next()
                    .and_then(|v| v.strip_prefix("@id:"))
                    .filter(|id| context::valid_id(id))
                    .ok_or_else(usage)?;
                callers.push((id.to_owned(), flags.next().ok_or_else(usage)?.to_owned()));
            }
            "--remember" if !remember => remember = true,
            "--apply" if apply.is_none() => apply = Some(flags.next().ok_or_else(usage)?),
            _ => return Err(usage()),
        }
    }
    let target_id = query.and_then(|v| v.strip_prefix("id:"));
    if remember
        && (target_id.is_none() || apply.is_some() || (policy.is_none() && callers.is_empty()))
    {
        return Err(usage());
    }
    let new = value.parse().map_err(|_| usage())?;
    let mut change = match &module {
        Some(m) => match m.reviewed_delta(name, key, new, policy, &callers) {
            Ok(change) => change,
            Err(mut failure) => {
                if remember {
                    if let (Some(id), Some(case)) =
                        (failure.caller.as_deref().or(target_id), failure.witness)
                    {
                        let token = cases::remember(id, case)?;
                        failure.message.push_str(&format!(" saved={token}"));
                    }
                }
                return Err(CliError::Diagnostic(failure.message));
            }
        },
        None => context::delta_with_policy(&source, name, key, new, policy)
            .map_err(CliError::Diagnostic)?,
    };
    let mut verified = 0;
    let manifest = if let Some(addr) = &address {
        let path = crate::project_memory::root()?;
        let text = crate::exclusions::load(&path)?;
        if let Some(policy) = &text {
            verified = context::never::guard_delta(&addr.sources, &addr.key, policy, &mut change)
                .map_err(CliError::Diagnostic)?;
        } else {
            crate::exclusions::standalone(&addr.path)?;
        }
        text
    } else {
        crate::exclusions::standalone(path)?;
        None
    };
    match apply {
        None => {
            if let Some(addr) = &address {
                let n = cases::check_candidate(addr, &change.source)?;
                if n != 0 {
                    change.report.push_str(&format!(" cases={n}"));
                }
            }
            println!("{}", change.report);
        }
        Some(rev) => {
            let mut cases_passed = 0;
            if rev != change.revision || read()? != source {
                return Err(CliError::Diagnostic("E_STALE".into()));
            }
            if let Some(query) = query {
                let fresh = crate::project_memory::resolve(query)?;
                if fresh.path != path || fresh.name != name || fresh.source() != source {
                    return Err(CliError::Diagnostic("E_STALE".into()));
                }
                let m = fresh.module()?;
                if crate::exclusions::load(&crate::project_memory::root()?)? != manifest {
                    return Err(CliError::Diagnostic("E_STALE".into()));
                }
                let revision = if let Some(rules) = &manifest {
                    let mut candidate = m
                        .reviewed_delta(name, key, new, policy, &callers)
                        .map_err(|e| CliError::Diagnostic(e.message))?;
                    context::never::guard_delta(&fresh.sources, &fresh.key, rules, &mut candidate)
                        .map_err(CliError::Diagnostic)?;
                    candidate.revision
                } else if callers.is_empty() {
                    m.revision()
                } else {
                    m.reviewed_delta(name, key, new, policy, &callers)
                        .map_err(|e| CliError::Diagnostic(e.message))?
                        .revision
                };
                if revision != rev {
                    return Err(CliError::Diagnostic("E_STALE".into()));
                }
                cases_passed = cases::check_candidate(&fresh, &change.source)?;
            }
            if query.is_none() {
                crate::exclusions::standalone(path)?;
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
            if callers.is_empty() {
                if cases_passed != 0 {
                    change.report.push_str(&format!(" cases={cases_passed}"));
                }
                println!("applied {}", change.report);
            } else {
                // A caller write requires the exact preview. Avoid transmitting it again.
                let suffix = if verified == 0 {
                    String::new()
                } else {
                    format!(" never={verified}")
                };
                println!(
                    "applied {rev} callers=proved:{} cases={cases_passed}{suffix}",
                    callers.len()
                );
            }
        }
    }
    Ok(())
}

/// A draft is intentionally incomplete, so do not resolve it as a checked
/// function before the language layer fills its single return hole.
pub fn choices(args: &[String], fill: bool) -> Result<()> {
    use std::io::Read;
    let usage = || {
        CliError::InvalidArgs(
            "choices FILE.ahs|-|@id:ID [--infer|--range] [--table ROWS] [--case INPUTS=>BOOL] [--schema] [--bytes N] | fill @id:ID [--infer|--range] [--table ROWS] [--case INPUTS=>BOOL] [--apply REV]".into(),
        )
    };
    let mut args = args.iter().map(String::as_str);
    let target = args.next().ok_or_else(usage)?;
    let mut cases = Vec::new();
    let mut schema = false;
    use context::DraftMode;
    let mut mode = DraftMode::Helpers;
    let mut from = None;
    let mut apply = None;
    let mut table = None;
    let mut limit = None;
    while let Some(flag) = args.next() {
        match flag {
            "--case" => cases.push(args.next().ok_or_else(usage)?),
            "--schema" if !schema && !fill => schema = true,
            "--from" if fill && from.is_none() => {
                from = Some(
                    args.next()
                        .and_then(|s| s.strip_prefix("@id:"))
                        .ok_or_else(usage)?,
                );
            }
            "--infer" if mode == DraftMode::Helpers => mode = DraftMode::Infer,
            "--range" if mode == DraftMode::Helpers => mode = DraftMode::Range,
            "--apply" if fill && apply.is_none() => apply = Some(args.next().ok_or_else(usage)?),
            "--table" if table.is_none() => {
                table = Some(
                    context::case_table(args.next().ok_or_else(usage)?)
                        .map_err(CliError::Diagnostic)?,
                );
            }
            "--bytes" if limit.is_none() => {
                let n = args
                    .next()
                    .and_then(|v| v.parse::<usize>().ok())
                    .filter(|n| (1..=65536).contains(n))
                    .ok_or_else(usage)?;
                limit = Some(n);
            }
            _ => return Err(usage()),
        }
    }
    if let Some(rows) = &table {
        cases.extend(rows.iter().map(String::as_str));
    }
    if fill {
        let id = target.strip_prefix("@id:").ok_or_else(usage)?;
        if from.is_some() && !cases.is_empty() {
            return Err(usage());
        }
        return fill_draft(id, &cases, mode, from, apply, limit.unwrap_or(1024));
    }
    let text = if let Some(id) = target.strip_prefix("@id:") {
        context::project_draft(
            crate::project_memory::draft_sources()?,
            id,
            &cases,
            schema,
            mode,
        )
    } else {
        let input: Box<dyn Read> = if target == "-" {
            Box::new(std::io::stdin())
        } else if target.ends_with(".ahs") {
            Box::new(std::fs::File::open(target)?)
        } else {
            return Err(usage());
        };
        let mut source = String::new();
        const MAX: u64 = 4 << 20;
        input.take(MAX + 1).read_to_string(&mut source)?;
        if source.len() as u64 > MAX {
            return Err(CliError::Diagnostic("E_LIMIT draft".into()));
        }
        context::draft(&source, &cases, schema, mode)
    }
    .map_err(CliError::Diagnostic)?;
    let need = text.len() + 1;
    if need > limit.unwrap_or(1024) {
        return Err(CliError::Diagnostic(format!("E_BUDGET need={need}")));
    }
    println!("{text}");
    Ok(())
}

fn fill_draft(
    id: &str,
    tests: &[&str],
    mode: context::DraftMode,
    from: Option<&str>,
    apply: Option<&str>,
    budget: usize,
) -> Result<()> {
    use crate::project_memory::{draft_sources, root};
    let root = root()?;
    let manifest = crate::exclusions::load(&root)?;
    let mut files = draft_sources()?;
    let plan = match from {
        Some(other) => context::transfer(&files, id, other, mode, manifest.as_deref()),
        None => context::plan_fill(&files, id, tests, mode, manifest.as_deref()),
    }
    .map_err(CliError::Diagnostic)?;
    let path = root.join(&plan.path);
    if manifest.is_none() {
        crate::exclusions::standalone(&path)?;
    }
    let old = files
        .insert(plan.path.clone(), plan.source)
        .expect("planned file");
    let n = cases::check_files(&files)?;
    let mut message = plan.report;
    if n > 0 {
        message.push_str(&format!(" cases={n}"));
    }
    if let Some(rev) = apply {
        if rev != plan.revision {
            return Err(CliError::Diagnostic("E_STALE".into()));
        }
        message = format!("applied {rev}");
    }
    if message.len() + 1 > budget {
        return Err(CliError::Diagnostic(format!(
            "E_BUDGET need={}",
            message.len() + 1
        )));
    }
    if apply.is_some() {
        let source = files.insert(plan.path, old).expect("planned file");
        if files != draft_sources()? || manifest != crate::exclusions::load(&root)? {
            return Err(CliError::Diagnostic("E_STALE".into()));
        }
        if way_back::active() || std::env::var("AHSARE_UNDO").is_ok_and(|s| s == "0") {
            return Err(CliError::Diagnostic(
                "E_UNDO run fill directly with undo enabled".into(),
            ));
        }
        way_back::need_home()?;
        way_back::begin("fill");
        let result = disk::write(&path, source.as_bytes());
        if let Some(note) = way_back::finish(result.is_err()) {
            eprintln!("{note}");
        }
        result.map_err(|e| CliError::Diagnostic(format!("E_WRITE {e}")))?;
    }
    println!("{message}");
    Ok(())
}
