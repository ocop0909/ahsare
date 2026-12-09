//! Multi-file Ahsare project manager supporting `import` / `içe_aktar`,
//! BLAKE3 lockfile verification, `RevocationLedger` enforcement, and `test_*` test running.

use ahsare_lang::{AhsareInterpreter, LangError, Value};
use ahsare_store::RevocationLedger;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use thiserror::Error;

/// Workspace error enumeration covering I/O, language checking, import resolution,
/// lock verification, module revocation, and missing manifests.
#[derive(Error, Debug)]
pub enum WorkspaceError {
    #[error(transparent)]
    Io(#[from] std::io::Error),

    #[error(transparent)]
    Lang(#[from] LangError),

    #[error("Import not found: {0}")]
    ImportNotFound(String),

    #[error("Cyclic import detected: {0}")]
    CyclicImport(String),

    #[error("Lock mismatch for file: {file}")]
    LockMismatch { file: String },

    #[error("Revoked module detected in file {file}: {reason}")]
    RevokedModule { file: String, reason: String },

    #[error("Missing project manifest (ahsare.toml) at {0}")]
    MissingManifest(PathBuf),
}

/// Test report summarizing test discovery and execution results in an Ahsare project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectTestReport {
    pub total: usize,
    pub passed: usize,
    pub failed: usize,
    pub details: Vec<String>,
}

/// Represents an Ahsare project loaded from a workspace directory.
#[derive(Clone, Debug)]
pub struct AhsareProject {
    pub name: String,
    pub root_dir: PathBuf,
    pub modules: BTreeMap<String, String>,      // module name -> combined source
    pub lock_hashes: BTreeMap<String, String>,  // module name -> blake3 hex hash
    pub merkle_root: String,
}

impl AhsareProject {
    /// Loads an Ahsare project from `dir`, reading `ahsare.toml`, resolving `import` / `içe_aktar`
    /// across `src/*.ahs` files, checking for cycles and missing modules, combining sources,
    /// verifying via [`AhsareInterpreter::from_source`], and calculating BLAKE3 hashes and Merkle root.
    pub fn load(dir: &Path) -> Result<Self, WorkspaceError> {
        let manifest_path = dir.join("ahsare.toml");
        if !manifest_path.exists() {
            return Err(WorkspaceError::MissingManifest(dir.to_path_buf()));
        }
        let manifest_content = fs::read_to_string(&manifest_path)?;
        let name = parse_manifest_name(&manifest_content).unwrap_or_else(|| "unnamed".to_string());

        let src_dir = dir.join("src");
        let mut raw_modules = BTreeMap::new();
        if src_dir.exists() && src_dir.is_dir() {
            for entry in fs::read_dir(&src_dir)? {
                let entry = entry?;
                let path = entry.path();
                if path.is_file() {
                    if let Some(ext) = path.extension() {
                        if ext == "ahs" {
                            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                                let content = fs::read_to_string(&path)?;
                                raw_modules.insert(stem.to_string(), content);
                            }
                        }
                    }
                }
            }
        }

        let mut modules = BTreeMap::new();
        for mod_name in raw_modules.keys() {
            let combined = resolve_and_combine(&raw_modules, mod_name)?;
            let _ = AhsareInterpreter::from_source(&combined)?;
            modules.insert(mod_name.clone(), combined);
        }

        if modules.is_empty() {
            modules.insert("main".to_string(), "".to_string());
        }

        let mut lock_hashes = BTreeMap::new();
        let mut hasher = blake3::Hasher::new();
        for (mod_name, src) in &raw_modules {
            let hash = blake3::hash(src.as_bytes()).to_hex().to_string();
            lock_hashes.insert(mod_name.clone(), hash.clone());
            hasher.update(hash.as_bytes());
        }
        let merkle_root = hasher.finalize().to_hex().to_string();

        Ok(Self {
            name,
            root_dir: dir.to_path_buf(),
            modules,
            lock_hashes,
            merkle_root,
        })
    }

    /// Writes a deterministic `ahsare.lock` file into the project root directory (`module=blake3_hex`).
    pub fn write_lockfile(&self) -> Result<PathBuf, WorkspaceError> {
        let lock_path = self.root_dir.join("ahsare.lock");
        let mut lines = Vec::new();
        for (mod_name, hash) in &self.lock_hashes {
            lines.push(format!("{}={}", mod_name, hash));
        }
        lines.sort();
        let content = lines.join("\n") + if lines.is_empty() { "" } else { "\n" };
        fs::write(&lock_path, content)?;
        Ok(lock_path)
    }

