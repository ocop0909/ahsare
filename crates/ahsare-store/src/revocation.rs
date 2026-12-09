//! Cryptographic revocation ledger for blocking compromised or deprecated functions
//! and resolving transitive replacement upgrades.

use crate::StoreError;
use ahsare_ast::NodeHash;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// Severity level assigned to a function revocation advisory.
#[derive(Copy, Clone, Eq, PartialEq, Ord, PartialOrd, Hash, Debug, Serialize, Deserialize)]
pub enum Severity {
    /// Minor deprecation or non-critical bug.
    Low,
    /// Moderate correctness or reliability defect.
    Medium,
    /// Significant security or safety vulnerability.
    High,
    /// Emergency revocation requiring immediate replacement.
    Critical,
}

/// Advisory record revoking a [`NodeHash`] and pointing to its replacement.
#[derive(Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
pub struct RevocationRecord {
    /// Semantic hash of the revoked function.
    pub revoked: NodeHash,
    /// Severity of the revocation.
    pub severity: Severity,
    /// Human-readable explanation of why the function was revoked.
    pub reason: String,
    /// Semantic hash of the replacement function.
    pub replacement: NodeHash,
}

/// Ledger tracking revoked functions and transitive upgrade chains.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevocationLedger {
    records: HashMap<NodeHash, RevocationRecord>,
}

impl RevocationLedger {
    /// Creates an empty [`RevocationLedger`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a [`RevocationRecord`] in the ledger.
    pub fn revoke(&mut self, record: RevocationRecord) {
        self.records.insert(record.revoked, record);
    }

    /// Checks whether `hash` has been revoked.
    ///
    /// Returns `Err(StoreError::FunctionRevoked { .. })` when revoked, or `Ok(())` otherwise.
    pub fn check(&self, hash: &NodeHash) -> Result<(), StoreError> {
        if let Some(record) = self.records.get(hash) {
            return Err(StoreError::FunctionRevoked {
                hash: record.revoked,
                reason: record.reason.clone(),
                replacement: record.replacement,
            });
        }
        Ok(())
    }

    /// Follows the transitive replacement chain starting at `hash` until reaching
    /// an unrevoked [`NodeHash`] or detecting a cycle.
    pub fn resolve_latest(&self, hash: NodeHash) -> NodeHash {
        let mut current = hash;
        let mut visited = HashSet::new();

        while visited.insert(current) {
            match self.records.get(&current) {
                Some(record) => current = record.replacement,
                None => break,
            }
        }

        current
    }

    /// Returns the revocation record for `hash`, if present.
    pub fn get(&self, hash: &NodeHash) -> Option<&RevocationRecord> {
        self.records.get(hash)
    }

    /// Returns `true` if `hash` is marked as revoked in the ledger.
    pub fn is_revoked(&self, hash: &NodeHash) -> bool {
        self.records.contains_key(hash)
    }

    /// Returns the number of revocation records in the ledger.
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// Returns `true` if the ledger contains no revocation records.
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }
}
