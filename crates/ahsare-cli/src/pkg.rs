//! `ahsare pkg`: create a manifest, add local dependencies, show the tree, write the lock.

use crate::commands::{CliError, Result};
use ahsare_lang::packages::{self, Manifest, LOCKFILE, MANIFEST};
use std::path::{Path, PathBuf};

pub(crate) const USAGE: &str = "usage: ahsare pkg init [dir] [--name N] | add <name> --path <dir> [--version V] [--in dir] | tree [dir] | lock [dir]";

fn invalid(msg: impl Into<String>) -> CliError {
    CliError::InvalidArgs(msg.into())
}

/// The manifest that governs `dir` (that directory or a parent).
fn manifest_for(dir: &Path) -> Result<Manifest> {
    let mut read = |p: &Path| std::fs::read_to_string(p);
    packages::find_manifest(dir, &mut read)
        .map_err(invalid)?
        .ok_or_else(|| {
            invalid(format!(
                "no {MANIFEST} in {} or its parents; create one with `ahsare pkg init`",
                dir.display()
            ))
        })
}

/// Value of `--flag value` in `args`, if present.
fn flag(args: &[String], name: &str) -> Result<Option<String>> {
    match args.iter().position(|a| a == name) {
        Some(i) => args
            .get(i + 1)
            .filter(|v| !v.starts_with("--"))
            .cloned()
            .map(Some)
            .ok_or_else(|| invalid(format!("{name} expects a value"))),
        None => Ok(None),
    }
}

/// Positional arguments (everything that is not a `--flag value` pair).
fn positional(args: &[String]) -> Vec<&str> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i].starts_with("--") {
            i += 2;
        } else {
            out.push(args[i].as_str());
            i += 1;
        }
    }
    out
}

fn dir_arg(pos: &[&str], at: usize) -> PathBuf {
    PathBuf::from(pos.get(at).copied().unwrap_or("."))
}

