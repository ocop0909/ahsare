//! Atomic, BLAKE3-verified disk-persisted key-value store.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::NetError;

const MAGIC: &[u8; 5] = b"AHKV\x01";
const HASH_LEN: usize = 32;
static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Disk-persisted key-value store protected by a `b"AHKV\x01"` header, BLAKE3 checksum,
/// and atomic temporary-file-plus-rename writes.
#[derive(Debug)]
pub struct AhsareKvStore {
    path: PathBuf,
    entries: BTreeMap<String, Vec<u8>>,
}

impl AhsareKvStore {
    /// Opens an [`AhsareKvStore`] from `path`.
    ///
    /// If `path` does not exist yet, an empty in-memory store is initialized bound to `path`.
    /// If `path` exists, its `b"AHKV\x01"` magic header, BLAKE3 checksum, and `bincode` payload
    /// are verified, returning [`NetError::CorruptedStore`] on any mismatch or tampering.
    pub fn open(path: &Path) -> Result<Self, NetError> {
        let entries = match fs::read(path) {
            Ok(bytes) => decode_and_verify(&bytes)?,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(err) => return Err(NetError::Io(err)),
        };

        Ok(Self {
            path: path.to_path_buf(),
            entries,
        })
    }

    /// Inserts or updates `key` with `value` and atomically persists the store to disk.
    pub fn put(&mut self, key: impl Into<String>, value: Vec<u8>) -> Result<(), NetError> {
        let key = key.into();
        let previous = self.entries.insert(key.clone(), value);
        if let Err(err) = self.persist() {
            match previous {
                Some(old) => {
                    self.entries.insert(key, old);
                }
                None => {
                    self.entries.remove(&key);
                }
            }
            return Err(err);
        }
        Ok(())
    }

    /// Returns a byte slice for `key` if present.
    pub fn get(&self, key: &str) -> Option<&[u8]> {
        self.entries.get(key).map(Vec::as_slice)
    }

    /// Removes `key` from the store, returning its previous value if it existed and persisting
    /// the updated store atomically to disk.
    pub fn delete(&mut self, key: &str) -> Result<Option<Vec<u8>>, NetError> {
        let Some(removed) = self.entries.remove(key) else {
            return Ok(None);
        };

        if let Err(err) = self.persist() {
            self.entries.insert(key.to_string(), removed);
            return Err(err);
        }
        Ok(Some(removed))
    }

    /// Returns the number of key-value entries currently stored.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if the store contains no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn persist(&self) -> Result<(), NetError> {
        let payload =
            bincode::serialize(&self.entries).map_err(|e| NetError::Codec(e.to_string()))?;
        let digest = blake3::hash(&payload);

        let mut encoded = Vec::with_capacity(MAGIC.len() + HASH_LEN + payload.len());
        encoded.extend_from_slice(MAGIC);
        encoded.extend_from_slice(digest.as_bytes());
        encoded.extend_from_slice(&payload);

        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }

        let tmp_path = temp_sibling_path(&self.path);
        let write_result = (|| -> std::io::Result<()> {
            let mut file = File::create(&tmp_path)?;
            file.write_all(&encoded)?;
            file.sync_all()?;
            fs::rename(&tmp_path, &self.path)?;
            Ok(())
        })();

        if let Err(err) = write_result {
            let _ = fs::remove_file(&tmp_path);
            return Err(NetError::Io(err));
        }
        Ok(())
    }
}

fn decode_and_verify(bytes: &[u8]) -> Result<BTreeMap<String, Vec<u8>>, NetError> {
    if bytes.len() < MAGIC.len() + HASH_LEN {
        return Err(NetError::CorruptedStore(
            "store file is truncated or too small".to_string(),
        ));
    }

    if &bytes[..MAGIC.len()] != MAGIC {
        return Err(NetError::CorruptedStore(
            "invalid AHKV magic header".to_string(),
        ));
    }

    let stored_hash = &bytes[MAGIC.len()..MAGIC.len() + HASH_LEN];
    let payload = &bytes[MAGIC.len() + HASH_LEN..];
    let computed = blake3::hash(payload);

    if computed.as_bytes() != stored_hash {
        return Err(NetError::CorruptedStore(
            "BLAKE3 checksum verification failed".to_string(),
        ));
    }

    bincode::deserialize(payload)
        .map_err(|e| NetError::CorruptedStore(format!("corrupted bincode payload: {e}")))
}

fn temp_sibling_path(target: &Path) -> PathBuf {
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("ahkv");
    target.with_file_name(format!(".{file_name}.tmp.{pid}.{seq}"))
}
