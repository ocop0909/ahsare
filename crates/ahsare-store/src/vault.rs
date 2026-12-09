//! Content-addressed in-memory and `.ahsr` disk vault for Ahsare functions.

use crate::StoreError;
use ahsare_ast::{AstModule, FnDef, NodeHash};
use std::collections::HashMap;
use std::path::Path;

/// Content-addressed store mapping semantic [`NodeHash`] identifiers to [`FnDef`] definitions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AhsareVault {
    functions: HashMap<NodeHash, FnDef>,
}

impl AhsareVault {
    /// Creates an empty [`AhsareVault`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts a function into the vault, deduplicating by [`FnDef::semantic_hash`].
    ///
    /// Returns the function's semantic [`NodeHash`].
    pub fn insert(&mut self, func: FnDef) -> NodeHash {
        let hash = func.semantic_hash();
        self.functions.insert(hash, func);
        hash
    }

    /// Retrieves a function definition by its semantic [`NodeHash`].
    pub fn get(&self, hash: &NodeHash) -> Option<&FnDef> {
        self.functions.get(hash)
    }

    /// Returns `true` if a function with the given [`NodeHash`] is stored in the vault.
    pub fn contains(&self, hash: &NodeHash) -> bool {
        self.functions.contains_key(hash)
    }

    /// Returns the number of distinct semantic functions stored in the vault.
    pub fn len(&self) -> usize {
        self.functions.len()
    }

    /// Returns `true` if the vault contains no functions.
    pub fn is_empty(&self) -> bool {
        self.functions.is_empty()
    }

    /// Iterates over all `(NodeHash, &FnDef)` entries in the vault.
    pub fn iter(&self) -> impl Iterator<Item = (&NodeHash, &FnDef)> {
        self.functions.iter()
    }

    /// Serializes all stored functions into an `.ahsr` binary module at `path`.
    ///
    /// Functions are ordered deterministically by [`NodeHash`] before encoding.
    pub fn save_ahsr(&self, module_name: &str, path: &Path) -> Result<(), StoreError> {
        let mut entries: Vec<(NodeHash, FnDef)> = self
            .functions
            .iter()
            .map(|(hash, func)| (*hash, func.clone()))
            .collect();
        entries.sort_by_key(|(hash, _)| *hash);

        let module = AstModule {
            name: module_name.to_string(),
            functions: entries.into_iter().map(|(_, func)| func).collect(),
        };
        let bytes = module.encode_ahsr()?;
        std::fs::write(path, bytes)?;
        Ok(())
    }

    /// Loads an `.ahsr` binary module from `path` into a new [`AhsareVault`].
    pub fn load_ahsr(path: &Path) -> Result<Self, StoreError> {
        let bytes = std::fs::read(path)?;
        let module = AstModule::decode_ahsr(&bytes)?;
        let mut vault = Self::new();
        for func in module.functions {
            vault.insert(func);
        }
        Ok(vault)
    }
}
