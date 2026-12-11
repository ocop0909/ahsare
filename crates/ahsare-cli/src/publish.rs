//! Safe publication of generated files: input/output aliasing checks and crash-safe,
//! exclusively-created temporary files that are verified and then atomically renamed.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::commands::{CliError, Result};

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Returns `true` when `a` and `b` are the same file on disk (same device and inode on Unix,
/// same canonical path elsewhere). Paths that do not exist are never the same file.
pub(crate) fn same_file(a: &Path, b: &Path) -> bool {
    let (Ok(ma), Ok(mb)) = (std::fs::metadata(a), std::fs::metadata(b)) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ma.dev() == mb.dev() && ma.ino() == mb.ino()
    }
    #[cfg(not(unix))]
    {
        let _ = (ma, mb);
        match (a.canonicalize(), b.canonicalize()) {
            (Ok(ca), Ok(cb)) => ca == cb,
            _ => false,
        }
    }
}

/// Collects every regular file at or below `root` (without following directory symlinks).
fn collect_files(root: &Path, out: &mut Vec<PathBuf>, depth: usize) -> std::io::Result<()> {
    if depth > 16 {
        return Ok(());
    }
    for entry in std::fs::read_dir(root)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            collect_files(&entry.path(), out, depth + 1)?;
        } else {
            out.push(entry.path());
        }
    }
    Ok(())
}

/// Fails if `output` is (a hard link, symlink or alias of) the quantizer's input.
///
/// A single-file input is compared directly; a sharded input (directory or `*index.json`) is
/// compared against the index file and every file in its directory tree, which covers every
/// shard the index can reference.
pub(crate) fn reject_output_aliasing_input(
    input: &Path,
    output: &Path,
    sharded: bool,
) -> Result<()> {
    let mut inputs = vec![input.to_path_buf()];
    if sharded {
        let base = if input.is_dir() {
            input.to_path_buf()
        } else {
            input
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
        };
        collect_files(&base, &mut inputs, 0)?;
    }
    for candidate in &inputs {
        if same_file(candidate, output) {
            return Err(CliError::InvalidArgs(format!(
                "refusing to write '{}': it is the same file as the input '{}'",
                output.display(),
                candidate.display()
            )));
        }
    }
    Ok(())
}

/// Creates a new, uniquely named temporary file next to `target` with exclusive creation,
/// retrying with a fresh suffix when the name is already taken.
pub(crate) fn create_exclusive_temp(target: &Path) -> Result<(File, PathBuf)> {
    let base = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("model.ahsq");
    for _ in 0..128 {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = target.with_file_name(format!(
            ".{base}.tmp-{}-{seq}-{nanos:08x}",
            std::process::id()
        ));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((file, path)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    }
    Err(CliError::InvalidArgs(format!(
        "could not create a unique temporary file next to '{}'",
        target.display()
    )))
}

/// Streams `path` and checks it is byte-identical to `expected` without a second full copy.
fn verify_file_matches(path: &Path, expected: &[u8]) -> Result<()> {
    let mismatch = || {
        CliError::InvalidArgs(
            "AHSQ verification failed: bytes read back from disk differ from what was written"
                .into(),
        )
    };
    let mut file = File::open(path)?;
    if file.metadata()?.len() != expected.len() as u64 {
        return Err(mismatch());
    }
    let mut buf = vec![0u8; 1 << 20];
    let mut offset = 0usize;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        let end = offset.checked_add(n).ok_or_else(mismatch)?;
        if end > expected.len() || buf[..n] != expected[offset..end] {
            return Err(mismatch());
        }
        offset = end;
    }
    if offset != expected.len() {
        return Err(mismatch());
    }
    Ok(())
}

/// Writes `bytes` to a unique temporary file beside `target`, fsyncs it, verifies the bytes
/// that reached the disk, runs `before_publish` (final checks), and only then renames the file
/// over `target`. The temporary file is removed on every error path, so a failed run leaves
/// any previous `target` untouched.
pub(crate) fn publish_verified<F>(target: &Path, bytes: &[u8], before_publish: F) -> Result<()>
where
    F: FnOnce() -> Result<()>,
{
    let (mut file, tmp) = create_exclusive_temp(target)?;
    let result = (|| -> Result<()> {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        verify_file_matches(&tmp, bytes)?;
        before_publish()?;
        std::fs::rename(&tmp, target)?;
        Ok(())
    })();
    if let Err(err) = result {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    #[cfg(unix)]
    if let Some(parent) = target.parent() {
        let dir = if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        };
        if let Ok(d) = File::open(dir) {
            let _ = d.sync_all();
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ahsare_publish_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn output_equal_to_input_is_rejected_including_hard_links() {
        let dir = scratch("alias");
        let input = dir.join("m.safetensors");
        std::fs::write(&input, b"x").unwrap();
        assert!(reject_output_aliasing_input(&input, &input, false).is_err());
        let link = dir.join("link.ahsq");
        std::fs::hard_link(&input, &link).unwrap();
        assert!(reject_output_aliasing_input(&input, &link, false).is_err());
        let other = dir.join("out.ahsq");
        assert!(reject_output_aliasing_input(&input, &other, false).is_ok());
        std::fs::write(&other, b"y").unwrap();
        assert!(reject_output_aliasing_input(&input, &other, false).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sharded_input_rejects_output_equal_to_index_or_any_shard() {
        let dir = scratch("sharded");
        std::fs::write(dir.join("model.safetensors.index.json"), b"{}").unwrap();
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub/shard-1.safetensors"), b"s").unwrap();
        let index = dir.join("model.safetensors.index.json");
        for out in [index.clone(), dir.join("sub/shard-1.safetensors")] {
            assert!(reject_output_aliasing_input(&dir, &out, true).is_err());
            assert!(reject_output_aliasing_input(&index, &out, true).is_err());
        }
        let fresh = dir.join("out.ahsq");
        assert!(reject_output_aliasing_input(&dir, &fresh, true).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn temp_files_are_exclusive_and_unique() {
        let dir = scratch("tmp");
        let target = dir.join("out.ahsq");
        let (_f1, p1) = create_exclusive_temp(&target).unwrap();
        let (_f2, p2) = create_exclusive_temp(&target).unwrap();
        assert_ne!(p1, p2);
        assert_eq!(p1.parent(), target.parent());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn publish_replaces_target_and_leaves_no_temp_file() {
        let dir = scratch("ok");
        let target = dir.join("out.ahsq");
        std::fs::write(&target, b"old").unwrap();
        publish_verified(&target, b"new-bytes", || Ok(())).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"new-bytes");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_final_check_keeps_previous_output_and_removes_temp() {
        let dir = scratch("fail");
        let target = dir.join("out.ahsq");
        std::fs::write(&target, b"previous").unwrap();
        let err = publish_verified(&target, b"new", || {
            Err(CliError::InvalidArgs("consistency check failed".into()))
        });
        assert!(err.is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"previous");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn verify_detects_differing_bytes_and_length() {
        let dir = scratch("verify");
        let f = dir.join("f");
        std::fs::write(&f, b"abcdef").unwrap();
        assert!(verify_file_matches(&f, b"abcdef").is_ok());
        assert!(verify_file_matches(&f, b"abcdeX").is_err());
        assert!(verify_file_matches(&f, b"abcde").is_err());
        assert!(verify_file_matches(&f, b"abcdefg").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
