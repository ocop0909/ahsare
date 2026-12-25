//! Compile exact return transitions against a read-only project snapshot.
//! No request text is spliced into the source.
mod goal;
mod inspect;
use super::{choices, preserve, resolve_id, Node, ProjectModule, Reverse, Sources};
use crate::ast::{FnDecl, Stmt, TypeAnn};
use crate::context::{never, Decision};
pub use goal::origin;
pub use inspect::{
    cutoff, description, from_contract, pure, risk, shadow, threshold_info, Threshold,
};
use preserve::regions;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_BYTES: usize = 16384;
const LIMIT: &str = "E_LIMIT change";

#[derive(Serialize)]
pub struct Edit {
    pub id: String,
    pub path: String,
    pub line: usize,
    pub kind: &'static str,
    pub old: String,
    pub new: String,
}

#[derive(Default, Serialize)]
pub struct Plan {
    pub revision: String,
    pub strict: bool,
    pub proofs: usize,
    pub examples: usize,
    pub rules: usize,
    pub edits: Vec<Edit>,
    #[serde(skip)]
    pub writes: Sources,
}

impl Plan {
    pub fn render(&self, diff: bool, json: bool, cases: Option<usize>) -> String {
        if json {
            let mut value = serde_json::json!(self);
            value["cases"] = serde_json::json!(cases);
            value["files"] = self.writes.len().into();
            if !diff {
                for edit in value["edits"].as_array_mut().unwrap() {
                    let fields = edit.as_object_mut().unwrap();
                    fields.remove("old");
                    fields.remove("new");
                }
            }
            return value.to_string();
        }
        let mut out = format!(
            "{} change={} files={} proved={} examples={} never={} strict={}",
            self.revision,
            self.edits.len(),
            self.writes.len(),
            self.proofs,
            self.examples,
            self.rules,
            self.strict
        );
        if let Some(n) = cases {
            out.push_str(&format!(" cases={n}"));
        }
        if diff {
            for e in &self.edits {
                out.push_str(&format!(
                    "\n@id:{} {}:{} {}\n-{}\n+{}",
                    e.id, e.path, e.line, e.kind, e.old, e.new
                ));
            }
        }
        out
    }
}

struct Goal {
    policy: String,
    predicate: String,
    result: String,
    thresholds: BTreeMap<String, BTreeSet<i64>>,
}

fn goal(f: &FnDecl, spec: &str) -> Result<Goal, String> {
    let (region, result) = spec.split_once("=>").ok_or("E_REGION")?;
    let result = regions::literal(f, result)?;
    let mut policy = Vec::new();
    let mut terms = Vec::new();
    let mut thresholds = BTreeMap::new();
    for (name, flag, lo, hi) in never::region(f, region)? {
        if flag {
            policy.push(format!("{name}={}", lo != 0));
            terms.push(if lo == 0 { format!("not {name}") } else { name });
        } else {
            policy.push(format!("{name}={lo}..{hi}"));
            let options = [lo, hi, lo.saturating_sub(1), hi.saturating_add(1)];
            thresholds.insert(
                name.clone(),
                options.into_iter().filter(|x| *x >= 0).collect(),
            );
            if lo == hi && lo != i64::MIN {
                terms.push(format!("{name} == {lo}"));
            } else {
                if lo != i64::MIN {
                    terms.push(format!("{name} >= {lo}"));
                }
                if hi == i64::MIN {
                    terms.push(format!("{name} < {}", hi + 1));
                } else if hi != i64::MAX {
                    terms.push(format!("{name} <= {hi}"));
                }
            }
        }
    }
    Ok(Goal {
        policy: format!("{}=>{result}", policy.join(",")),
        predicate: if terms.is_empty() {
            "true".into()
        } else {
            terms.join(" and ")
        },
        result,
        thresholds,
    })
}

