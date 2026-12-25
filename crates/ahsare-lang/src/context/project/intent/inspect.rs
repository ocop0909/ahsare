//! Side-effect-free views of checked decisions. Never install a project script,
//! global initializer, unrelated function or user contract in the shadow interpreter.
use super::{callers, decision, goal, regions, resolve_id, Node, Plan, ProjectModule, Sources};
use crate::{
    ast::{FnDecl, Program},
    AhsareInterpreter, Value,
};
use serde_json::{json, Value as Json};
use std::collections::{BTreeMap, BTreeSet};

fn checked(files: &Sources, node: &Node, fuel: &mut usize) -> Result<FnDecl, String> {
    let module = ProjectModule::load(&node.0, files, fuel)?;
    let f = decision(&module, &node.1)?;
    if !f.capabilities.names().is_empty() {
        return Err("E_EFFECT declared capability".into());
    }
    regions::table(&f)?;
    Ok(f)
}

pub fn pure(files: &Sources, id: &str) -> Result<(), String> {
    let node = resolve_id(files, id)?;
    checked(files, &node, &mut (128 << 20))
        .map(|_| ())
        .map_err(|why| format!("E_EFFECT @id:{id} {why}"))
}

struct Isolated {
    function: FnDecl,
    engine: AhsareInterpreter,
}

impl Isolated {
    fn new(files: &Sources, id: &str) -> Result<Self, String> {
        let node = resolve_id(files, id)?;
        let function = checked(files, &node, &mut (128 << 20))
            .map_err(|e| format!("E_EFFECT @id:{id} {e}"))?;
        let program = Program {
            functions: vec![function.clone()],
            globals: vec![],
            top_stmts: vec![],
            views: vec![],
            models: vec![],
            routes: vec![],
            contracts: vec![],
            examples: vec![],
        };
        let engine = AhsareInterpreter::from_program(program).map_err(|_| "E_SHADOW")?;
        Ok(Self { function, engine })
    }
    fn eval(&mut self, point: &str) -> Result<Json, String> {
        let mut values = BTreeMap::new();
        if !point.is_empty() {
            for field in point.split(',') {
                let (name, value) = field.split_once('=').ok_or("E_INPUT")?;
                if values.insert(name, value).is_some() {
                    return Err("E_INPUT".into());
                }
            }
        }
        let mut args = Vec::new();
        for p in &self.function.params {
            let item = values.remove(p.name.as_str()).ok_or("E_INPUT")?;
            args.push(match p.ty {
                Some(super::TypeAnn::Int64) => Value::Int(item.parse().map_err(|_| "E_INPUT")?),
                Some(super::TypeAnn::Bool) => Value::Bool(item.parse().map_err(|_| "E_INPUT")?),
                _ => return Err("E_INPUT".into()),
            });
        }
        if !values.is_empty() {
            return Err("E_INPUT".into());
        }
        match self
            .engine
            .eval_fn(&self.function.name, &args)
            .map_err(|_| "E_SHADOW")?
        {
            Value::Bool(v) => Ok(json!(v)),
            Value::Int(v) => Ok(json!(v)),
            Value::Str(v) => Ok(json!(v.to_string())),
            _ => Err("E_SHADOW".into()),
        }
    }
}

pub fn shadow(
    before: &Sources,
    after: &Sources,
    id: &str,
    points: &[&str],
) -> Result<Json, String> {
    if points.len() > 128 {
        return Err("E_LIMIT shadow".into());
    }
    let mut left = Isolated::new(before, id)?;
    let mut right = Isolated::new(after, id)?;
    let mut rows = Vec::new();
    let mut remaining = 1usize << 20;
    for &point in points {
        let a = left.eval(point)?;
        let b = right.eval(point)?;
        let row = json!({"input":point,"before":a,"after":b,"changed":a!=b});
        remaining = remaining
            .checked_sub(row.to_string().len())
            .ok_or("E_LIMIT shadow")?;
        rows.push(row);
    }
    Ok(json!(rows))
}

/// Score static exposure. A missing proof is never counted as an unchanged return.
pub fn risk(files: &Sources, plan: &Plan) -> Result<Json, String> {
    let mut fuel = 256 << 20;
    let mut updated = files.clone();
    updated.extend(plan.writes.clone());
    let targets = plan
        .edits
        .iter()
        .map(|edit| resolve_id(files, &edit.id))
        .collect::<Result<BTreeSet<_>, _>>()?;
    let affected = callers(files, &targets, &mut fuel)?;
    let mut changed = Vec::new();
    let mut unknown = Vec::new();
    for node in &affected {
        let test = |sources, remaining: &mut usize| {
            let f = checked(sources, node, remaining)?;
            regions::table(&f)
        };
        let report =
            test(files, &mut fuel).and_then(|a| a.compare(&test(&updated, &mut fuel)?, false));
        let label = format!("{}:{}", node.0, node.1);
        match report {
            Ok(rows) if !rows.is_empty() && !targets.contains(node) => changed.push(label),
            Err(_) => unknown.push(label),
            _ => {}
        }
    }
    let score =
        (plan.edits.len() * 5 + plan.writes.len() * 5 + changed.len() * 15 + unknown.len() * 25)
            .min(100);
    Ok(
        json!({"score":score,"affected":affected.len(),"changed_callers":changed,"unverified":unknown,"revision":plan.revision}),
    )
}