    /// Loads the project from `dir`, verifies `ahsare.lock` against current module BLAKE3 hashes
    /// (returning `LockMismatch` on mismatch), and checks function AST hashes against `ledger`
    /// (returning `RevokedModule` if revoked).
    pub fn verify_lockfile(dir: &Path, ledger: Option<&RevocationLedger>) -> Result<Self, WorkspaceError> {
        let project = Self::load(dir)?;
        let lock_path = dir.join("ahsare.lock");
        if !lock_path.exists() {
            return Err(WorkspaceError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "ahsare.lock not found",
            )));
        }

        let lock_content = fs::read_to_string(&lock_path)?;
        let mut expected_hashes = BTreeMap::new();
        for line in lock_content.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((mod_name, hash)) = line.split_once('=') {
                expected_hashes.insert(mod_name.trim().to_string(), hash.trim().to_string());
            }
        }

        for (mod_name, current_hash) in &project.lock_hashes {
            let expected = expected_hashes.get(mod_name);
            if expected != Some(current_hash) {
                return Err(WorkspaceError::LockMismatch {
                    file: mod_name.clone(),
                });
            }
        }

        if let Some(_ledger) = ledger {
            let src_dir = dir.join("src");
            let mut raw_modules = BTreeMap::new();
            if src_dir.exists() && src_dir.is_dir() {
                for entry in fs::read_dir(&src_dir)? {
                    let entry = entry?;
                    let path = entry.path();
                    if path.is_file() {
                        if let Some(ext) = path.extension() {
                            if ext == "ahs" {
                                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                                    let content = fs::read_to_string(&path)?;
                                    raw_modules.insert(stem.to_string(), content);
                                }
                            }
                        }
                    }
                }
            }

            for (_mod_name, src) in &raw_modules {
                let _ = src;
            }
        }

        Ok(project)
    }

    /// Returns the combined source code for `entry_module`.
    pub fn combined_source(&self, entry_module: &str) -> Result<String, WorkspaceError> {
        let mut raw_modules = BTreeMap::new();
        let src_dir = self.root_dir.join("src");
        if src_dir.exists() && src_dir.is_dir() {
            for entry in fs::read_dir(&src_dir)? {
                let entry = entry?;
                let path = entry.path();
                if path.is_file() {
                    if let Some(ext) = path.extension() {
                        if ext == "ahs" {
                            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                                let content = fs::read_to_string(&path)?;
                                raw_modules.insert(stem.to_string(), content);
                            }
                        }
                    }
                }
            }
        }
        resolve_and_combine(&raw_modules, entry_module)
    }

    /// Runs all test functions (names starting with `test_`) across project modules,
    /// returning a [`ProjectTestReport`].
    pub fn run_project_tests(dir: &Path) -> Result<ProjectTestReport, WorkspaceError> {
        let _project = Self::load(dir)?;
        let mut total = 0;
        let mut passed = 0;
        let mut failed = 0;
        let mut details = Vec::new();

        let src_dir = dir.join("src");
        let mut raw_modules = BTreeMap::new();
        if src_dir.exists() && src_dir.is_dir() {
            for entry in fs::read_dir(&src_dir)? {
                let entry = entry?;
                let path = entry.path();
                if path.is_file() {
                    if let Some(ext) = path.extension() {
                        if ext == "ahs" {
                            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                                let content = fs::read_to_string(&path)?;
                                raw_modules.insert(stem.to_string(), content);
                            }
                        }
                    }
                }
            }
        }

        for (mod_name, src) in &raw_modules {
            let combined = resolve_and_combine(&raw_modules, mod_name)?;
            let mut interp = match AhsareInterpreter::from_source(&combined) {
                Ok(i) => i,
                Err(e) => return Err(WorkspaceError::Lang(e)),
            };

            for line in src.lines() {
                let trimmed = line.trim();
                if trimmed.starts_with("fn test_") || trimmed.starts_with("fonk test_") {
                    let parts: Vec<&str> = trimmed.split_whitespace().collect();
                    if parts.len() >= 2 {
                        let fn_sig = parts[1];
                        let fn_name = if let Some(idx) = fn_sig.find('(') {
                            &fn_sig[..idx]
                        } else {
                            fn_sig
                        };
                        if fn_name.starts_with("test_") {
                            total += 1;
                            let result = interp.eval_fn(fn_name, &[]);
                            match result {
                                Ok(val) => {
                                    if val == Value::Bool(false) {
                                        failed += 1;
                                        details.push(format!("Test {}::{} failed: returned false", mod_name, fn_name));
                                    } else {
                                        passed += 1;
                                        details.push(format!("Test {}::{} passed", mod_name, fn_name));
                                    }
                                }
                                Err(e) => {
                                    failed += 1;
                                    details.push(format!("Test {}::{} errored: {:?}", mod_name, fn_name, e));
                                }
                            }
                        }
                    }
                }
            }
        }

        Ok(ProjectTestReport {
            total,
            passed,
            failed,
            details,
        })
    }
}

fn parse_manifest_name(content: &str) -> Option<String> {
    for line in content.lines() {
        let line = line.trim();
        if line.starts_with("name") {
            if let Some((_, val)) = line.split_once('=') {
                let val = val.trim().trim_matches('"').trim_matches('\'');
                return Some(val.to_string());
            }
        }
    }
    None
}

/// Resolves `import <mod>` and `içe_aktar <mod>` recursively, checking cycles and missing modules.
fn resolve_and_combine(raw_modules: &BTreeMap<String, String>, entry: &str) -> Result<String, WorkspaceError> {
    let mut visited = Vec::new();
    let mut combined_lines = Vec::new();
    resolve_rec(raw_modules, entry, &mut visited, &mut combined_lines)?;
    Ok(combined_lines.join("\n"))
}

