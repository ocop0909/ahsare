//! Bilingual (English / Turkish) symbol-name to [`NodeHash`] index.

use ahsare_ast::NodeHash;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Supported human-facing symbol languages in [`NameIndex`].
#[derive(Copy, Clone, Eq, PartialEq, Ord, PartialOrd, Hash, Debug, Serialize, Deserialize)]
pub enum Lang {
    /// English symbol namespace.
    En,
    /// Turkish symbol namespace.
    Tr,
}

/// Bidirectional mapping between localized symbol names (`(Lang, String)`) and semantic [`NodeHash`]es.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NameIndex {
    name_to_hash: HashMap<(Lang, String), NodeHash>,
    hash_to_names: HashMap<NodeHash, HashMap<Lang, String>>,
}

impl NameIndex {
    /// Creates an empty [`NameIndex`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Binds a localized symbol `name` in `lang` to `hash`.
    ///
    /// Updating a name binding never alters the underlying semantic [`NodeHash`].
    pub fn bind(&mut self, lang: Lang, name: impl Into<String>, hash: NodeHash) {
        let name = name.into();

        // Remove any previous name bound to `(lang, hash)` so the bidirectional index stays consistent.
        if let Some(langs) = self.hash_to_names.get(&hash) {
            if let Some(prev_name) = langs.get(&lang) {
                if prev_name != &name {
                    self.name_to_hash.remove(&(lang, prev_name.clone()));
                }
            }
        }

        // If `(lang, name)` previously pointed to a different hash, remove that stale reverse entry.
        if let Some(prev_hash) = self.name_to_hash.insert((lang, name.clone()), hash) {
            if prev_hash != hash {
                if let Some(langs) = self.hash_to_names.get_mut(&prev_hash) {
                    if langs.get(&lang) == Some(&name) {
                        langs.remove(&lang);
                    }
                    if langs.is_empty() {
                        self.hash_to_names.remove(&prev_hash);
                    }
                }
            }
        }

        self.hash_to_names
            .entry(hash)
            .or_default()
            .insert(lang, name);
    }

    /// Renames an existing symbol in `lang` from `old_name` to `new_name`.
    ///
    /// Updates only [`NameIndex`] and returns the preserved [`NodeHash`] if `old_name` existed.
    pub fn rename(
        &mut self,
        lang: Lang,
        old_name: &str,
        new_name: impl Into<String>,
    ) -> Option<NodeHash> {
        let hash = self.name_to_hash.remove(&(lang, old_name.to_string()))?;
        let new_name = new_name.into();

        if let Some(langs) = self.hash_to_names.get_mut(&hash) {
            langs.remove(&lang);
        }

        self.bind(lang, new_name, hash);
        Some(hash)
    }

    /// Resolves a localized symbol `name` in `lang` to its semantic [`NodeHash`].
    pub fn resolve(&self, lang: Lang, name: &str) -> Option<NodeHash> {
        self.name_to_hash.get(&(lang, name.to_string())).copied()
    }

    /// Returns the display name registered for `hash` in `lang`, if present.
    pub fn display_name(&self, lang: Lang, hash: &NodeHash) -> Option<&str> {
        self.hash_to_names
            .get(hash)
            .and_then(|langs| langs.get(&lang))
            .map(String::as_str)
    }
}
