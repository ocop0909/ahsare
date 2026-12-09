//! Runtime errors for time-travel, immune supervision, and schema migration.

/// Errors produced by `ahsare-runtime` subsystems.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RuntimeError {
    /// No verified checkpoint exists at or before the requested tick.
    #[error("no verified checkpoint available for tick {0}")]
    NoCheckpointForTick(u64),

    /// Attempted to hotfix or recover an actor that is not currently quarantined.
    #[error("actor '{0}' is not quarantined")]
    ActorNotQuarantined(String),

    /// A required schema field is missing from a record.
    #[error("required field '{0}' is missing")]
    FieldMissing(String),
}
