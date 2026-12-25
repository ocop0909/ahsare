//! Static inspection of exactly the sources admitted by the project walk.
use super::{change, checked, preserve, revision, summary, target, Delta, Rejection, Witness};
use crate::ast::{Expr, Program};
use crate::{desugar, modules};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

mod choices;
pub mod intent;
pub use choices::{
    case_table, choices, compare, draft, infer_rule, plan_fill, project_choices, project_draft,
    project_infer_rule, transfer, DraftMode, Fill,
};

type Sources = BTreeMap<String, String>;

type Node = (String, String);

/// Direct incoming calls indexed by project path and original declaration name.
pub type Reverse = BTreeMap<Node, BTreeSet<Node>>;

/// IDs are short ASCII identifiers, never file paths.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

fn id_location<'a>(files: &'a Sources, id: &str) -> Result<(&'a String, usize), String> {
    if !valid_id(id) {
        return Err("E_ID".into());
    }
    let mut found = None;
    for (path, text) in files {
        if !text.contains("# @id ") {
            continue;
        }
        for (i, line) in text.lines().enumerate() {
            if line.strip_prefix("# @id ").map(str::trim) == Some(id) {
                if found.is_some() {
                    return Err("E_AMBIGUOUS".into());
                }
                found = Some((path, i + 2));
            }
        }
    }
    found.ok_or_else(|| "E_NAME".into())
}

/// Resolve an explicit marker from the current input. A duplicate in an invalid
/// module also counts, and a cached path or line number cannot select a target.
pub fn resolve_id(files: &Sources, id: &str) -> Result<Node, String> {
    let (path, line) = id_location(files, id)?;
    let module = ProjectModule::load(path, files, &mut (256 << 20))?;
    let name = module
        .program
        .functions
        .iter()
        .find(|f| {
            !desugar::generated_fn(&f.name)
                && !desugar::hidden_fn(&f.name)
                && module.bundle.locate(f.line) == (path.as_str(), line)
        })
        .ok_or_else(|| format!("E_ID {path}:{line} expected checked function"))?;
    Ok((path.clone(), name.name.clone()))
}

/// Follow incoming edges transitively, printing local names without paths.
pub fn review(reverse: &Reverse, path: &str, changed: &BTreeSet<&str>) -> BTreeSet<String> {
    let mut pending: Vec<Node> = changed
        .iter()
        .map(|name| (path.to_owned(), (*name).into()))
        .collect();
    let mut seen: BTreeSet<_> = pending.iter().cloned().collect();
    let mut result = BTreeSet::new();
    while let Some(node) = pending.pop() {
        if let Some(callers) = reverse.get(&node) {
            for caller in callers {
                if seen.insert(caller.clone()) {
                    let (file, name) = caller;
                    result.insert(if file == path {
                        name.clone()
                    } else {
                        format!("{file}:{name}")
                    });
                    pending.push(caller.clone());
                }
            }
        }
    }
    result
}

/// A compact current impact query for clients without a persistent index.
pub fn impact(files: &Sources, path: &str, name: &str) -> Result<String, String> {
    let mut reverse = Reverse::new();
    let mut remaining = 64 << 20;
    let mut unchecked = 0;
    let mut line = None;
    for file in files.keys() {
        let Ok(module) = ProjectModule::load(file, files, &mut remaining) else {
            unchecked += 1;
            continue;
        };
        let graph = module.graph();
        if file == path {
            line = graph.lines.get(name).copied();
        }
        for (caller, edges) in graph.calls {
            for target in edges {
                reverse
                    .entry(target)
                    .or_default()
                    .insert((file.clone(), caller.clone()));
            }
        }
    }
    let line = line.ok_or("E_UNCHECKED")?;
    let callers = review(&reverse, path, &BTreeSet::from([name]));
    let list = callers.into_iter().collect::<Vec<_>>().join(",");
    Ok(format!(
        "{path}:{line} {name} unchecked={unchecked} review={list}"
    ))
}

/// Checked declarations and direct edges leaving functions in the entry file.
/// Each callee is a pair of project-relative path and original declaration name.
#[derive(Default)]
pub struct CallGraph {
    pub lines: BTreeMap<String, usize>,
    pub calls: BTreeMap<String, BTreeSet<(String, String)>>,
}

/// A checked project entry, with its imported files held fixed for previews.
pub struct ProjectModule<'a> {
    files: &'a Sources,
    bundle: modules::SourceBundle,
    program: Program,
}