pub fn description(files: &Sources, id: &str) -> Result<Json, String> {
    let node = resolve_id(files, id)?;
    let module = ProjectModule::load(&node.0, files, &mut (128 << 20))?;
    let signature = module.interfaces().remove(&node.1).ok_or("E_SIGNATURE")?;
    let f = &module.program.functions[module.own(&node.1)?];
    let formula = goal::coefficients(f).ok();
    let guard = super::Decision::read(&module.program, module.own(&node.1)?).map(|d| d.selector());
    let calls = module.graph().calls.remove(&node.1).unwrap_or_default();
    Ok(
        json!({"target":id,"path":node.0,"name":node.1,"signature":signature,
              "rule":guard,"affine":formula,"calls":calls,"isolated":pure(files,id).is_ok()}),
    )
}

/// A model supplies just a name and a nonnegative cutoff. Preserve both
/// the checked operator and any Boolean guard from the current decision.
pub fn cutoff(files: &Sources, id: &str) -> Result<Option<(String, String, i64)>, String> {
    Ok(threshold_info(files, id)?.map(|t| (t.name, format!("{}{}", t.field, t.operator), t.value)))
}

/// A single checked integer comparison. Guard polarity selects the branch
/// controlled by the comparison, including the false branch of an OR.
pub struct Threshold {
    pub name: String,
    pub field: String,
    pub operator: String,
    pub value: i64,
    pub guard: Option<(String, bool)>,
    pub arity: usize,
}

pub fn threshold_info(files: &Sources, id: &str) -> Result<Option<Threshold>, String> {
    let (path, name) = resolve_id(files, id)?;
    let module = ProjectModule::load(&path, files, &mut (128 << 20))?;
    let Some(test) = super::Decision::read(&module.program, module.own(&name)?) else {
        return Ok(None);
    };
    let prefix = test
        .comparison
        .trim_end_matches(|c: char| c.is_ascii_digit());
    if !matches!(
        prefix.strip_prefix(&test.field),
        Some("<" | "<=" | ">" | ">=")
    ) {
        return Ok(None);
    }
    let bound = test.comparison[prefix.len()..]
        .parse()
        .map_err(|_| "E_LIMIT cutoff")?;
    let operator = prefix[test.field.len()..].to_owned();
    let arity = module.program.functions[module.own(&name)?].params.len();
    Ok(Some(Threshold {
        name,
        field: test.field,
        operator,
        value: bound,
        guard: test.guard,
        arity,
    }))
}

/// Derive a Boolean return from a single unconditional equality postcondition.
/// The original contract stays in the resulting source. Check the synthesized
/// expression independently of the compiler-injected contract machinery.
pub fn from_contract(files: &Sources, id: &str, index: usize) -> Result<String, String> {
    use crate::ast::{BinOp, Expr, Stmt};
    const ERROR: &str = "E_CONTRACT expected ensures result == (decision)";
    let (path, name) = resolve_id(files, id)?;
    let module = ProjectModule::load(&path, files, &mut (128 << 20))?;
    let contract = module
        .program
        .contracts
        .iter()
        .find(|c| c.fn_name == name)
        .ok_or(ERROR)?;
    let [post] = contract.ensures.as_slice() else {
        return Err(ERROR.into());
    };
    if !contract.requires.is_empty() || module.bundle.locate(post.line) != (path.as_str(), index) {
        return Err(ERROR.into());
    }
    let Expr::Binary {
        left,
        op: BinOp::Eq,
        right,
        ..
    } = &post.cond
    else {
        return Err(ERROR.into());
    };
    if !matches!(left.as_ref(),Expr::Var(n,_) if n=="result" || n=="sonuç") {
        return Err(ERROR.into());
    }
    let mut expected = module.program.functions[module.own(&name)?].clone();
    expected.body = vec![Stmt::Return {
        value: Some((**right).clone()),
        line: post.line,
    }];
    let expression = regions::simplify(&expected)?;
    let mut plain = files.clone();
    let source = plain.get_mut(&path).ok_or(ERROR)?;
    let mut lines = source
        .split_inclusive('\n')
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let row = lines.get_mut(index).ok_or(ERROR)?;
    if row.trim() != "return false" {
        return Err(ERROR.into());
    }
    *row = row.replacen("false", &expression, 1);
    lines
        .get_mut(index.checked_sub(1).ok_or(ERROR)?)
        .ok_or(ERROR)?
        .insert(0, '#');
    *source = lines.concat();
    let table = super::snapshot(&plain, id)?;
    if !regions::table(&expected)?
        .compare(&table, false)?
        .is_empty()
    {
        return Err(ERROR.into());
    }
    Ok(expression)
}
