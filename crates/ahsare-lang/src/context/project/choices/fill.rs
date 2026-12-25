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

pub fn plan_fill(files: &Sources, id: &str, cases: &[&str], mode: DraftMode, policy: Option<&str>) -> Result<Fill,String> {
    let (path,_) = id_location(files,id)?;
    let result = project_draft(files.clone(), id, cases, true, mode)?;
    let schema: serde_json::Value = serde_json::from_str(&result).map_err(|_| "E_UNPROVEN")?;
    let list = schema["enum"].as_array().ok_or("E_UNPROVEN")?;
    let [item] = list.as_slice() else { return Err("E_AMBIGUOUS choose with more examples".into()) };
    let expr = item.as_str().ok_or("E_UNPROVEN")?;
    let mut source = files[path].clone();
    let (index, pos) = hole(&source)?;
    source.replace_range(pos..pos+1, expr);
    let operation = serde_json::json!(["fill",id,mode,cases,expr]).to_string();
    let revision = never::stamp(files,policy.unwrap_or_default(),&operation);
    let mut report = format!("{revision} L{} {expr}",index+1);
    if let Some(text) = policy {
        let mut updated = files.clone();
        updated.insert(path.clone(),source.clone());
        let n = never::inspect(&updated,Some(text),"check",None,None)?.rules;
        report.push_str(&format!(" never={n}"));
    }
    Ok(Fill { path:path.clone(), source,revision,report })
}
