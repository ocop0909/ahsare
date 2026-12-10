//! Runtime primitives for the Ahsare programming language:
//! - Deterministic [`TimeTravelLog`] for state capture, rewind, and branching
//! - Fault-isolating [`ImmuneSupervisor`] with rollback and verified hotfix recovery
//! - Offline-first [`DeltaCrdtMap`] with epoch tombstone compaction and RLS partial sync
//! - Zero-downtime [`SchemaMigrator`] for live schema evolution
//! - Typed concurrency primitives ([`channel`], [`spawn_task`], [`LocationTransparentRouter`])

mod concurrency;
mod crdt;
mod error;
mod immune;
mod schema;
mod time_travel;

pub use concurrency::{
    channel, spawn_task, AhsareReceiver, AhsareSender, Endpoint, LocationTransparentRouter,
};
pub use crdt::{CrdtDelta, DeltaCrdtMap};
pub use error::RuntimeError;
pub use immune::{FaultKind, ImmuneEvent, ImmuneSupervisor};
pub use schema::{FieldChange, FieldDef, FieldType, SchemaMigrator};
pub use time_travel::{CapabilityEvent, TimeTravelLog, TimelineEntry};

#[cfg(test)]
mod tests;
