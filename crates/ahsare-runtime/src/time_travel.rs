//! Deterministic time-travel execution log and checkpoint branching.

/// Describes a capability-gated runtime event recorded in the timeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityEvent {
    /// Category or capability kind of the recorded event.
    pub kind: String,
    /// Human-readable details describing the event payload or action.
    pub detail: String,
}

impl CapabilityEvent {
    /// Creates a new [`CapabilityEvent`] from `kind` and `detail`.
    pub fn new(kind: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            kind: kind.into(),
            detail: detail.into(),
        }
    }
}

/// A single state snapshot in a [`TimeTravelLog`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineEntry<S: Clone> {
    /// Logical execution tick for this snapshot.
    pub tick: u64,
    /// Capability event associated with this transition.
    pub event: CapabilityEvent,
    /// Captured runtime state at `tick`.
    pub state: S,
    /// Whether this snapshot has been verified as a clean rollback checkpoint.
    pub verified: bool,
}

/// Append-only, rewindable state timeline supporting verified checkpoints and branching.
#[derive(Debug, Clone)]
pub struct TimeTravelLog<S: Clone> {
    entries: Vec<TimelineEntry<S>>,
}

impl<S: Clone> TimeTravelLog<S> {
    /// Creates an empty [`TimeTravelLog`].
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Records a snapshot at `tick`, preserving ascending tick order.
    pub fn record(&mut self, tick: u64, event: CapabilityEvent, state: S, verified: bool) {
        let entry = TimelineEntry {
            tick,
            event,
            state,
            verified,
        };
        if self.entries.last().is_some_and(|last| last.tick > tick) {
            let idx = self.entries.partition_point(|e| e.tick <= tick);
            self.entries.insert(idx, entry);
        } else {
            self.entries.push(entry);
        }
    }

    /// Returns the state at `tick`, or the latest recorded snapshot with `entry.tick <= tick`.
    pub fn rewind(&self, tick: u64) -> Option<&S> {
        self.entries
            .iter()
            .rfind(|entry| entry.tick <= tick)
            .map(|entry| &entry.state)
    }

    /// Returns the most recent verified checkpoint entry, if any exists.
    pub fn latest_verified(&self) -> Option<&TimelineEntry<S>> {
        self.entries.iter().rfind(|entry| entry.verified)
    }

    /// Truncates all future entries with `entry.tick > tick` and returns the state at `tick`
    /// (or the latest snapshot at or before `tick`), if available.
    pub fn branch_from(&mut self, tick: u64) -> Option<S> {
        let cutoff = self.entries.partition_point(|entry| entry.tick <= tick);
        self.entries.truncate(cutoff);
        self.rewind(tick).cloned()
    }

    /// Returns the number of entries currently stored in the timeline.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if the timeline contains no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns a slice of all timeline entries in ascending tick order.
    pub fn entries(&self) -> &[TimelineEntry<S>] {
        &self.entries
    }
}

impl<S: Clone> Default for TimeTravelLog<S> {
    fn default() -> Self {
        Self::new()
    }
}