fn propose(
    module: &ProjectModule<'_>,
    name: &str,
    id: &str,
    goals: &[Goal],
    remaining: &mut usize,
) -> Result<Edit, String> {
    let at = module.own(name)?;
    let path = module.bundle.entry();
    let source = &module.files[path];
    let [Stmt::Return { line, .. }] = module.program.functions[at].body.as_slice() else {
        return Err("E_RETURN".into());
    };
    let (owner, line) = module.bundle.locate(*line);
    if owner != path || line == 0 {
        return Err("E_RETURN".into());
    }
    let old = source.lines().nth(line - 1).ok_or("E_RETURN")?;
    let edit = |kind, new| Edit {
        id: id.into(),
        path: path.into(),
        line,
        kind,
        old: old.into(),
        new,
    };
    // Prefer a single literal replacement when the existing delta checker can
    // prove the complete region, including the complement.
    if let ([goal], Some(d)) = (goals, Decision::read(&module.program, at)) {
        if let Some(options) = goal.thresholds.get(&d.field) {
            for &n in options {
                *remaining = remaining
                    .checked_sub(module.bundle.source.len())
                    .ok_or(LIMIT)?;
                if let Ok(delta) =
                    module.delta_with_policy(name, &d.comparison, n, Some(&goal.policy))
                {
                    if let Some(new) = delta.source.lines().nth(line - 1) {
                        if new != old {
                            return Ok(edit("threshold", new.to_owned()));
                        }
                    }
                }
            }
        }
    }
    let code = old.split('#').next().unwrap_or("").trim_end();
    let expr = code
        .trim_start()
        .strip_prefix("return ")
        .ok_or("E_RETURN")?
        .trim_start();
    if expr.is_empty() {
        return Err("E_RETURN".into());
    }
    let prefix = &code[..code.len() - expr.len()];
    let suffix = &old[code.len()..];
    if goals.is_empty() {
        let compact = regions::simplify(&module.expanded(name, None)?)?;
        if compact.len() >= expr.len() {
            return Err("E_UNCHANGED".into());
        }
        return Ok(edit("simplify", format!("{prefix}{compact}{suffix}")));
    }
    let mut expression = expr.to_owned();
    for goal in goals {
        let term = &goal.predicate;
        expression = match goal.result.as_str() {
            "true" => format!("({expression}) or ({term})"),
            "false" => format!("({expression}) and not ({term})"),
            value => format!("{value} if ({term}) else ({expression})"),
        };
    }
    let kind = if goals.len() > 1 {
        "regions"
    } else if module.program.functions[at].return_type == Some(TypeAnn::Bool) {
        "guard"
    } else {
        "value"
    };
    Ok(edit(kind, format!("{prefix}{expression}{suffix}")))
}

fn replace(source: &mut String, edit: &Edit) -> Result<(), String> {
    let start: usize = source
        .split_inclusive('\n')
        .take(edit.line - 1)
        .map(str::len)
        .sum();
    if source[start..].lines().next() != Some(&edit.old) {
        return Err("E_OVERLAP".into());
    }
    source.replace_range(start..start + edit.old.len(), &edit.new);
    Ok(())
}

fn callers(
    files: &Sources,
    changed: &BTreeSet<Node>,
    remaining: &mut usize,
) -> Result<BTreeSet<Node>, String> {
    let mut reverse = Reverse::new();
    for file in files.keys() {
        let graph = ProjectModule::load(file, files, remaining)
            .map_err(|e| format!("{e} file={file}"))?
            .graph();
        for (name, calls) in graph.calls {
            for target in calls {
                reverse
                    .entry(target)
                    .or_default()
                    .insert((file.clone(), name.clone()));
            }
        }
    }
    let mut seen = changed.clone();
    let mut todo: Vec<_> = changed.iter().cloned().collect();
    while let Some(node) = todo.pop() {
        for parent in reverse.get(&node).into_iter().flatten() {
            if seen.insert(parent.clone()) {
                if seen.len() > 128 {
                    return Err(LIMIT.into());
                }
                todo.push(parent.clone());
            }
        }
    }
    Ok(seen)
}

