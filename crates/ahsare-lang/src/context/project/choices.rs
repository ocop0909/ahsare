//! Enumerate expressions for a single draft return. Reparse and check the
//! original spelling of every completion, including module alias resolution.
mod band;
mod fill;
mod infer;
pub use fill::{compare, plan_fill, transfer, Fill};

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum DraftMode {
    Helpers,
    Infer,
    Range,
}

use super::{id_location, preserve, ProjectModule, Sources, Witness};
use crate::ast::{Expr, FnDecl, Stmt, TypeAnn};
use crate::desugar;
use preserve::Input;
use std::collections::{BTreeMap, BTreeSet};

const HOLE: &str = "E_HOLE expected one return ?";
const LIMIT: &str = "E_LIMIT choices";
const CASE: &str = "E_CASE expected complete inputs=>true|false";

/// Standalone draft. Imports cannot resolve outside this input.
pub fn choices(source: &str, cases: &[&str], schema: bool) -> Result<String, String> {
    draft(source, cases, schema, DraftMode::Helpers)
}

/// Synthesize a rule from examples without relying on existing helpers.
pub fn infer_rule(source: &str, cases: &[&str], schema: bool) -> Result<String, String> {
    draft(source, cases, schema, DraftMode::Infer)
}

pub fn draft(
    source: &str,
    cases: &[&str],
    schema: bool,
    mode: DraftMode,
) -> Result<String, String> {
    solve(
        Sources::from([("draft.ahs".into(), source.into())]),
        "draft.ahs",
        None,
        cases,
        schema,
        mode,
    )
}

/// Resolve the marker before checking the draft, which still contains a hole.
pub fn project_choices(
    files: Sources,
    id: &str,
    cases: &[&str],
    schema: bool,
) -> Result<String, String> {
    project_draft(files, id, cases, schema, DraftMode::Helpers)
}

/// Infer a rule at a marked hole in the current project.
pub fn project_infer_rule(
    files: Sources,
    id: &str,
    cases: &[&str],
    schema: bool,
) -> Result<String, String> {
    project_draft(files, id, cases, schema, DraftMode::Infer)
}

pub fn project_draft(
    files: Sources,
    id: &str,
    cases: &[&str],
    schema: bool,
    mode: DraftMode,
) -> Result<String, String> {
    let (path, line) = id_location(&files, id)?;
    let path = path.clone();
    solve(files, &path, Some(line), cases, schema, mode)
}

/// Expand one compact header and typed rows into the same named cases as
/// --case. Parsing names against the draft later also checks types and coverage.
pub fn case_table(text: &str) -> Result<Vec<String>, String> {
    const BAD: &str = "E_CASE expected names;values=>bool";
    if text.len() > 65536 {
        return Err(LIMIT.into());
    }
    let mut parts = text.split(';');
    let header = parts.next().ok_or(BAD)?;
    let names: Vec<_> = header.split(',').collect();
    if names.len() > 32
        || names
            .iter()
            .any(|name| name.is_empty() || name.contains('='))
        || names.iter().collect::<BTreeSet<_>>().len() != names.len()
    {
        return Err(BAD.into());
    }
    let mut rows = Vec::new();
    for row in parts {
        if rows.len() == 32 {
            return Err(LIMIT.into());
        }
        let (values, result) = row.split_once("=>").ok_or(BAD)?;
        let values: Vec<_> = values.split(',').collect();
        if values.len() != names.len() || !matches!(result, "true" | "false") {
            return Err(BAD.into());
        }
        let named = names
            .iter()
            .zip(values)
            .map(|(key, value)| format!("{key}={value}"))
            .collect::<Vec<_>>()
            .join(",");
        rows.push(format!("{named}=>{result}"));
    }
    if rows.is_empty() {
        return Err(BAD.into());
    }
    Ok(rows)
}

