//! Read-only plan for an ID-addressed draft. The CLI must re-plan on
//! fresh input and check local regression cases before writing.
use super::{hole, id_location, project_draft, DraftMode, Sources};
use crate::context::never;

pub struct Fill {
    pub path: String,
    pub source: String,
    pub revision: String,
    pub report: String,
}

pub fn plan_fill(
    files: &Sources,
    id: &str,
    cases: &[&str],
    mode: DraftMode,
    policy: Option<&str>,
) -> Result<Fill, String> {
    let (path, _) = id_location(files, id)?;
    let result = project_draft(files.clone(), id, cases, true, mode)?;
    let schema: serde_json::Value = serde_json::from_str(&result).map_err(|_| "E_UNPROVEN")?;
    let list = schema["enum"].as_array().ok_or("E_UNPROVEN")?;
    let [item] = list.as_slice() else {
        return Err("E_AMBIGUOUS choose with more examples".into());
    };
    let expr = item.as_str().ok_or("E_UNPROVEN")?;
    let mut source = files[path].clone();
    let (index, pos) = hole(&source)?;
    source.replace_range(pos..pos + 1, expr);
    let operation = serde_json::json!(["fill", id, mode, cases, expr]).to_string();
    let revision = never::stamp(files, policy.unwrap_or_default(), &operation);
    let mut report = format!("{revision} L{} {expr}", index + 1);
    if let Some(text) = policy {
        let mut updated = files.clone();
        updated.insert(path.clone(), source.clone());
        let n = never::inspect(&updated, Some(text), "check", None, None)?.rules;
        report.push_str(&format!(" never={n}"));
    }
    Ok(Fill {
        path: path.clone(),
        source,
        revision,
        report,
    })
}

fn decision(files: &Sources, id: &str) -> Result<crate::ast::FnDecl, String> {
    let (path, name) = crate::context::resolve_id(files, id)?;
    let module = super::ProjectModule::load(&path, files, &mut (32 << 20))?;
    module.expanded(&name, None)
}

/// Compare the complete supported input partition, independently of examples.
pub fn compare(files: &Sources, before: &str, after: &str, policy: &str) -> Result<String, String> {
    if before == after {
        return Err("E_ID distinct functions required".into());
    }
    super::preserve::prove(&decision(files, before)?, &decision(files, after)?, policy)
        .map_err(|e| e.message)
}

/// Synthesize from an existing decision using local observations. The final
/// proof is mandatory: observations can omit dependencies and behaviors.
pub fn transfer(
    files: &Sources,
    id: &str,
    from: &str,
    mode: DraftMode,
    policy: Option<&str>,
) -> Result<Fill, String> {
    if id == from {
        return Err("E_ID distinct functions required".into());
    }
    let (path, line) = id_location(files, id)?;
    let mut stub = files.clone();
    let (_, pos) = hole(&stub[path])?;
    stub.get_mut(path)
        .ok_or("E_NAME")?
        .replace_range(pos..pos + 1, "false");
    let (entry, name) = crate::context::resolve_id(&stub, from)?;
    let module = super::ProjectModule::load(&entry, &stub, &mut (32 << 20))?;
    module.expanded(&name, None)?;
    if module.expanded(&name, Some((path, line))).is_ok() {
        return Err("E_CALLER reference depends on draft".into());
    }
    let observations = never::inspect(&stub, None, "table", Some(from), None)?;
    let tests = super::case_table(&observations.rows[0])?;
    let rows = tests.iter().map(String::as_str).collect::<Vec<_>>();
    let mode = if mode == DraftMode::Helpers {
        DraftMode::Infer
    } else {
        mode
    };
    let mut plan = plan_fill(files, id, &rows, mode, policy)?;
    stub.insert(path.clone(), plan.source.clone());
    compare(&stub, from, id, "same")?;
    let op = serde_json::json!(["transfer", from, plan.revision]).to_string();
    let revision = never::stamp(files, policy.unwrap_or_default(), &op);
    plan.report.replace_range(..plan.revision.len(), &revision);
    plan.revision = revision;
    plan.report.push_str(&format!(" same=@id:{from}"));
    Ok(plan)
}