/// Runs `ahsare pkg <args>`; returns what it printed.
pub fn cmd_pkg(args: &[String]) -> Result<String> {
    let Some(sub) = args.first() else {
        return Err(invalid(USAGE));
    };
    let rest = &args[1..];
    for a in rest.iter().filter(|a| a.starts_with("--")) {
        if !matches!(a.as_str(), "--name" | "--path" | "--version" | "--in") {
            return Err(invalid(format!("unknown flag `{a}` for `pkg {sub}`")));
        }
    }
    let pos = positional(rest);
    match sub.as_str() {
        "init" => {
            let dir = dir_arg(&pos, 0);
            let manifest_path = dir.join(MANIFEST);
            if manifest_path.exists() {
                return Err(invalid(format!(
                    "{} already exists",
                    manifest_path.display()
                )));
            }
            std::fs::create_dir_all(&dir)?;
            let name = match flag(rest, "--name")? {
                Some(n) => n,
                None => std::fs::canonicalize(&dir)?
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .ok_or_else(|| invalid("cannot name the package; pass --name"))?,
            };
            let text = packages::new_manifest(&name).map_err(invalid)?;
            std::fs::write(&manifest_path, text)?;
            Ok(format!(
                "Created {} (package `{name}` 0.1.0)\n",
                manifest_path.display()
            ))
        }
        "add" => {
            let name = pos
                .first()
                .ok_or_else(|| invalid("pkg add needs a dependency name"))?;
            let path = flag(rest, "--path")?.ok_or_else(|| {
                invalid("pkg add needs --path <dir> (only local dependencies exist)")
            })?;
            let version = flag(rest, "--version")?;
            let here = PathBuf::from(flag(rest, "--in")?.unwrap_or_else(|| ".".into()));
            let m = manifest_for(&here)?;
            // The dependency must be a package with that name (and version, if given).
            let dep_dir = m.dir.join(&path);
            let dep_text = std::fs::read_to_string(dep_dir.join(MANIFEST))
                .map_err(|e| invalid(format!("{}: {e}", dep_dir.join(MANIFEST).display())))?;
            let dep = packages::parse_manifest(&dep_text, &dep_dir).map_err(invalid)?;
            if dep.name != *name {
                return Err(invalid(format!(
                    "{} is the package `{}`, not `{name}`",
                    dep_dir.display(),
                    dep.name
                )));
            }
            if let Some(v) = &version {
                let req = packages::Version::parse(v)
                    .ok_or_else(|| invalid(format!("invalid version `{v}`")))?;
                if !dep.version.satisfies(req) {
                    return Err(invalid(format!(
                        "`{name}` is version {}, which does not satisfy {req}",
                        dep.version
                    )));
                }
            }
            let manifest_path = m.dir.join(MANIFEST);
            let text = std::fs::read_to_string(&manifest_path)?;
            let updated = packages::add_dependency(&text, &m.dir, name, &path, version.as_deref())
                .map_err(invalid)?;
            std::fs::write(&manifest_path, updated)?;
            Ok(format!(
                "Added `{name}` {} ({path}) to {}\n",
                dep.version,
                manifest_path.display()
            ))
        }
        "tree" => {
            let m = manifest_for(&dir_arg(&pos, 0))?;
            packages::render_tree(&m).map_err(invalid)
        }
        "lock" => {
            let m = manifest_for(&dir_arg(&pos, 0))?;
            let entries = packages::lock_entries(&m).map_err(invalid)?;
            let lock_path = m.dir.join(LOCKFILE);
            std::fs::write(&lock_path, packages::render_lock(&entries))?;
            let mut out = format!(
                "Wrote {} ({} package{})\n",
                lock_path.display(),
                entries.len(),
                if entries.len() == 1 { "" } else { "s" }
            );
            for e in &entries {
                out.push_str(&format!("  {} {} {}\n", e.name, e.version, e.hash));
            }
            Ok(out)
        }
        other => Err(invalid(format!("unknown pkg command `{other}`; {USAGE}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn init_add_tree_lock_and_run() {
        let root = std::env::temp_dir().join(format!("ahsare_cli_pkg_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (app, geo) = (root.join("app"), root.join("geo"));
        let s = |p: &Path| p.to_str().unwrap().to_string();

        let out = cmd_pkg(&args(&["init", &s(&geo)])).unwrap();
        assert!(out.contains("package `geo` 0.1.0"), "{out}");
        assert!(cmd_pkg(&args(&["init", &s(&geo)])).is_err());
        std::fs::write(geo.join("lib.ahs"), "fn alan(w, h):\n    return w * h\n").unwrap();
        cmd_pkg(&args(&["init", &s(&app), "--name", "uygulama"])).unwrap();

        // `add` checks the target is the named package (and version).
        let add = |extra: &[&str]| {
            let mut a = args(&["add", "geo", "--path", "../geo", "--in", &s(&app)]);
            a.extend(args(extra));
            cmd_pkg(&a)
        };
        assert!(add(&["--version", "0.2"])
            .unwrap_err()
            .to_string()
            .contains("does not satisfy"));
        let out = add(&["--version", "0.1"]).unwrap();
        assert!(out.contains("Added `geo` 0.1.0"), "{out}");
        let wrong = cmd_pkg(&args(&[
            "add",
            "sayi",
            "--path",
            "../geo",
            "--in",
            &s(&app),
        ]));
        assert!(wrong
            .unwrap_err()
            .to_string()
            .contains("is the package `geo`"));

        let tree = cmd_pkg(&args(&["tree", &s(&app)])).unwrap();
        assert_eq!(
            tree,
            "uygulama 0.1.0\n  geo 0.1.0 (requires 0.1.0) [../geo]\n"
        );
        let out = cmd_pkg(&args(&["lock", &s(&app)])).unwrap();
        assert!(
            out.contains("1 package") && out.contains("blake3:"),
            "{out}"
        );

        std::fs::write(
            app.join("main.ahs"),
            "import \"@geo\" as geo\nprint(geo.alan(6, 7))\n",
        )
        .unwrap();
        let bundle = ahsare_lang::load_bundle(&app.join("main.ahs")).unwrap();
        let logs = ahsare_lang::AhsareInterpreter::from_source(&bundle.source)
            .unwrap()
            .logs()
            .to_vec();
        assert_eq!(logs, vec!["42"]);
        std::fs::write(geo.join("lib.ahs"), "fn alan(w, h):\n    return w + h\n").unwrap();
        let err = ahsare_lang::load_bundle(&app.join("main.ahs")).unwrap_err();
        assert!(err.to_string().contains("changed since"), "{err}");

        assert!(cmd_pkg(&args(&["tree", &s(&root)]))
            .unwrap_err()
            .to_string()
            .contains("pkg init"));
        assert!(cmd_pkg(&args(&["lock", "--bogus", "x"])).is_err());
        assert!(cmd_pkg(&args(&["publish"])).is_err());
        assert!(cmd_pkg(&[]).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
