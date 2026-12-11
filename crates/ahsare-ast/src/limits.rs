//! Decode budgets for externally sourced `.ahsr` modules.
//!
//! The BLAKE3 checksum only proves the payload was not corrupted, not that it is benign, and
//! the depth limit alone does not stop a wide-but-shallow payload (millions of siblings) from
//! allocating gigabytes. [`DecodeLimits`] bounds input size, total node count and string size.

use std::cell::Cell;

use serde::de;

/// Resource budget applied while decoding an `.ahsr` payload.
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub struct DecodeLimits {
    /// Maximum size of the whole `.ahsr` input in bytes (header included).
    pub max_input_bytes: usize,
    /// Maximum total number of AST nodes (functions, parameters and expression/type nodes).
    pub max_nodes: usize,
    /// Maximum size in bytes of any single string (names, keys, error tags).
    pub max_string_bytes: usize,
}

impl DecodeLimits {
    /// Default budget: 16 MiB input, 1,000,000 nodes, 64 KiB per string.
    pub const DEFAULT: DecodeLimits = DecodeLimits {
        max_input_bytes: 16 * 1024 * 1024,
        max_nodes: 1_000_000,
        max_string_bytes: 64 * 1024,
    };
}

impl Default for DecodeLimits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[derive(Copy, Clone)]
struct State {
    active: bool,
    max_nodes: usize,
    max_string_bytes: usize,
    nodes: usize,
    tripped: Option<&'static str>,
}

const IDLE: State = State {
    active: false,
    max_nodes: usize::MAX,
    max_string_bytes: usize::MAX,
    nodes: 0,
    tripped: None,
};

thread_local! {
    static STATE: Cell<State> = const { Cell::new(IDLE) };
}

/// RAII scope that activates `limits` for the current thread and restores the prior state.
pub(crate) struct LimitScope {
    previous: State,
}

impl LimitScope {
    pub(crate) fn enter(limits: &DecodeLimits) -> Self {
        let previous = STATE.with(|s| {
            s.replace(State {
                active: true,
                max_nodes: limits.max_nodes,
                max_string_bytes: limits.max_string_bytes,
                nodes: 0,
                tripped: None,
            })
        });
        Self { previous }
    }

    /// Name of the limit that was exceeded in this scope, if any.
    pub(crate) fn tripped(&self) -> Option<&'static str> {
        STATE.with(|s| s.get().tripped)
    }
}

impl Drop for LimitScope {
    fn drop(&mut self) {
        STATE.with(|s| s.set(self.previous));
    }
}

/// Accounts for `n` more nodes; errors once the node budget is exceeded.
pub(crate) fn count_nodes<E: de::Error>(n: usize) -> Result<(), E> {
    STATE.with(|cell| {
        let mut st = cell.get();
        if !st.active {
            return Ok(());
        }
        st.nodes = st.nodes.saturating_add(n);
        if st.nodes > st.max_nodes {
            st.tripped = Some("max_nodes");
            cell.set(st);
            return Err(E::custom(format!(
                "AST exceeds the node budget of {}",
                st.max_nodes
            )));
        }
        cell.set(st);
        Ok(())
    })
}

/// Errors when a decoded string is longer than the per-string budget.
pub(crate) fn check_string<E: de::Error>(len: usize) -> Result<(), E> {
    STATE.with(|cell| {
        let mut st = cell.get();
        if st.active && len > st.max_string_bytes {
            st.tripped = Some("max_string_bytes");
            cell.set(st);
            return Err(E::custom(format!(
                "string of {len} bytes exceeds the budget of {}",
                st.max_string_bytes
            )));
        }
        Ok(())
    })
}
