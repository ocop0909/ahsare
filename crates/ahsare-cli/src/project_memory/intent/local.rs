//! Deterministic local requests share the same strict proof, authorization,
//! writer lock and undo transaction as an explicit change request.
use super::super::{project_key, workflow};
use super::{
    change, draft_sources, err, intent, json, never, root, valid_id, BTreeSet, CliError, Project,
    Result, Value,
};

mod bounds;
mod edits;
mod say;

fn execute(args: &[String]) -> Result<Value> {
    let words = args.iter().map(String::as_str).collect::<Vec<_>>();
    let (words, apply) = match words.as_slice() {
        [rest @ .., "--apply", rev] => (rest, Some(*rev)),
        all => (all, None),
    };
    if words.is_empty()
        || words.len() > 68
        || words.iter().any(|w| w.starts_with("--"))
        || words.iter().map(|w| w.len() + 1).sum::<usize>() > intent::MAX_BYTES
    {
        return Err(err("E_ARGS local ACTION TARGET ... [--apply REV]"));
    }
    let dir = root()?;
    let _writer = apply.map(|_| workflow::lock()).transpose()?;
    let p = Project {
        files: draft_sources()?,
        policy: crate::exclusions::load(&dir)?,
        strict: true,
    };
    if matches!(
        words[0],
        "show" | "test" | "count" | "nearest" | "edges" | "overlap" | "gap" | "implies"
    ) {
        if apply.is_some() {
            return Err(err("E_READ_ONLY"));
        }
        return bounds::read(&p, words);
    }
    let mut batch = edits::Batch::default();
    let mut glossary = String::new();
    match words {
        ["batch", rows @ ..] if (1..=32).contains(&rows.len()) => {
            for row in rows {
                batch.add(&p, &row.split_whitespace().collect::<Vec<_>>())?;
            }
        }
        ["say", requests @ ..] if (1..=16).contains(&requests.len()) => {
            let decoded = say::translate(&p, requests)?;
            if let Some(question) = decoded.question {
                if apply.is_some() {
                    return Err(err("E_STALE clarification required"));
                }
                return Ok(json!({"status":"ask","question":question}));
            }
            glossary = decoded.glossary;
            for step in decoded.steps {
                let value = step.new.to_string();
                batch.add(&p, &["set", &step.target, &value])?;
            }
        }
        ["batch" | "say", ..] => return Err(err("E_LIMIT local rows")),
        _ => batch.add(&p, words)?,
    }
    let payload = json!([
        "local/v1",
        project_key(&dir),
        words,
        glossary,
        batch.statements
    ])
    .to_string();
    let revision = never::stamp(&p.files, p.policy.as_deref().unwrap_or_default(), &payload);
    if apply.is_some_and(|s| s != revision) {
        return Err(err("E_STALE local"));
    }
    if batch.changes.is_empty() {
        return batch.unchanged();
    }
    let (plan, _) = p.check(&batch.statements.join("\n"))?;
    if plan.edits.len() != batch.changes.len() || plan.proofs < plan.edits.len() {
        return Err(err("E_UNPROVEN local"));
    }
    let mut result = json!({"status":"ready","revision":revision,"changes":batch.changes,
        "skipped":batch.skipped,"proofs":plan.proofs,"assertions":batch.assertions,"files":plan.writes.len()});
    if apply.is_some() {
        workflow::authorize(&p.files, &plan)?;
        change::write(&dir, &p.files, &plan.writes, &p.policy)?;
        result["status"] = json!("applied");
    }
    Ok(result)
}

pub(crate) fn command(args: &[String]) -> Result<()> {
    let mut out = execute(args)?;
    out["model_calls"] = json!(0);
    println!("{out}");
    Ok(())
}
