//! Packages: `ahsare.toml` manifests, `@name` imports and `ahsare.lock`.
//!
//! A package is a directory with an `ahsare.toml`:
//!
//! ```toml
//! [package]
//! name = "geo"
//! version = "0.1.0"
//! lib = "lib.ahs"        # what `import "@geo"` loads (default `lib.ahs`)
//!
//! [dependencies]
//! sayi = { path = "../sayi", version = "0.2" }
//! ```
//!
//! `import "@sayi"` loads the dependency's `lib` file and `import "@sayi/vektor"` its
//! `vektor.ahs`. The dependency must be listed in the manifest nearest to the importing file,
//! so every package resolves its own dependencies. Only local `path` dependencies exist (there
//! is no registry and nothing is downloaded); `version`, when given, must be compatible with
//! the dependency's own version (same major version, or same minor for `0.x`, and not older).
//!
//! `ahsare.lock`, next to the program's manifest, records a BLAKE3 hash of every package's
//! `.ahs` files and manifest. When it exists, loading a program refuses a package whose
//! contents changed since the lock was written, or one the lock does not list.

use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Manifest file name.
pub const MANIFEST: &str = "ahsare.toml";
/// Lock file name.
pub const LOCKFILE: &str = "ahsare.lock";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawManifest {
    package: RawPackage,
    #[serde(default)]
    dependencies: BTreeMap<String, RawDependency>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPackage {
    name: String,
    version: String,
    lib: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawDependency {
    path: String,
    version: Option<String>,
}

/// A parsed `ahsare.toml`.
#[derive(Clone, Debug, PartialEq)]
pub struct Manifest {
    /// Directory holding the manifest (the package root).
    pub dir: PathBuf,
    /// Package name (letters, digits, `_`, `-`).
    pub name: String,
    /// `MAJOR.MINOR.PATCH`.
    pub version: Version,
    /// File `import "@name"` loads, relative to `dir`.
    pub lib: String,
    /// Dependencies by name.
    pub dependencies: BTreeMap<String, Dependency>,
}

/// One `[dependencies]` entry.
#[derive(Clone, Debug, PartialEq)]
pub struct Dependency {
    /// Directory of the dependency, relative to the manifest's directory.
    pub path: String,
    /// Required version, if any.
    pub version: Option<Version>,
}

/// A `MAJOR.MINOR.PATCH` version (missing parts are 0 in requirements).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u64, pub u64, pub u64);

impl Version {
    /// Parses `1`, `1.2` or `1.2.3`.
    pub fn parse(s: &str) -> Option<Self> {
        let parts: Vec<&str> = s.trim().split('.').collect();
        if parts.is_empty() || parts.len() > 3 {
            return None;
        }
        let mut n = [0u64; 3];
        for (slot, p) in n.iter_mut().zip(&parts) {
            if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            *slot = p.parse().ok()?;
        }
        Some(Version(n[0], n[1], n[2]))
    }

    /// `true` when a package at version `self` satisfies the requirement `req`: not older,
    /// and the same major version (the same minor for `0.x`).
    pub fn satisfies(self, req: Version) -> bool {
        let compatible = if req.0 == 0 {
            self.0 == 0 && self.1 == req.1
        } else {
            self.0 == req.0
        };
        compatible && self >= req
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
}

/// Parses manifest `text` found in directory `dir`.
pub fn parse_manifest(text: &str, dir: &Path) -> Result<Manifest, String> {
    let raw: RawManifest = toml::from_str(text).map_err(|e| e.to_string().trim().to_string())?;
    if !valid_name(&raw.package.name) {
        return Err(format!(
            "invalid package name `{}` (use letters, digits, `_` or `-`)",
            raw.package.name
        ));
    }
    let version = Version::parse(&raw.package.version).ok_or_else(|| {
        format!(
            "invalid version `{}` (expected MAJOR.MINOR.PATCH)",
            raw.package.version
        )
    })?;
    let lib = raw.package.lib.unwrap_or_else(|| "lib.ahs".to_string());
    let mut dependencies = BTreeMap::new();
    for (name, dep) in raw.dependencies {
        if !valid_name(&name) {
            return Err(format!("invalid dependency name `{name}`"));
        }
        let version = match &dep.version {
            Some(v) => Some(
                Version::parse(v)
                    .ok_or_else(|| format!("dependency `{name}`: invalid version `{v}`"))?,
            ),
            None => None,
        };
        dependencies.insert(
            name,
            Dependency {
                path: dep.path,
                version,
            },
        );
    }
    Ok(Manifest {
        dir: dir.to_path_buf(),
        name: raw.package.name,
        version,
        lib,
        dependencies,
    })
}

/// File reader used by the module loader (the filesystem, or memory in tests).
pub type Reader<'a> = dyn FnMut(&Path) -> std::io::Result<String> + 'a;

/// The manifest nearest to `dir` (that directory or a parent), if any.
pub fn find_manifest(dir: &Path, read: &mut Reader<'_>) -> Result<Option<Manifest>, String> {
    for d in dir.ancestors() {
        let candidate = d.join(MANIFEST);
        if let Ok(text) = read(&candidate) {
            return parse_manifest(&text, d)
                .map(Some)
                .map_err(|e| format!("{}: {e}", candidate.display()));
        }
    }
    Ok(None)
}

/// A package one program uses.
#[derive(Clone, Debug, PartialEq)]
pub struct UsedPackage {
    /// Package name.
    pub name: String,
    /// Its version.
    pub version: Version,
    /// Its root directory.
    pub dir: PathBuf,
}

/// Resolves `@name` / `@name/sub/file` imported from a file in `from_dir`: the file to load
/// and the package it belongs to.
pub fn resolve_import(
    target: &str,
    from_dir: &Path,
    read: &mut Reader<'_>,
) -> Result<(PathBuf, UsedPackage), String> {
    let spec = target.strip_prefix('@').unwrap_or(target);
    let (name, rest) = match spec.split_once('/') {
        Some((n, r)) => (n, Some(r)),
        None => (spec, None),
    };
    if !valid_name(name) {
        return Err(format!("invalid package name in \"{target}\""));
    }
    let manifest = find_manifest(from_dir, read)?.ok_or_else(|| {
        format!("\"{target}\" needs an {MANIFEST} listing `{name}` under [dependencies]")
    })?;
    let dep = manifest.dependencies.get(name).ok_or_else(|| {
        format!(
            "package `{name}` is not a dependency of `{}` ({})",
            manifest.name,
            manifest.dir.join(MANIFEST).display()
        )
    })?;
    let root = crate::modules::normalize(&manifest.dir.join(&dep.path));
    let dep_manifest_path = root.join(MANIFEST);
    let text = read(&dep_manifest_path).map_err(|e| {
        format!(
            "dependency `{name}`: cannot read {}: {e}",
            dep_manifest_path.display()
        )
    })?;
    let dm = parse_manifest(&text, &root)
        .map_err(|e| format!("{}: {e}", dep_manifest_path.display()))?;
    if dm.name != name {
        return Err(format!(
            "dependency `{name}` points to {}, which is the package `{}`",
            root.display(),
            dm.name
        ));
    }
    if let Some(req) = dep.version {
        if !dm.version.satisfies(req) {
            return Err(format!(
                "dependency `{name}` requires version {req}, but {} is {}",
                root.display(),
                dm.version
            ));
        }
    }
    let file = match rest {
        None => root.join(&dm.lib),
        Some(r) if r.is_empty() || r.split('/').any(|c| c == ".." || c.is_empty()) => {
            return Err(format!(
                "invalid path in \"{target}\" (use `@{name}/dir/file`, without `..`)"
            ));
        }
        Some(r) => root.join(r),
    };
    let file = if file.extension().is_none() {
        file.with_extension("ahs")
    } else {
        file
    };
    Ok((
        file,
        UsedPackage {
            name: dm.name,
            version: dm.version,
            dir: root,
        },
    ))
}

/// BLAKE3 hash (`blake3:<hex>`) of a package's manifest and `.ahs` files: their `/`-separated
/// relative paths and contents, in sorted order. Hidden directories are skipped.
pub fn package_hash(dir: &Path) -> std::io::Result<String> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) -> std::io::Result<()> {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let ty = entry.file_type()?;
            if ty.is_dir() {
                // A nested package is hashed as its own package.
                if !path.join(MANIFEST).exists() {
                    walk(root, &path, out)?;
                }
            } else if ty.is_file() && (name.ends_with(".ahs") || (dir == root && name == MANIFEST))
            {
                let rel = path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().to_string())
                    .collect::<Vec<_>>()
                    .join("/");
                out.push((rel, path));
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    walk(dir, dir, &mut files)?;
    files.sort();
    let mut h = blake3::Hasher::new();
    for (rel, path) in files {
        let bytes = std::fs::read(&path)?;
        // Line endings do not change the hash (a checkout on Windows matches one on Linux).
        let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
        h.update(rel.as_bytes());
        h.update(&[0]);
        h.update(&(text.len() as u64).to_le_bytes());
        h.update(text.as_bytes());
    }
    Ok(format!("blake3:{}", h.finalize().to_hex()))
}

/// One `[[package]]` entry of `ahsare.lock`.
#[derive(Clone, Debug, PartialEq)]
pub struct LockedPackage {
    /// Package name.
    pub name: String,
    /// Version when locked.
    pub version: Version,
    /// Directory relative to the lock file, `/`-separated.
    pub path: String,
    /// [`package_hash`] when locked.
    pub hash: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLock {
    version: u32,
    #[serde(default)]
    package: Vec<RawLocked>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLocked {
    name: String,
    version: String,
    path: String,
    hash: String,
}

fn rel_path(from: &Path, to: &Path) -> String {
    let (from, to) = (
        crate::modules::normalize(from),
        crate::modules::normalize(to),
    );
    let from: Vec<_> = from.components().collect();
    let to: Vec<_> = to.components().collect();
    let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut parts: Vec<String> =
        std::iter::repeat_n("..".to_string(), from.len() - common).collect();
    parts.extend(
        to[common..]
            .iter()
            .map(|c| c.as_os_str().to_string_lossy().to_string()),
    );
    if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    }
}

/// Every package `root` depends on, transitively, by name. Two different directories with
/// the same package name are an error.
pub fn all_dependencies(root: &Manifest) -> Result<Vec<Manifest>, String> {
    let mut found: BTreeMap<String, Manifest> = BTreeMap::new();
    let mut stack = vec![root.clone()];
    let mut read = |p: &Path| std::fs::read_to_string(p);
    while let Some(m) = stack.pop() {
        for name in m.dependencies.keys() {
            let (_, used) = resolve_import(&format!("@{name}"), &m.dir, &mut read)?;
            if let Some(prev) = found.get(name) {
                if crate::modules::normalize(&prev.dir) != crate::modules::normalize(&used.dir) {
                    return Err(format!(
                        "two different packages are named `{name}`: {} and {}",
                        prev.dir.display(),
                        used.dir.display()
                    ));
                }
                continue;
            }
            let text = std::fs::read_to_string(used.dir.join(MANIFEST))
                .map_err(|e| format!("{}: {e}", used.dir.display()))?;
            let dm = parse_manifest(&text, &used.dir)?;
            found.insert(name.clone(), dm.clone());
            stack.push(dm);
        }
    }
    Ok(found.into_values().collect())
}

/// Lock entries for every dependency of the package in `dir`.
pub fn lock_entries(root: &Manifest) -> Result<Vec<LockedPackage>, String> {
    all_dependencies(root)?
        .into_iter()
        .map(|m| {
            Ok(LockedPackage {
                hash: package_hash(&m.dir).map_err(|e| format!("{}: {e}", m.dir.display()))?,
                path: rel_path(&root.dir, &m.dir),
                name: m.name,
                version: m.version,
            })
        })
        .collect()
}

/// Text of an `ahsare.lock` holding `entries`.
pub fn render_lock(entries: &[LockedPackage]) -> String {
    let mut out = String::from(
        "# Written by `ahsare pkg lock`. Loading refuses packages that changed since.\nversion = 1\n",
    );
    for e in entries {
        let q = |s: &str| toml_string(s);
        out.push_str(&format!(
            "\n[[package]]\nname = {}\nversion = {}\npath = {}\nhash = {}\n",
            q(&e.name),
            q(&e.version.to_string()),
            q(&e.path),
            q(&e.hash)
        ));
    }
    out
}

/// A TOML basic string.
pub fn toml_string(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Parses an `ahsare.lock`.
pub fn parse_lock(text: &str) -> Result<Vec<LockedPackage>, String> {
    let raw: RawLock = toml::from_str(text).map_err(|e| e.to_string().trim().to_string())?;
    if raw.version != 1 {
        return Err(format!("unsupported lock file version {}", raw.version));
    }
    raw.package
        .into_iter()
        .map(|p| {
            Ok(LockedPackage {
                version: Version::parse(&p.version)
                    .ok_or_else(|| format!("invalid version `{}` for `{}`", p.version, p.name))?,
                name: p.name,
                path: p.path,
                hash: p.hash,
            })
        })
        .collect()
}

/// Checks the packages a program used against the `ahsare.lock` next to `root`'s manifest,
/// if there is one.
pub fn verify_lock(root: &Manifest, used: &[UsedPackage]) -> Result<(), String> {
    let lock_path = root.dir.join(LOCKFILE);
    let Ok(text) = std::fs::read_to_string(&lock_path) else {
        return Ok(());
    };
    let locked = parse_lock(&text).map_err(|e| format!("{}: {e}", lock_path.display()))?;
    for p in used {
        let Some(l) = locked.iter().find(|l| l.name == p.name) else {
            return Err(format!(
                "package `{}` is not in {}; run `ahsare pkg lock`",
                p.name,
                lock_path.display()
            ));
        };
        let hash = package_hash(&p.dir).map_err(|e| format!("{}: {e}", p.dir.display()))?;
        if hash != l.hash || l.version != p.version {
            return Err(format!(
                "package `{}` ({}) changed since {} was written; check the change and run `ahsare pkg lock` to accept it",
                p.name,
                p.dir.display(),
                lock_path.display()
            ));
        }
    }
    Ok(())
}

/// Dependency tree of `root`, one package per line, indented by depth.
pub fn render_tree(root: &Manifest) -> Result<String, String> {
    fn go(
        m: &Manifest,
        depth: usize,
        path: &mut Vec<String>,
        out: &mut String,
    ) -> Result<(), String> {
        let mut read = |p: &Path| std::fs::read_to_string(p);
        for (name, dep) in &m.dependencies {
            let (_, used) = resolve_import(&format!("@{name}"), &m.dir, &mut read)?;
            let req = dep
                .version
                .map(|v| format!(" (requires {v})"))
                .unwrap_or_default();
            out.push_str(&format!(
                "{}{name} {}{req} [{}]",
                "  ".repeat(depth),
                used.version,
                dep.path
            ));
            if path.contains(name) {
                out.push_str(" (cycle)\n");
                continue;
            }
            out.push('\n');
            let text = std::fs::read_to_string(used.dir.join(MANIFEST))
                .map_err(|e| format!("{}: {e}", used.dir.display()))?;
            let dm = parse_manifest(&text, &used.dir)?;
            path.push(name.clone());
            go(&dm, depth + 1, path, out)?;
            path.pop();
        }
        Ok(())
    }
    let mut out = format!("{} {}\n", root.name, root.version);
    go(root, 1, &mut vec![root.name.clone()], &mut out)?;
    Ok(out)
}

/// Manifest text for a new package.
pub fn new_manifest(name: &str) -> Result<String, String> {
    if !valid_name(name) {
        return Err(format!(
            "invalid package name `{name}` (use letters, digits, `_` or `-`)"
        ));
    }
    Ok(format!(
        "[package]\nname = {}\nversion = \"0.1.0\"\nlib = \"lib.ahs\"\n\n[dependencies]\n",
        toml_string(name)
    ))
}

/// `manifest_text` with dependency `name = { path = ... }` added (or replaced), keeping the
/// rest of the file (comments included) as it is.
pub fn add_dependency(
    manifest_text: &str,
    dir: &Path,
    name: &str,
    path: &str,
    version: Option<&str>,
) -> Result<String, String> {
    if !valid_name(name) {
        return Err(format!("invalid dependency name `{name}`"));
    }
    parse_manifest(manifest_text, dir)?;
    let entry = match version {
        Some(v) => format!(
            "{name} = {{ path = {}, version = {} }}",
            toml_string(path),
            toml_string(v)
        ),
        None => format!("{name} = {{ path = {} }}", toml_string(path)),
    };
    let mut lines: Vec<String> = manifest_text.lines().map(str::to_string).collect();
    let header = lines.iter().position(|l| l.trim() == "[dependencies]");
    match header {
        Some(h) => {
            let end = lines[h + 1..]
                .iter()
                .position(|l| l.trim_start().starts_with('['))
                .map_or(lines.len(), |p| h + 1 + p);
            let existing = (h + 1..end).find(|&i| {
                let l = lines[i].trim_start();
                l.strip_prefix(name)
                    .is_some_and(|r| r.trim_start().starts_with('='))
            });
            match existing {
                Some(i) => lines[i] = entry,
                None => {
                    // After the last non-blank line of the section.
                    let mut at = end;
                    while at > h + 1 && lines[at - 1].trim().is_empty() {
                        at -= 1;
                    }
                    lines.insert(at, entry);
                }
            }
        }
        None => {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push("[dependencies]".into());
            lines.push(entry);
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    parse_manifest(&out, dir)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_parse_and_match_like_caret_requirements() {
        let v = |s| Version::parse(s).unwrap();
        assert_eq!(v("1.2"), Version(1, 2, 0));
        assert!(Version::parse("1.x").is_none() && Version::parse("").is_none());
        assert!(Version::parse("1.2.3.4").is_none());
        assert!(v("1.4.0").satisfies(v("1.2")));
        assert!(!v("2.0.0").satisfies(v("1.2")));
        assert!(!v("1.1.9").satisfies(v("1.2")));
        assert!(v("0.2.5").satisfies(v("0.2.1")));
        assert!(!v("0.3.0").satisfies(v("0.2")));
    }

    #[test]
    fn manifests_are_validated() {
        let dir = Path::new("p");
        let m = parse_manifest(
            "[package]\nname = \"geo\"\nversion = \"0.1.0\"\n[dependencies]\nsayi = { path = \"../sayi\", version = \"1.2\" }\n",
            dir,
        )
        .unwrap();
        assert_eq!(m.lib, "lib.ahs");
        assert_eq!(m.dependencies["sayi"].version, Some(Version(1, 2, 0)));
        for (bad, want) in [
            ("[package]\nname = \"a b\"\nversion = \"1.0.0\"\n", "invalid package name"),
            ("[package]\nname = \"a\"\nversion = \"one\"\n", "invalid version"),
            ("[package]\nname = \"a\"\nversion = \"1.0.0\"\nauthor = \"x\"\n", "unknown field"),
            ("[package]\nname = \"a\"\nversion = \"1.0.0\"\n[dependencies]\nb = { git = \"x\" }\n", "unknown field"),
        ] {
            let e = parse_manifest(bad, dir).unwrap_err();
            assert!(e.contains(want), "{bad:?}: {e}");
        }
    }

    #[test]
    fn adding_a_dependency_keeps_the_rest_of_the_file() {
        let dir = Path::new("p");
        let base = "# my app\n[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n# geometry\ngeo = { path = \"../geo\" }\n\n[extra]\n";
        // `[extra]` is not a manifest section: the edit is refused, nothing is lost.
        assert!(add_dependency(base, dir, "sayi", "../sayi", None).is_err());
        let base = base.replace("\n[extra]\n", "");
        let out = add_dependency(&base, dir, "sayi", "../sayi", Some("0.2")).unwrap();
        assert!(out.starts_with("# my app\n") && out.contains("# geometry\n"));
        let m = parse_manifest(&out, dir).unwrap();
        assert_eq!(m.dependencies.len(), 2);
        let out2 = add_dependency(&out, dir, "geo", "../geo2", None).unwrap();
        assert_eq!(
            parse_manifest(&out2, dir).unwrap().dependencies["geo"].path,
            "../geo2"
        );
        let fresh = add_dependency(
            &new_manifest("x").unwrap().replace("[dependencies]\n", ""),
            dir,
            "geo",
            "g",
            None,
        )
        .unwrap();
        assert_eq!(parse_manifest(&fresh, dir).unwrap().dependencies.len(), 1);
        assert_eq!(toml_string("a\"b\\c\n"), "\"a\\\"b\\\\c\\n\"");
    }

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn run(entry: &Path) -> Result<Vec<String>, String> {
        let bundle = crate::load_bundle(entry).map_err(|e| e.to_string())?;
        crate::AhsareInterpreter::from_source(&bundle.source)
            .map(|i| i.logs().to_vec())
            .map_err(|e| bundle.format_diagnostic(&e))
    }

    #[test]
    fn packages_resolve_their_own_dependencies_and_honour_the_lock() {
        let root = std::env::temp_dir().join(format!("ahsare_pkg_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let app = root.join("app");
        write(
            &app.join(MANIFEST),
            "[package]\nname = \"app\"\nversion = \"1.0.0\"\n\n[dependencies]\ngeo = { path = \"../geo\", version = \"0.1\" }\n",
        );
        write(
            &app.join("src/main.ahs"),
            "import \"@geo\" as geo\nimport \"@geo/ek\" (ikiKat)\nprint(geo.alan(2, 3), ikiKat(4))\n",
        );
        write(
            &root.join("geo").join(MANIFEST),
            "[package]\nname = \"geo\"\nversion = \"0.1.2\"\n[dependencies]\nsayi = { path = \"../vendor/sayi\" }\n",
        );
        write(
            &root.join("geo/lib.ahs"),
            "import \"@sayi\"\nfn alan(w, h):\n    return carp(w, h)\n",
        );
        write(
            &root.join("geo/ek.ahs"),
            "fn ikiKat(x):\n    return x * 2\n",
        );
        let sayi = root.join("vendor/sayi");
        write(
            &sayi.join(MANIFEST),
            "[package]\nname = \"sayi\"\nversion = \"2.0.0\"\nlib = \"src/ana.ahs\"\n",
        );
        write(
            &sayi.join("src/ana.ahs"),
            "fn carp(a, b):\n    return a * b\n",
        );

        let entry = app.join("src/main.ahs");
        assert_eq!(run(&entry).unwrap(), vec!["6 8"]);
        let bundle = crate::load_bundle(&entry).unwrap();
        let files = bundle.files();
        assert!(
            files.contains(&"@geo/lib.ahs") && files.contains(&"@sayi/src/ana.ahs"),
            "{files:?}"
        );
        let names: Vec<&str> = bundle.packages().iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, vec!["geo", "sayi"]);

        let manifest = |dir: &Path| {
            parse_manifest(&std::fs::read_to_string(dir.join(MANIFEST)).unwrap(), dir).unwrap()
        };
        let tree = render_tree(&manifest(&app)).unwrap();
        assert_eq!(
            tree,
            "app 1.0.0\n  geo 0.1.2 (requires 0.1.0) [../geo]\n    sayi 2.0.0 [../vendor/sayi]\n"
        );

        // Lock, then change a dependency: loading refuses until it is locked again.
        let lock = |dir: &Path| {
            let entries = lock_entries(&manifest(dir)).unwrap();
            std::fs::write(dir.join(LOCKFILE), render_lock(&entries)).unwrap();
            entries
        };
        let entries = lock(&app);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[1].path, "../vendor/sayi");
        assert_eq!(parse_lock(&render_lock(&entries)).unwrap(), entries);
        assert!(run(&entry).is_ok());
        write(
            &sayi.join("src/ana.ahs"),
            "fn carp(a, b):\n    return a * b + 1\n",
        );
        let err = run(&entry).unwrap_err();
        assert!(
            err.contains("`sayi`") && err.contains("changed since"),
            "{err}"
        );
        // Line endings alone do not count as a change.
        write(
            &sayi.join("src/ana.ahs"),
            "fn carp(a, b):\r\n    return a * b\r\n",
        );
        assert_eq!(run(&entry).unwrap(), vec!["6 8"]);
        write(
            &sayi.join("src/ana.ahs"),
            "fn carp(a, b):\n    return a * b + 1\n",
        );
        lock(&app);
        assert_eq!(run(&entry).unwrap(), vec!["7 8"]);
        std::fs::write(app.join(LOCKFILE), render_lock(&entries[..1])).unwrap();
        assert!(run(&entry).unwrap_err().contains("not in"));
        std::fs::remove_file(app.join(LOCKFILE)).unwrap();

        // Mistakes name the file and line of the import.
        let cases = [
            ("import \"@yok\"\n", "not a dependency of `app`"),
            ("import \"@geo/../x\"\n", "without `..`"),
            ("import \"@geo/yok\"\n", "cannot import"),
        ];
        for (main, want) in cases {
            write(&entry, main);
            let e = crate::load_bundle(&entry).unwrap_err();
            assert!(e.to_string().contains(want) && e.line == 1, "{main}: {e}");
        }
        write(&entry, "import \"@geo\"\nprint(alan(1, 1))\n");
        assert_eq!(run(&entry).unwrap(), vec!["2"]);
        write(
            &app.join(MANIFEST),
            "[package]\nname = \"app\"\nversion = \"1.0.0\"\n[dependencies]\ngeo = { path = \"../geo\", version = \"0.2\" }\n",
        );
        assert!(run(&entry).unwrap_err().contains("requires version 0.2.0"));
        write(
            &app.join(MANIFEST),
            "[package]\nname = \"app\"\nversion = \"1.0.0\"\n[dependencies]\ngeo = { path = \"../vendor/sayi\" }\n",
        );
        assert!(run(&entry)
            .unwrap_err()
            .contains("which is the package `sayi`"));
        std::fs::remove_file(app.join(MANIFEST)).unwrap();
        assert!(run(&entry).unwrap_err().contains("needs an ahsare.toml"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn relative_paths_between_directories() {
        assert_eq!(rel_path(Path::new("/a/b"), Path::new("/a/c/d")), "../c/d");
        assert_eq!(
            rel_path(Path::new("/a/b"), Path::new("/a/b/vendor/x")),
            "vendor/x"
        );
        assert_eq!(rel_path(Path::new("/a"), Path::new("/a")), ".");
    }
}