fn bundle(
    path: &str,
    text: &str,
    files: &Sources,
    remaining: &mut usize,
) -> Result<modules::SourceBundle, String> {
    fn charge(left: &mut usize, bytes: usize) -> std::io::Result<()> {
        *left = left
            .checked_sub(bytes)
            .ok_or(std::io::ErrorKind::FileTooLarge)?;
        Ok(())
    }
    charge(remaining, text.len()).map_err(|_| "E_LIMIT")?;
    if !modules::has_import(text) {
        return Ok(modules::SourceBundle::single(path, text));
    }
    modules::indexed_bundle(Path::new(path), text.to_owned(), &mut |p| {
        let missing = std::io::ErrorKind::NotFound;
        let key = p.to_str().ok_or(missing)?;
        #[cfg(windows)]
        let key = &key.replace('\\', "/")[..];
        let source = files.get(key).ok_or(missing)?;
        if let Err(e) = charge(remaining, source.len()) {
            *remaining = 0;
            return Err(e);
        }
        Ok(source.clone())
    })
    .map_err(|e| format!("E_IMPORT L{}", e.line))
}

impl<'a> ProjectModule<'a> {
    /// Resolve only entries in the supplied map. The caller budgets total bytes
    /// visited across all import closures, including repeated dependencies.
    pub fn load(path: &str, files: &'a Sources, remaining: &mut usize) -> Result<Self, String> {
        let source = files.get(path).ok_or("E_NAME")?;
        let bundle = bundle(path, source, files, remaining)?;
        let program = checked(&bundle.source)?;
        Ok(Self {
            files,
            bundle,
            program,
        })
    }

    /// The entry must own this function. A shared import is never a write target.
    fn own(&self, name: &str) -> Result<usize, String> {
        let at = target(&self.program, name)?;
        if self.bundle.locate(self.program.functions[at].line).0 != self.bundle.entry() {
            return Err("E_NAME".into());
        }
        Ok(at)
    }

    /// Keep the standalone revision format. A module revision covers the
    /// closure, including original import lines and dependency boundaries.
    pub fn revision(&self) -> String {
        if self.bundle.file_texts().nth(1).is_none() {
            return revision(&self.files[self.bundle.entry()]);
        }
        let mut state = blake3::Hasher::new();
        for (path, text) in self.bundle.file_texts() {
            for field in [path, text] {
                state.update(&(field.len() as u64).to_le_bytes());
                state.update(field.as_bytes());
            }
        }
        state.finalize().to_hex()[..16].to_string()
    }

    /// Budget the reply without CLI framing.
    pub fn describe(&self, name: &str, limit: usize) -> Result<String, String> {
        summary(
            &self.program,
            self.own(name)?,
            &self.revision(),
            limit,
            0,
            |s| self.bundle.demangle(s),
        )
    }

    pub fn describe_line(&self, name: &str, limit: usize) -> Result<String, String> {
        summary(
            &self.program,
            self.own(name)?,
            &self.revision(),
            limit,
            1,
            |s| self.bundle.demangle(s),
        )
    }

    pub fn delta(&self, name: &str, key: &str, new: i64) -> Result<Delta, String> {
        self.delta_with_policy(name, key, new, None)
    }

    pub fn delta_with_policy(
        &self,
        name: &str,
        key: &str,
        new: i64,
        policy: Option<&str>,
    ) -> Result<Delta, String> {
        self.reviewed_delta(name, key, new, policy, &[])
            .map_err(|e| e.message)
    }