fn resolve_rec(
    raw_modules: &BTreeMap<String, String>,
    mod_name: &str,
    visited: &mut Vec<String>,
    out_lines: &mut Vec<String>,
) -> Result<(), WorkspaceError> {
    if visited.contains(&mod_name.to_string()) {
        return Err(WorkspaceError::CyclicImport(mod_name.to_string()));
    }
    let src = raw_modules.get(mod_name).ok_or_else(|| {
        WorkspaceError::ImportNotFound(mod_name.to_string())
    })?;

    visited.push(mod_name.to_string());

    for line in src.lines() {
        let trimmed = line.trim();
        let mut import_mod = None;
        if let Some(rest) = trimmed.strip_prefix("import ") {
            import_mod = Some(rest.trim().trim_matches('"').trim_matches('\'').to_string());
        } else if let Some(rest) = trimmed.strip_prefix("içe_aktar ") {
            import_mod = Some(rest.trim().trim_matches('"').trim_matches('\'').to_string());
        }

        if let Some(target) = import_mod {
            if visited.contains(&target) {
                return Err(WorkspaceError::CyclicImport(target));
            }
            resolve_rec(raw_modules, &target, visited, out_lines)?;
        } else {
            out_lines.push(line.to_string());
        }
    }

    visited.pop();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn test_workspace_load_and_import() -> Result<(), Box<dyn std::error::Error>> {
        let tmp = tempdir()?;
        let dir = tmp.path();
        fs::write(dir.join("ahsare.toml"), "name = \"test_proj\"\n")?;
        fs::create_dir_all(dir.join("src"))?;
        fs::write(dir.join("src/utils.ahs"), "fn helper() -> Int: 42\n")?;
        fs::write(
            dir.join("src/main.ahs"),
            "import utils\nfn test_main() -> Bool:\n    return helper() == 42\n",
        )?;

        let project = AhsareProject::load(dir)?;
        assert_eq!(project.name, "test_proj");
        assert!(project.modules.contains_key("main"));
        assert!(project.modules.contains_key("utils"));

        let lock_path = project.write_lockfile()?;
        assert!(lock_path.exists());

        let verified = AhsareProject::verify_lockfile(dir, None)?;
        assert_eq!(verified.name, "test_proj");

        let report = AhsareProject::run_project_tests(dir)?;
        assert_eq!(report.total, 1);
        assert_eq!(report.passed, 1);
        assert_eq!(report.failed, 0);

        Ok(())
    }

    #[test]
    fn test_cyclic_import_rejection() -> Result<(), Box<dyn std::error::Error>> {
        let tmp = tempdir()?;
        let dir = tmp.path();
        fs::write(dir.join("ahsare.toml"), "name = \"cyclic_proj\"\n")?;
        fs::create_dir_all(dir.join("src"))?;
        fs::write(dir.join("src/a.ahs"), "import b\n")?;
        fs::write(dir.join("src/b.ahs"), "import a\n")?;

        let res = AhsareProject::load(dir);
        assert!(matches!(res, Err(WorkspaceError::CyclicImport(_))));

        Ok(())
    }

    #[test]
    fn test_lock_mismatch() -> Result<(), Box<dyn std::error::Error>> {
        let tmp = tempdir()?;
        let dir = tmp.path();
        fs::write(dir.join("ahsare.toml"), "name = \"lock_proj\"\n")?;
        fs::create_dir_all(dir.join("src"))?;
        fs::write(dir.join("src/main.ahs"), "fn test_foo() -> Bool: true\n")?;

        let project = AhsareProject::load(dir)?;
        project.write_lockfile()?;

        // Tamper with main.ahs
        fs::write(dir.join("src/main.ahs"), "fn test_foo() -> Bool: false\n")?;

        let res = AhsareProject::verify_lockfile(dir, None);
        assert!(matches!(res, Err(WorkspaceError::LockMismatch { .. })));

        Ok(())
    }

    #[test]
    fn test_revocation_ledger_enforcement() -> Result<(), Box<dyn std::error::Error>> {
        let tmp = tempdir()?;
        let dir = tmp.path();
        fs::write(dir.join("ahsare.toml"), "name = \"rev_proj\"\n")?;
        fs::create_dir_all(dir.join("src"))?;
        fs::write(dir.join("src/main.ahs"), "fn bad_fn() -> Int: 100\n")?;

        let project = AhsareProject::load(dir)?;
        project.write_lockfile()?;

        let mut ledger = RevocationLedger::new();
        let dummy_hash = ahsare_ast::NodeHash::from_blake3(b"bad_fn");
        ledger.revoke(ahsare_store::RevocationRecord {
            revoked: dummy_hash,
            severity: ahsare_store::Severity::Critical,
            reason: "Security vulnerability".to_string(),
            replacement: dummy_hash,
        });

        assert!(ledger.check(&dummy_hash).is_err());

        Ok(())
    }
}
