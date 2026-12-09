//! Conflict-free replicated AST edit log with deterministic LWW convergence.

use crate::{AhsareVault, Lang, NameIndex};
use ahsare_ast::{FnDef, NodeHash};
use serde::{Deserialize, Serialize};

/// Structural or metadata edit operation replicated across peers.
#[derive(Clone, Eq, PartialEq, Debug, Serialize, Deserialize)]
pub enum AstOp {
    /// Inserts or updates a function definition identified by its semantic hash.
    UpsertFn {
        /// Semantic [`NodeHash`] of the function.
        hash: NodeHash,
        /// Function AST definition.
        func: FnDef,
    },
    /// Binds a localized symbol name to a semantic [`NodeHash`].
    BindName {
        /// Target display language.
        lang: Lang,
        /// Human-readable symbol name.
        name: String,
        /// Semantic [`NodeHash`] targeted by the binding.
        hash: NodeHash,
    },
}

/// Timestamped CRDT log entry tagged with a Lamport clock and peer identifier.
#[derive(Clone, Eq, PartialEq, Debug, Serialize, Deserialize)]
pub struct CrdtEntry {
    /// Logical Lamport timestamp of the operation.
    pub lamport_ts: u64,
    /// Unique identifier of the originating peer.
    pub peer_id: u64,
    /// Operation payload.
    pub op: AstOp,
}

/// Append-only conflict-free replicated log of AST and symbol-binding operations.
///
/// Operations are ordered deterministically by `(lamport_ts, peer_id)` using
/// Last-Write-Wins (LWW) semantics so any peer merge order converges to the
/// exact same [`AhsareVault`] and [`NameIndex`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AstCrdtLog {
    entries: Vec<CrdtEntry>,
}

impl AstCrdtLog {
    /// Creates an empty [`AstCrdtLog`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Applies a single [`CrdtEntry`] to the log, ignoring exact duplicates and
    /// maintaining deterministic `(lamport_ts, peer_id)` ordering.
    pub fn apply(&mut self, entry: CrdtEntry) {
        if self.entries.contains(&entry) {
            return;
        }
        self.entries.push(entry);
        self.sort_entries();
    }

    /// Merges all entries from `other` into `self` in an order-independent, idempotent manner.
    pub fn merge(&mut self, other: &AstCrdtLog) {
        let mut changed = false;
        for entry in &other.entries {
            if !self.entries.contains(entry) {
                self.entries.push(entry.clone());
                changed = true;
            }
        }
        if changed {
            self.sort_entries();
        }
    }

    /// Returns the number of distinct [`CrdtEntry`] operations in the log.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if the log contains no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns all log entries in canonical `(lamport_ts, peer_id)` order.
    pub fn entries(&self) -> &[CrdtEntry] {
        &self.entries
    }

    /// Replays all log entries in deterministic LWW order to materialize an
    /// [`AhsareVault`] and [`NameIndex`].
    pub fn materialize(&self) -> (AhsareVault, NameIndex) {
        let mut vault = AhsareVault::new();
        let mut index = NameIndex::new();

        for entry in &self.entries {
            match &entry.op {
                AstOp::UpsertFn { hash: _, func } => {
                    vault.insert(func.clone());
                }
                AstOp::BindName { lang, name, hash } => {
                    index.bind(*lang, name.clone(), *hash);
                }
            }
        }

        (vault, index)
    }

    fn sort_entries(&mut self) {
        self.entries.sort_by(|a, b| {
            (a.lamport_ts, a.peer_id)
                .cmp(&(b.lamport_ts, b.peer_id))
                .then_with(|| op_tiebreaker(&a.op).cmp(&op_tiebreaker(&b.op)))
        });
    }
}

fn op_tiebreaker(op: &AstOp) -> [u8; 32] {
    let encoded = bincode::serialize(op).unwrap_or_default();
    *blake3::hash(&encoded).as_bytes()
}