pub(super) fn examples(f: &FnDecl, cases: &[&str]) -> Result<Vec<Witness>, String> {
    if cases.len() > 32 {
        return Err(LIMIT.into());
    }
    let mut out: Vec<Witness> = Vec::new();
    for spec in cases {
        let (args, expected) = spec.split_once("=>").ok_or(CASE)?;
        let expected = expected.parse::<bool>().map_err(|_| CASE)?;
        let mut inputs = BTreeMap::new();
        if !args.is_empty() {
            for pair in args.split(',') {
                let (key, value) = pair.split_once('=').ok_or(CASE)?;
                let param = f.params.iter().find(|p| p.name == key).ok_or(CASE)?;
                let value = match param.ty {
                    Some(TypeAnn::Bool) => Input::Bool(value.parse().map_err(|_| CASE)?),
                    Some(TypeAnn::Int64) => Input::Int(value.parse().map_err(|_| CASE)?),
                    _ => return Err(CASE.into()),
                };
                if inputs.insert(key.to_owned(), value).is_some() {
                    return Err(CASE.into());
                }
            }
        }
        if inputs.len() != f.params.len() {
            return Err(CASE.into());
        }
        if out
            .iter()
            .any(|w| w.inputs == inputs && w.expected != expected)
        {
            return Err("E_CASE conflicting answers".into());
        }
        out.push(Witness { inputs, expected });
    }
    Ok(out)
}

// Deterministic, bounded search. Only forward typed parameters. When no
// Boolean input exists, a Boolean argument can specialize a helper.
fn templates(m: &ProjectModule<'_>, at: usize) -> Result<BTreeSet<String>, String> {
    let f = &m.program.functions[at];
    let mut names = BTreeSet::new();
    for p in &f.params {
        if p.ty == Some(TypeAnn::Bool) {
            names.insert(p.name.clone());
        }
    }
    let mut fuel: usize = 4096;
    for (i, g) in m.program.functions.iter().enumerate() {
        if i == at
            || g.return_type != Some(TypeAnn::Bool)
            || g.params.len() > 8
            || desugar::hidden_fn(&g.name)
            || desugar::generated_fn(&g.name)
        {
            continue;
        }
        let name = m.bundle.demangle(&g.name);
        if name.starts_with("__") {
            continue;
        }
        let mut args = vec![Vec::<&str>::new()];
        for p in &g.params {
            let mut matching: Vec<_> = f
                .params
                .iter()
                .filter(|a| a.ty == p.ty)
                .map(|a| a.name.as_str())
                .collect();
            if p.ty == Some(TypeAnn::Bool) && matching.is_empty() {
                matching.extend(["false", "true"]);
            }
            let mut next = Vec::new();
            for prefix in args {
                for arg in &matching {
                    fuel = fuel.checked_sub(1).ok_or(LIMIT)?;
                    if !matches!(*arg, "true" | "false") && prefix.contains(arg) {
                        continue;
                    }
                    let mut row = prefix.clone();
                    row.push(*arg);
                    next.push(row);
                }
            }
            args = next;
            if args.is_empty() {
                break;
            }
        }
        for row in args {
            names.insert(format!("{name}({})", row.join(",")));
            if names.len() > 64 {
                return Err(LIMIT.into());
            }
        }
    }
    Ok(names)
}

fn hole(draft: &str) -> Result<(usize, usize), String> {
    let mut holes = draft
        .split_inclusive('\n')
        .scan(0usize, |offset, line| {
            let start = *offset;
            *offset += line.len();
            Some((start, line))
        })
        .enumerate()
        .filter(|(_, (_, line))| line.trim() == "return ?");
    let (index, (start, line)) = holes.next().ok_or(HOLE)?;
    if holes.next().is_some() {
        return Err(HOLE.into());
    }
    let pos = start + line.find('?').ok_or(HOLE)?;
    Ok((index, pos))
}

