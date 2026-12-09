//! Alpha-equivalent semantic diffing between Ahsare [`FnDef`] revisions.

use ahsare_ast::{FnDef, NodeHash};
use std::fmt;

/// Result of comparing two [`FnDef`] versions via their canonical [`NodeHash`].
#[derive(Clone, Eq, PartialEq, Debug)]
pub enum SemanticDiff {
    /// Both AST definitions are structurally identical, including identifier names.
    Identical,
    /// Canonical semantic hashes match; only human-readable identifier names changed.
    RenamedOnly,
    /// Semantic hashes differ between the old and new function definitions.
    Modified {
        /// Canonical semantic hash of the old function.
        old_hash: NodeHash,
        /// Canonical semantic hash of the new function.
        new_hash: NodeHash,
        /// Whether the required [`CapabilityMask`](ahsare_ast::CapabilityMask) changed.
        cap_changed: bool,
    },
}

impl SemanticDiff {
    /// Formats a concise human-readable summary of this diff.
    pub fn summary(&self) -> String {
        self.to_string()
    }
}

impl fmt::Display for SemanticDiff {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Identical => write!(f, "Identical: no semantic or identifier changes"),
            Self::RenamedOnly => write!(
                f,
                "RenamedOnly: semantic hash unchanged (alpha-equivalent rename only)"
            ),
            Self::Modified {
                old_hash,
                new_hash,
                cap_changed,
            } => write!(
                f,
                "Modified: semantic hash changed ({old_hash} -> {new_hash}, cap_changed={cap_changed})"
            ),
        }
    }
}

/// Compares `old` and `new` using [`FnDef::semantic_hash`] to distinguish true
/// semantic changes from alpha-equivalent renames.
pub fn semantic_diff(old: &FnDef, new: &FnDef) -> SemanticDiff {
    let old_hash = old.semantic_hash();
    let new_hash = new.semantic_hash();

    if old_hash == new_hash {
        if old == new {
            SemanticDiff::Identical
        } else {
            SemanticDiff::RenamedOnly
        }
    } else {
        SemanticDiff::Modified {
            old_hash,
            new_hash,
            cap_changed: old.capabilities != new.capabilities,
        }
    }
}
