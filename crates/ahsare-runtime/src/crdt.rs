//! Offline-first delta-state OR-Map CRDT with epoch tombstone compaction and RLS partial sync.

use std::collections::BTreeMap;

/// Internal entry state in a [`DeltaCrdtMap`] or [`CrdtDelta`].
#[derive(Debug, Clone, PartialEq)]
enum CrdtEntry<V: Clone + PartialEq> {
    Present {
        value: V,
        clock: u64,
        peer_id: u64,
    },
    Tombstone {
        clock: u64,
        peer_id: u64,
    },
}

impl<V: Clone + PartialEq> CrdtEntry<V> {
    fn clock(&self) -> u64 {
        match self {
            Self::Present { clock, .. } | Self::Tombstone { clock, .. } => *clock,
        }
    }

    /// Total-order merge key: `(clock, is_present, peer_id)`.
    /// Higher Lamport clock wins; at equal clock, observed-add wins over remove (`1 > 0`);
    /// remaining ties break deterministically by `peer_id`.
    fn version_key(&self) -> (u64, u8, u64) {
        match self {
            Self::Present { clock, peer_id, .. } => (*clock, 1, *peer_id),
            Self::Tombstone { clock, peer_id } => (*clock, 0, *peer_id),
        }
    }
}

/// Replication delta produced by [`DeltaCrdtMap::delta_since`] and consumed by
/// [`DeltaCrdtMap::merge_delta`].
#[derive(Debug, Clone, PartialEq)]
pub struct CrdtDelta<V: Clone + PartialEq> {
    entries: BTreeMap<String, CrdtEntry<V>>,
    max_clock: u64,
}

impl<V: Clone + PartialEq> CrdtDelta<V> {
    /// Returns the number of key updates (values and tombstones) in this delta.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if this delta contains no updates.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns the maximum logical clock carried by this delta.
    pub fn max_clock(&self) -> u64 {
        self.max_clock
    }
}

/// Offline-first delta-state Observed-Remove Map supporting tombstone compaction and
/// row-level security (RLS) subset filtering.
#[derive(Debug, Clone, PartialEq)]
pub struct DeltaCrdtMap<V: Clone + PartialEq> {
    entries: BTreeMap<String, CrdtEntry<V>>,
    clock: u64,
}

impl<V: Clone + PartialEq> DeltaCrdtMap<V> {
    /// Creates an empty [`DeltaCrdtMap`] at logical clock `0`.
    pub fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
            clock: 0,
        }
    }

    /// Returns the current Lamport logical clock of this replica.
    pub fn clock(&self) -> u64 {
        self.clock
    }

    /// Inserts or updates `key` with `value` on behalf of `peer_id`.
    pub fn set(&mut self, peer_id: u64, key: impl Into<String>, value: V) {
        self.clock += 1;
        self.entries.insert(
            key.into(),
            CrdtEntry::Present {
                value,
                clock: self.clock,
                peer_id,
            },
        );
    }

    /// Removes `key` on behalf of `peer_id` by recording a tombstone at the next logical tick.
    pub fn remove(&mut self, peer_id: u64, key: &str) {
        self.clock += 1;
        self.entries.insert(
            key.to_string(),
            CrdtEntry::Tombstone {
                clock: self.clock,
                peer_id,
            },
        );
    }

    /// Returns a reference to the active value for `key`, or `None` if absent or tombstoned.
    pub fn get(&self, key: &str) -> Option<&V> {
        match self.entries.get(key) {
            Some(CrdtEntry::Present { value, .. }) => Some(value),
            _ => None,
        }
    }

    /// Returns all currently active (non-tombstoned) keys in sorted order.
    pub fn active_keys(&self) -> Vec<&str> {
        self.entries
            .iter()
            .filter_map(|(k, entry)| match entry {
                CrdtEntry::Present { .. } => Some(k.as_str()),
                CrdtEntry::Tombstone { .. } => None,
            })
            .collect()
    }

    /// Computes a replication delta containing all entries modified strictly after `since_clock`.
    pub fn delta_since(&self, since_clock: u64) -> CrdtDelta<V> {
        let mut delta_entries = BTreeMap::new();
        let mut max_clock = since_clock;

        for (key, entry) in &self.entries {
            let entry_clock = entry.clock();
            if entry_clock > since_clock {
                max_clock = max_clock.max(entry_clock);
                delta_entries.insert(key.clone(), entry.clone());
            }
        }

        CrdtDelta {
            entries: delta_entries,
            max_clock: max_clock.max(self.clock),
        }
    }

    /// Merges a remote [`CrdtDelta`] into this map deterministically, advancing the local clock.
    pub fn merge_delta(&mut self, delta: CrdtDelta<V>) {
        self.clock = self.clock.max(delta.max_clock);
        for (key, incoming) in delta.entries {
            self.clock = self.clock.max(incoming.clock());
            match self.entries.get(&key) {
                Some(existing) if existing.version_key() >= incoming.version_key() => {}
                _ => {
                    self.entries.insert(key, incoming);
                }
            }
        }
    }

    /// Purges tombstones with `clock <= stable_clock` and returns the number of tombstones removed.
    pub fn compact_tombstones(&mut self, stable_clock: u64) -> usize {
        let before = self.entries.len();
        self.entries.retain(|_, entry| match entry {
            CrdtEntry::Tombstone { clock, .. } => *clock > stable_clock,
            CrdtEntry::Present { .. } => true,
        });
        before - self.entries.len()
    }

    /// Returns all active `(key, value)` pairs satisfying the row-level security `predicate`.
    pub fn sync_subset<F>(&self, predicate: F) -> Vec<(String, V)>
    where
        F: Fn(&str, &V) -> bool,
    {
        self.entries
            .iter()
            .filter_map(|(key, entry)| match entry {
                CrdtEntry::Present { value, .. } if predicate(key.as_str(), value) => {
                    Some((key.clone(), value.clone()))
                }
                _ => None,
            })
            .collect()
    }
}

impl<V: Clone + PartialEq> Default for DeltaCrdtMap<V> {
    fn default() -> Self {
        Self::new()
    }
}