fn decision(module: &ProjectModule<'_>, name: &str) -> Result<FnDecl, String> {
    let f = &module.program.functions[module.own(name)?];
    if matches!(f.return_type, Some(TypeAnn::Int64 | TypeAnn::Str)) {
        if module.program.contracts.iter().any(|c| c.fn_name == name) {
            return Err("E_UNPROVEN contracts".into());
        }
        regions::verify(f, f, "same")?;
        Ok(f.clone())
    } else {
        module.expanded(name, None)
    }
}

pub fn revision(files: &Sources, policy: Option<&str>, request: &str, strict: bool) -> String {
    never::stamp(
        files,
        policy.unwrap_or_default(),
        &format!("change/v1/{strict}/{request}"),
    )
}

pub fn plan(
    files: &Sources,
    policy: Option<&str>,
    request: &str,
    strict: bool,
) -> Result<Plan, String> {
    if request.len() > MAX_BYTES {
        return Err(LIMIT.into());
    }
    let mut out = Plan {
        revision: revision(files, policy, request, strict),
        strict,
        ..Plan::default()
    };
    let mut remaining = 256 << 20;
    let mut changed = BTreeSet::new();
    let mut proofs = BTreeMap::new();
    let mut examples = Vec::new();
    let mut count = 0;
    let mut gates = BTreeSet::new();
    let mut repair = false;
    let mut inherited = BTreeMap::new();
    for (i, row) in request.lines().enumerate() {
        let row = row.trim();
        if row.is_empty() || row.starts_with('#') {
            continue;
        }
        count += 1;
        if count > 64 {
            return Err(LIMIT.into());
        }
        let invalid = || format!("E_CHANGE L{}", i + 1);
        let mut words = row.split_whitespace();
        let action = words.next().ok_or_else(invalid)?;
        let id = words
            .next()
            .and_then(|s| s.strip_prefix("@id:"))
            .ok_or_else(invalid)?;
        let spec = words.next().ok_or_else(invalid)?;
        if words.next().is_some()
            || !matches!(
                action,
                "goal"
                    | "repair"
                    | "pure"
                    | "inherit"
                    | "formula"
                    | "change"
                    | "simplify"
                    | "prove"
                    | "before"
                    | "after"
            )
        {
            return Err(invalid());
        }
        let node = resolve_id(files, id).map_err(|e| format!("{e} L{}", i + 1))?;
        let (file, name) = &node;
        let module = ProjectModule::load(file, files, &mut remaining)?;
        if action == "pure" {
            if spec != "required" {
                return Err(invalid());
            }
            pure(files, id)?;
            gates.insert(id);
            continue;
        }
        if matches!(action, "inherit" | "formula") {
            if proofs.contains_key(&node) || changed.contains(&node) {
                return Err(format!("E_OVERLAP @id:{id}"));
            }
            if changed.len() >= 16 {
                return Err(LIMIT.into());
            }
            let edit = if action == "formula" {
                goal::formula(&module, &node, id, spec)?
            } else {
                let edit = goal::inherit(&module, &node, id, spec)?;
                inherited.insert(node.clone(), resolve_id(files, &spec[4..])?);
                edit
            };
            replace(
                out.writes
                    .entry(file.clone())
                    .or_insert_with(|| files[file].clone()),
                &edit,
            )?;
            out.edits.push(edit);
            changed.insert(node);
            continue;
        }
        let lowered;
        let (action, spec) = if matches!(action, "goal" | "repair") {
            repair |= action == "repair";
            if action == "repair" && !strict {
                return Err("E_REPAIR requires --strict".into());
            }
            lowered = goal::lower(&module, name, spec)?;
            ("change", lowered.as_str())
        } else {
            (action, spec)
        };
        let f = decision(&module, name)?;
        if matches!(action, "before" | "after") {
            let case = choices::examples(&f, &[spec])?.remove(0);
            examples.push((action, id, node, case));
            continue;
        }
        if proofs.contains_key(&node) || changed.contains(&node) {
            return Err(format!("E_OVERLAP @id:{id}"));
        }
        let rule = if action == "prove" && spec == "same" {
            "same".to_owned()
        } else {
            let goals = if action == "simplify" {
                if spec != "same" || f.return_type != Some(TypeAnn::Bool) {
                    return Err(invalid());
                }
                Vec::new()
            } else {
                let spec = expand_points(spec)?;
                if spec.split('|').count() > 8 {
                    return Err(LIMIT.into());
                }
                spec.split('|')
                    .map(|s| goal(&f, s).map_err(|e| format!("{e} @id:{id}")))
                    .collect::<Result<Vec<_>, _>>()?
            };
            if matches!(action, "change" | "simplify") {
                if changed.len() >= 16 {
                    return Err(LIMIT.into());
                }
                let edit = propose(&module, name, id, &goals, &mut remaining)?;
                let text = out
                    .writes
                    .entry(file.clone())
                    .or_insert_with(|| files[file].clone());
                replace(text, &edit)?;
                out.edits.push(edit);
                changed.insert(node.clone());
            }
            if goals.is_empty() {
                "same".into()
            } else {
                goals
                    .into_iter()
                    .map(|g| g.policy)
                    .collect::<Vec<_>>()
                    .join("|")
            }
        };
        proofs.insert(node, (format!("@id:{id}"), rule));
    }
    if changed.is_empty() {
        return Err("E_CHANGE missing target".into());
    }
    let mut updated = files.clone();
    updated.extend(out.writes.clone());
    if repair {
        if changed.len() != 1 || proofs.len() != 1 {
            return Err("E_REPAIR expected one goal".into());
        }
        let mut fixes = Vec::new();
        for node in callers(files, &changed, &mut remaining)? {
            if changed.contains(&node) {
                continue;
            }
            let before = ProjectModule::load(&node.0, files, &mut remaining)?;
            if !ProjectModule::load(&node.0, files, &mut remaining)?
                .graph()
                .calls
                .get(&node.1)
                .is_some_and(|targets| targets.iter().any(|key| changed.contains(key)))
            {
                continue;
            }
            let after = ProjectModule::load(&node.0, &updated, &mut remaining)?;
            let original = decision(&before, &node.1)?;
            let candidate = decision(&after, &node.1)?;
            if preserve::prove(&original, &candidate, "same").is_ok() {
                continue;
            }
            let id = goal::id_of(&before, &node)?;
            let expression = regions::simplify(&original)?;
            let edit = goal::render(&before, &node, &id, &expression, "repair")?;
            if fixes.len() >= 15 {
                return Err(LIMIT.into());
            }
            fixes.push(edit);
        }
        for edit in fixes {
            let text = out
                .writes
                .entry(edit.path.clone())
                .or_insert_with(|| files[&edit.path].clone());
            replace(text, &edit)?;
            updated.insert(edit.path.clone(), text.clone());
            out.edits.push(edit);
        }
    }
    for id in gates {
        pure(&updated, id)?;
    }
    for (node, parent) in &inherited {
        let m = ProjectModule::load(&node.0, &updated, &mut remaining)?;
        let from = decision(&m, &parent.1)?;
        let to = decision(&m, &node.1)?;
        preserve::prove(&from, &to, "same").map_err(|e| e.message)?;
        out.proofs += 1;
    }
    // Reparse the complete batch. Check the surrounding AST even if several
    // edited functions share the same source or import one another.
    for file in out.writes.keys() {
        let old = ProjectModule::load(file, files, &mut remaining)?;
        let mut new = ProjectModule::load(file, &updated, &mut remaining)?;
        if new.program.functions.len() != old.program.functions.len() {
            return Err("E_STRUCTURE".into());
        }
        for (a, b) in old.program.functions.iter().zip(&mut new.program.functions) {
            let (owner, line) = old.bundle.locate(a.line);
            if out.edits.iter().any(|e| {
                e.path == owner
                    && e.line > line
                    && a.body.len() == 1
                    && old.bundle.locate(a.body[0].line()) == (owner, e.line)
            }) {
                b.body.clone_from(&a.body);
            }
        }
        if new.program != old.program {
            return Err("E_STRUCTURE".into());
        }
    }
    if strict {
        for node in callers(files, &changed, &mut remaining)? {
            if changed.contains(&node) {
                continue;
            }
            let label = format!("{}:{}", node.0, node.1);
            proofs.entry(node).or_insert((label, "same".into()));
        }
    }
    for ((file, name), (label, spec)) in proofs {
        let check = |sources, budget: &mut usize| {
            decision(&ProjectModule::load(&file, sources, budget)?, &name)
        };
        let old = check(files, &mut remaining).map_err(|e| format!("{e} {label}"))?;
        let new = check(&updated, &mut remaining).map_err(|e| format!("{e} {label}"))?;
        if old.return_type == Some(TypeAnn::Bool) && !spec.contains('|') {
            preserve::prove(&old, &new, &spec).map_err(|e| {
                let mut note = format!("{} {label}", e.message);
                for edit in &out.edits {
                    if let Ok(id) = ProjectModule::load(&file, files, &mut remaining)
                        .and_then(|m| goal::id_of(&m, &(file.clone(), name.clone())))
                    {
                        if id != edit.id {
                            if let Ok(path) = origin(files, &id, &edit.id) {
                                note.push_str(&format!(" via={}", path.join("->")));
                                break;
                            }
                        }
                    }
                }
                note
            })?;
        } else {
            regions::verify(&old, &new, &spec).map_err(|e| format!("{e} {label}"))?;
        }
        out.proofs += 1;
    }
    for (action, id, (file, name), case) in examples {
        let sources = if action == "before" { files } else { &updated };
        ProjectModule::load(&file, sources, &mut remaining)?
            .replay(&name, &case)
            .map_err(|e| format!("{e} {action} @id:{id}"))?;
        out.examples += 1;
    }
    if let Some(text) = policy {
        out.rules = never::inspect(&updated, Some(text), "check", None, None)?.rules;
    }
    Ok(out)
}

