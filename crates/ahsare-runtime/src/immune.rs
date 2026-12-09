//! Fault-isolating immune supervisor with checkpoint rollback and verified hotfix recovery.

use std::collections::HashSet;
use std::marker::PhantomData;

use ahsare_ast::NodeHash;

use crate::error::RuntimeError;
use crate::time_travel::TimeTravelLog;

/// Classification of runtime faults detected by the immune supervisor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FaultKind {
    /// A formal contract, invariant, or refinement check failed.
    ContractViolation,
    /// Invalid memory access or state integrity violation.
    MemoryCorruption,
    /// Unauthorized capability probe or privilege escalation attempt.
    CapabilityProbe,
    /// Actor exceeded its execution latency budget.
    LatencySpike,
}

/// Audit record of an immune supervisor intervention or recovery action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImmuneEvent {
    /// Identifier of the affected actor.
    pub actor_id: String,
    /// Fault that triggered the event, or `None` for recovery actions.
    pub fault: Option<FaultKind>,
    /// Description of the supervisor action taken.
    pub action: String,
    /// Logical tick when the event occurred.
    pub tick: u64,
}

/// Supervises actor faults, quarantines misbehaving actors, rolls back timelines to
/// verified checkpoints, and clears quarantine upon verified hotfix application.
#[derive(Debug, Clone)]
pub struct ImmuneSupervisor<S: Clone> {
    quarantined: HashSet<String>,
    history: Vec<ImmuneEvent>,
    _state: PhantomData<fn() -> S>,
}

impl<S: Clone> ImmuneSupervisor<S> {
    /// Creates a new [`ImmuneSupervisor`] with no quarantined actors.
    pub fn new() -> Self {
        Self {
            quarantined: HashSet::new(),
            history: Vec::new(),
            _state: PhantomData,
        }
    }

    /// Quarantines `actor_id`, rolls back `log` to the latest verified checkpoint,
    /// records the quarantine and rollback in `history`, and returns the restored state.
    pub fn handle_fault(
        &mut self,
        actor_id: impl Into<String>,
        fault: FaultKind,
        tick: u64,
        log: &mut TimeTravelLog<S>,
    ) -> Result<S, RuntimeError> {
        let actor = actor_id.into();
        self.quarantined.insert(actor.clone());
        self.history.push(ImmuneEvent {
            actor_id: actor.clone(),
            fault: Some(fault),
            action: "quarantine".to_string(),
            tick,
        });

        let checkpoint_tick = log
            .latest_verified()
            .map(|entry| entry.tick)
            .ok_or(RuntimeError::NoCheckpointForTick(tick))?;

        let restored = log
            .branch_from(checkpoint_tick)
            .ok_or(RuntimeError::NoCheckpointForTick(tick))?;

        self.history.push(ImmuneEvent {
            actor_id: actor,
            fault: Some(fault),
            action: format!("rollback_to_tick_{checkpoint_tick}"),
            tick,
        });

        Ok(restored)
    }

    /// Verifies that `actor_id` is quarantined, clears its quarantine status, and
    /// logs a canary recovery event tagged with `patch_hash`.
    pub fn apply_verified_hotfix(
        &mut self,
        actor_id: &str,
        patch_hash: NodeHash,
        tick: u64,
    ) -> Result<(), RuntimeError> {
        if !self.quarantined.remove(actor_id) {
            return Err(RuntimeError::ActorNotQuarantined(actor_id.to_string()));
        }

        self.history.push(ImmuneEvent {
            actor_id: actor_id.to_string(),
            fault: None,
            action: format!("canary_recovery:{}", patch_hash.to_hex()),
            tick,
        });

        Ok(())
    }

    /// Returns `true` if `actor_id` is currently quarantined.
    pub fn is_quarantined(&self, actor_id: &str) -> bool {
        self.quarantined.contains(actor_id)
    }

    /// Returns the chronological slice of all recorded immune events.
    pub fn history(&self) -> &[ImmuneEvent] {
        &self.history
    }
}

impl<S: Clone> Default for ImmuneSupervisor<S> {
    fn default() -> Self {
        Self::new()
    }
}