fn solve(
    mut files: Sources,
    path: &str,
    target: Option<usize>,
    cases: &[&str],
    schema: bool,
    mode: DraftMode,
) -> Result<String, String> {
    let draft = files.remove(path).ok_or(HOLE)?;
    let (index, pos) = hole(&draft)?;
    let fill = |text: &str| format!("{}{}{}", &draft[..pos], text, &draft[pos + 1..]);
    files.insert(path.into(), fill("false"));
    let mut remaining = 32 << 20;
    let base = ProjectModule::load(path, &files, &mut remaining)?;
    let at = base.program.functions.iter().position(|f| {
        matches!(f.body.as_slice(), [Stmt::Return { value: Some(Expr::BoolLit(false, _)), line }]
            if base.bundle.locate(*line) == (path, index + 1))
            && !desugar::generated_fn(&f.name) && !desugar::hidden_fn(&f.name)
            && target.is_none_or(|n| base.bundle.locate(f.line) == (path, n))
    }).ok_or(HOLE)?;
    let f = &base.program.functions[at];
    let name = f.name.clone();
    let stub = preserve::expand(&base.program, at, None)?;
    preserve::prove(&stub, &stub, "same").map_err(|e| e.message)?;
    let tests = examples(f, cases)?;
    let infer = mode != DraftMode::Helpers;
    let options = match mode {
        DraftMode::Helpers => templates(&base, at)?,
        DraftMode::Infer => infer::candidates(f, &tests)?,
        DraftMode::Range => band::candidates(f, &tests)?,
    };
    let proposed = options.len();
    let mut answers = Vec::new();
    let mut first: Option<FnDecl> = None;
    let mut ask = None;
    for text in options {
        files.insert(path.into(), fill(&text));
        let m = match ProjectModule::load(path, &files, &mut remaining) {
            Ok(m) => m,
            Err(e) if e.starts_with("E_LIMIT") || remaining == 0 => return Err(LIMIT.into()),
            Err(_) => continue,
        };
        let Ok(at) = m.own(&name) else { continue };
        let Ok(candidate) = preserve::expand(&m.program, at, None) else {
            continue;
        };
        if preserve::prove(&candidate, &candidate, "same").is_err()
            || tests
                .iter()
                .any(|t| preserve::replay(&candidate, t).is_err())
        {
            continue;
        }
        if let Some(old) = &first {
            if ask.is_none() && (!schema || infer) {
                if let Err(failure) = preserve::prove(old, &candidate, "same") {
                    if let Some(w) = failure.witness {
                        let args = w
                            .inputs
                            .iter()
                            .map(|(key, value)| format!("{key}={}", serde_json::json!(value)))
                            .collect::<Vec<_>>()
                            .join(",");
                        ask = Some(if infer {
                            format!("ask {args}")
                        } else {
                            format!(
                                "ask {args} 1={} {}={}",
                                w.expected,
                                answers.len() + 1,
                                !w.expected
                            )
                        });
                    } else {
                        return Err(failure.message);
                    }
                }
            }
        } else {
            first = Some(candidate);
        }
        answers.push(text);
    }
    if infer {
        // A failed check must never turn two hypotheses into a unique rule.
        if answers.len() != proposed || (proposed > 1 && ask.is_none()) {
            return Err("E_UNPROVEN inferred rule".into());
        }
        if let Some(question) = ask {
            // Inference returns a question instead of an arbitrary rule. In
            // schema mode a question cannot be consumed as a valid enum.
            return if schema {
                Err(format!("E_AMBIGUOUS {question}"))
            } else {
                Ok(question)
            };
        }
    }
    if answers.is_empty() {
        return Err("E_NO_CHOICE".into());
    }
    if schema {
        return Ok(serde_json::json!({"type":"string","enum":answers}).to_string());
    }
    if let Some(question) = ask {
        answers.push(question);
    }
    Ok(answers.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHOP: &str = "fn high(n: Int) -> Bool:\n    return n >= 500\nfn low(n: Int) -> Bool:\n    return n >= 300\nfn ship(total: Int) -> Bool:\n    return ?\n";

    #[test]
    fn distinguishing_input_and_exact_enum() {
        assert_eq!(
            choices(SHOP, &[], false).unwrap(),
            "high(total)\nlow(total)\nask total=300 1=false 2=true"
        );
        assert_eq!(
            choices(SHOP, &["total=300=>true"], false).unwrap(),
            "low(total)"
        );
        let schema = choices(SHOP, &["total=300=>false"], true).unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&schema).unwrap(),
            serde_json::json!({"type":"string","enum":["high(total)"]})
        );
        assert_eq!(
            choices(SHOP, &["total=10=>true"], true).unwrap_err(),
            "E_NO_CHOICE"
        );
        for bad in [
            "missing=1=>true",
            "total=false=>false",
            "total=1,total=1=>true",
        ] {
            assert!(choices(SHOP, &[bad], false)
                .unwrap_err()
                .starts_with("E_CASE"));
        }
    }

    #[test]
    fn alias_and_typed_binding_avoid_invisible_functions_recursion_and_effects() {
        let files = Sources::from([
            ("rules.ahs".into(), "fn free(premium: Bool, n: Int) -> Bool:\n    return premium and n >= 300\n".into()),
            ("main.ahs".into(), "import \"rules\" as r\nfn noise(n: Int) -> Bool:\n    print(n)\n    return true\nfn cycle(n: Int) -> Bool:\n    return ship(n)\nfn wrong(s: Str) -> Bool:\n    return false\n# @id P\nfn ship(total: Int) -> Bool:\n    return ?\n".into()),
        ]);
        assert_eq!(
            project_choices(files, "P", &["total=300=>true"], false).unwrap(),
            "r.free(true,total)"
        );
        for draft in [
            "fn ship(x: Bool) -> Bool:\n    return x\n",
            "fn ship(x: Bool) -> Bool:\n    return ?\n    return ?\n",
        ] {
            assert!(choices(draft, &[], false)
                .unwrap_err()
                .starts_with("E_HOLE"));
        }
    }

    #[test]
    fn reordered_arguments_example_conflicts_and_search_limits() {
        let src = "fn active(amount: Int, premium: Bool) -> Bool:\n    return premium and amount >= 300\nfn ship(member: Bool, total: Int) -> Bool:\n    return ?\n";
        // With one example the Boolean parameter itself is also plausible.
        let yes = "total=300,member=true=>true";
        let no = "member=true,total=299=>false";
        assert_eq!(
            choices(src, &[yes, no], false).unwrap(),
            "active(total,member)"
        );
        let conflict = "member=true,total=300=>false";
        assert_eq!(
            choices(src, &[yes, conflict], false).unwrap_err(),
            "E_CASE conflicting answers"
        );
        assert_eq!(choices(src, &[yes; 33], false).unwrap_err(), LIMIT);

        let many = (0..65)
            .map(|i| format!("fn test{i}(n: Int) -> Bool:\n    return n >= {i}\n"))
            .collect::<String>()
            + "fn ship(total: Int) -> Bool:\n    return ?\n";
        assert_eq!(choices(&many, &[], true).unwrap_err(), LIMIT);
    }

    #[test]
    fn id_must_own_the_hole_and_equivalent_answers_need_no_question() {
        let src = "# @id OTHER\nfn first(n: Int) -> Bool:\n    return n > 299\nfn second(n: Int) -> Bool:\n    return n >= 300\n# @id SHIP\nfn ship(t: Int) -> Bool:\n    return ?\n";
        let files = Sources::from([("app.ahs".into(), src.into())]);
        assert_eq!(
            project_choices(files.clone(), "OTHER", &[], false).unwrap_err(),
            HOLE
        );
        assert_eq!(
            project_choices(files, "SHIP", &[], false).unwrap(),
            "first(t)\nsecond(t)"
        );
        assert_eq!(
            choices(&src.replace('\n', "\r\n"), &[], false).unwrap(),
            "first(t)\nsecond(t)"
        );
    }
}
