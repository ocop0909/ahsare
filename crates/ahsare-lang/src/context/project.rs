//! Static inspection of exactly the sources admitted by the project walk.
use super::{change, checked, revision, summary, target, Delta};
use crate::ast::{Expr, Program};
use crate::{desugar, modules};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

type Sources = BTreeMap<String, String>;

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
        charge(remaining, source.len())?;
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
        self.own(name)?;
        let path = self.bundle.entry();
        change(&self.files[path], name, key, new, self.revision(), |text| {
            let b = bundle(path, text, self.files, &mut (256 << 20))?;
            checked(&b.source)
        })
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