pub use regions::Table;
pub fn snapshot(files: &Sources, id: &str) -> Result<Table, String> {
    let (path, name) = resolve_id(files, id)?;
    let m = ProjectModule::load(&path, files, &mut (128 << 20))?;
    regions::table(&decision(&m, &name)?)
}

pub fn tests(files: &Sources, plan: &Plan) -> Result<Vec<serde_json::Value>, String> {
    let mut candidate = files.clone();
    candidate.extend(plan.writes.clone());
    let mut rows = Vec::new();
    for edit in &plan.edits {
        let a = snapshot(files, &edit.id)?;
        let b = snapshot(&candidate, &edit.id)?;
        for mut row in a.compare(&b, true)? {
            if rows.len() >= 4096 {
                return Err(LIMIT.into());
            }
            row["id"] = serde_json::json!(edit.id);
            rows.push(row);
        }
    }
    Ok(rows)
}

/// A finite set covers its listed points only. Lower to existing disjoint boxes
/// so exclusions, overlap checks and counterexamples retain the same meaning.
pub fn expand_points(spec: &str) -> Result<String, String> {
    if !spec.contains("={") {
        return Ok(spec.into());
    }
    let mut result = Vec::new();
    for term in spec.split('|') {
        if let Some((head, tail)) = term.split_once("={") {
            let (values, value) = tail.split_once("}=>").ok_or("E_POINTS")?;
            let mut numbers = BTreeSet::new();
            for s in values.split(',') {
                if !numbers.insert(s.parse::<i64>().map_err(|_| "E_POINTS")?) {
                    return Err("E_POINTS duplicate".into());
                }
                if numbers.len() > 8 {
                    return Err(LIMIT.into());
                }
            }
            result.extend(numbers.into_iter().map(|n| format!("{head}={n}=>{value}")));
        } else {
            result.push(term.to_owned());
        }
        if result.len() > 8 {
            return Err(LIMIT.into());
        }
    }
    Ok(result.join("|"))
}