    /// Check explicit caller policies against the original and candidate bundles.
    /// The returned revision binds the selected callers, including their imports.
    pub fn reviewed_delta(
        &self,
        name: &str,
        key: &str,
        new: i64,
        policy: Option<&str>,
        callers: &[(String, String)],
    ) -> Result<Delta, Rejection> {
        let at = self.own(name)?;
        let path = self.bundle.entry();
        if callers.len() > 8 {
            return Err("E_LIMIT callers".into());
        }
        let mut delta = change(
            &self.files[path],
            name,
            key,
            new,
            self.revision(),
            policy,
            |text| {
                let b = bundle(path, text, self.files, &mut (256 << 20))?;
                checked(&b.source)
            },
        )?;
        if callers.is_empty() {
            return Ok(delta);
        }
        let target_line = self.bundle.locate(self.program.functions[at].line).1;
        let mut updated = self.files.clone();
        updated.insert(path.to_owned(), delta.source.clone());
        let mut seen = BTreeSet::new();
        let mut stamp = blake3::Hasher::new();
        stamp.update(delta.revision.as_bytes());
        for field in [path, name, key, policy.unwrap_or("")] {
            stamp.update(&(field.len() as u64).to_le_bytes());
            stamp.update(field.as_bytes());
        }
        stamp.update(&new.to_le_bytes());
        let mut remaining = 256 << 20;
        for (id, rule) in callers {
            if !seen.insert(id) {
                return Err("E_CALLER duplicate".into());
            }
            let (file, function) = resolve_id(self.files, id)?;
            if file == path && function == name {
                return Err("E_CALLER self".into());
            }
            let old = ProjectModule::load(&file, self.files, &mut remaining)?;
            let after = ProjectModule::load(&file, &updated, &mut remaining)?;
            let required = Some((path, target_line));
            let original = old.expanded(&function, required)?;
            let candidate = after.expanded(&function, required)?;
            preserve::prove(&original, &candidate, rule).map_err(|mut failure| {
                failure.message.push_str(&format!(" caller=@id:{id}"));
                failure.caller = Some(id.clone());
                failure
            })?;
            for field in [id.as_str(), rule.as_str(), &old.revision()] {
                stamp.update(&(field.len() as u64).to_le_bytes());
                stamp.update(field.as_bytes());
            }
        }
        let rev = stamp.finalize().to_hex()[..16].to_owned();
        delta.report.replace_range(..delta.revision.len(), &rev);
        delta.revision = rev;
        delta
            .report
            .push_str(&format!(" callers=proved:{}", callers.len()));
        Ok(delta)
    }

    pub(crate) fn expanded(
        &self,
        name: &str,
        required: Option<(&str, usize)>,
    ) -> Result<crate::ast::FnDecl, String> {
        let at = self.own(name)?;
        let callee = if let Some(location) = required {
            let f = self
                .program
                .functions
                .iter()
                .find(|f| {
                    !desugar::generated_fn(&f.name)
                        && !desugar::hidden_fn(&f.name)
                        && self.bundle.locate(f.line) == location
                })
                .ok_or("E_CALLER unrelated")?;
            Some(f.name.as_str())
        } else {
            None
        };
        preserve::expand(&self.program, at, callee)
    }

    /// Re-evaluate one stored case without running user code.
    pub fn replay(&self, name: &str, case: &Witness) -> Result<(), String> {
        preserve::replay(&self.expanded(name, None)?, case)
    }

    /// Checked interfaces only. Excludes expanded bodies and imported definitions.
    pub fn interfaces(&self) -> BTreeMap<String,String> {
        let changes = crate::effects::analyze_changes(&self.program);
        self.program.functions.iter().filter(|f| {
            self.bundle.locate(f.line).0 == self.bundle.entry()
                && !desugar::generated_fn(&f.name) && !desugar::hidden_fn(&f.name)
        }).map(|f| {
            let text = super::signature(&self.program, f, &changes[&f.name].lent);
            (f.name.clone(),self.bundle.demangle(&text))
        }).collect()
    }

    pub fn graph(mut self) -> CallGraph {
        let mut out = CallGraph::default();
        let mut names = BTreeMap::new();
        for f in &self.program.functions {
            if desugar::generated_fn(&f.name) || desugar::hidden_fn(&f.name) {
                continue;
            }
            let (path, line) = self.bundle.locate(f.line);
            if path == self.bundle.entry() {
                out.lines.insert(f.name.clone(), line);
            }
            // The loader reserves __ns<N>_ for namespaced declarations.
            let name = self.bundle.demangle(&f.name);
            let name = name.rsplit('.').next().unwrap_or(&name);
            names.insert(f.name.clone(), (path.to_owned(), name.to_owned()));
        }
        for f in &mut self.program.functions {
            if out.lines.contains_key(&f.name) {
                let targets = out.calls.entry(f.name.clone()).or_default();
                desugar::walk_stmts(&mut f.body, &mut |e| {
                    if let Expr::Call { name, .. } = e {
                        if let Some(key) = names.get(name.as_str()) {
                            targets.insert(key.clone());
                        }
                    }
                });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_are_resolved_and_edits_stay_in_the_entry() {
        let path = "app/main.ahs";
        let source = "import \"../lib\" as shop\nfn fee(n: Int) -> Bool:\n    return shop.free(n) and n >= 500\n";
        let lib = "fn free(n: Int) -> Bool:\n    return n >= 100\n";
        let mut files =
            Sources::from([(path.into(), source.into()), ("lib.ahs".into(), lib.into())]);
        let m = ProjectModule::load(path, &files, &mut 4096).unwrap();
        let reply = m.describe_line("fee", 512).unwrap();
        assert!(reply.contains("calls shop.free("), "{reply}");
        assert!(!reply.contains("__ns"));
        assert!(m.delta("free", "n>=100", 50).is_err());
        let delta = m.delta("fee", "n>=500", 300).unwrap();
        assert_eq!(delta.source, source.replace("500", "300"));
        assert_eq!(delta.revision, reply.split_whitespace().next().unwrap());
        let graph = m.graph();
        assert_eq!(graph.lines["fee"], 2);
        assert!(graph.calls["fee"].contains(&("lib.ahs".into(), "free".into())));
        files.insert("lib.ahs".into(), lib.replace("100", "120"));
        let m = ProjectModule::load(path, &files, &mut 4096).unwrap();
        assert_ne!(m.revision(), delta.revision);
    }

    #[test]
    fn missing_imports_and_exhausted_budgets_are_errors() {
        let mut files = Sources::from([("app.ahs".into(), "import \"external\"\n".into())]);
        assert!(ProjectModule::load("app.ahs", &files, &mut 4096).is_err());
        files.insert(
            "external.ahs".into(),
            "fn x() -> Int:\n    return 3\n".into(),
        );
        assert!(ProjectModule::load("app.ahs", &files, &mut 20).is_err());
        assert!(ProjectModule::load("app.ahs", &files, &mut 4096).is_ok());
    }
}

#[cfg(test)]
mod caller_tests {
    use super::*;

    fn shop() -> Sources {
        Sources::from([
            ("rules.ahs".into(), "# @id S1\nfn free(premium: Bool, amount: Int) -> Bool:\n    return premium and amount >= 500\n".into()),
            ("cart.ahs".into(), "import \"rules\" as rates\nfn quote(n: Int, member: Bool) -> Bool:\n    return rates.free(member, n)\n".into()),
            ("app.ahs".into(), "import \"cart\" (quote)\n# @id REG\nfn regular(total: Int) -> Bool:\n    return quote(total, false)\n# @id VIP\nfn special(total: Int) -> Bool:\n    return quote(total, true)\n".into()),
        ])
    }

    #[test]
    fn caller_proofs_bind_the_import_closure_and_generate_typed_examples() {
        let mut files = shop();
        let m = ProjectModule::load("rules.ahs", &files, &mut 4096).unwrap();
        let checks = [
            ("REG".into(), "same".into()),
            ("VIP".into(), "total=300..499=>true".into()),
        ];
        let good = m
            .reviewed_delta("free", "amount>=500", 300, None, &checks)
            .unwrap();
        assert!(good.report.contains("callers=proved:2"));
        let err = m
            .reviewed_delta(
                "free",
                "amount>=500",
                300,
                None,
                &[("VIP".into(), "same".into())],
            )
            .err()
            .unwrap();
        assert!(
            err.message
                .contains("total=300 expected=same got=false->true"),
            "{}",
            err.message
        );
        assert_eq!(err.caller.as_deref(), Some("VIP"));
        let case = err.witness.unwrap();
        ProjectModule::load("app.ahs", &files, &mut 4096)
            .unwrap()
            .replay("special", &case)
            .unwrap();
        files.get_mut("cart.ahs").unwrap().push_str("# edited\n");
        let m = ProjectModule::load("rules.ahs", &files, &mut 4096).unwrap();
        let fresh = m
            .reviewed_delta("free", "amount>=500", 300, None, &checks)
            .unwrap();
        assert_ne!(good.revision, fresh.revision);
        files.insert("rules.ahs".into(), good.source);
        let after = ProjectModule::load("app.ahs", &files, &mut 4096).unwrap();
        assert!(after
            .replay("special", &case)
            .unwrap_err()
            .starts_with("E_REGRESSION"));
    }

    #[test]
    fn unrelated_and_effectful_callers_are_never_reported_as_proved() {
        let mut files = shop();
        files.insert("other.ahs".into(), "import \"rules\"\n# @id X\nfn other(n: Int) -> Bool:\n    return n >= 500\n# @id Y\nfn writes(n: Int) -> Bool:\n    print(n)\n    return free(false, n)\n".into());
        let m = ProjectModule::load("rules.ahs", &files, &mut 4096).unwrap();
        for (id, code) in [("X", "E_CALLER"), ("Y", "E_UNPROVEN"), ("S1", "E_CALLER")] {
            let error = m
                .reviewed_delta(
                    "free",
                    "amount>=500",
                    300,
                    None,
                    &[(id.into(), "same".into())],
                )
                .err()
                .unwrap();
            assert!(error.message.starts_with(code), "{}", error.message);
            assert!(error.witness.is_none());
        }
    }
}
