//! Headless-testable core engine driving Ahsare Studio and `--headless-check`.

use ahsare_ast::{BinOp, CapabilityMask, Expr, FnDef, NodeHash, Ownership, Param, TypeExpr};
use ahsare_codegen::{
    emit_c89, emit_openqasm3, emit_wat, estimate_energy, EnergyReport, OptimizeProfile, QGate,
};
use ahsare_contracts::{
    ContractSpec, ContractVerifier, QuantumSimulator, RealtimeProfile, TargetCpu,
    VerificationOutcome, WcetAnalyzer,
};
use ahsare_jit::{AhsareJit, AtomicDispatchTable};
use ahsare_projection::{project_clean_code, project_mermaid_graph, semantic_diff, Lang, SemanticDiff};
use ahsare_runtime::{
    CapabilityEvent, DeltaCrdtMap, FaultKind, ImmuneSupervisor, TimeTravelLog,
};
use ahsare_store::{AhsareVault, Lang as StoreLang, NameIndex, RevocationLedger};
use ahsare_types::{TypeChecker, TypeError};
use std::path::Path;

/// Dispatch slot name used for the live JIT-compiled kernel function.
pub const LIVE_KERNEL_SLOT: &str = "live_kernel";

/// Projection tab selected in the Studio left pane.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug)]
pub enum ViewMode {
    /// Bilingual Clean Code projection (`project_clean_code`).
    CleanCode,
    /// Structural Mermaid graph projection (`project_mermaid_graph`).
    NodeGraph,
    /// Alpha-equivalent BLAKE3 semantic diff (`semantic_diff`).
    SemanticDiff,
    /// Universal C89, WAT, OpenQASM 3.0, and Energy targets.
    UniversalTargets,
}

/// Supported live binary AST kernel operations selectable from the Studio UI.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug)]
pub enum LiveAstOp {
    /// `a + b`
    Add,
    /// `a - b`
    Sub,
    /// `a * b`
    Mul,
    /// Guarded division `if b > 0 { a / b } else { if b < 0 { a / b } else { 0 } }`.
    SafeDiv,
    /// Conditional absolute difference `if a > b { a - b } else { b - a }`.
    AbsDiffIf,
}

impl LiveAstOp {
    /// Returns all supported operations in display order.
    pub const ALL: [Self; 5] = [
        Self::Add,
        Self::Sub,
        Self::Mul,
        Self::SafeDiv,
        Self::AbsDiffIf,
    ];

    /// Human-readable formula label for UI buttons.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Add => "a + b",
            Self::Sub => "a - b",
            Self::Mul => "a * b",
            Self::SafeDiv => "a / b",
            Self::AbsDiffIf => "|a - b|",
        }
    }
}

/// Preserved stateful execution context captured across hot-patches and time-travel checkpoints.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LiveCanvasState {
    /// Current live input parameter `a`.
    pub input_a: i64,
    /// Current live input parameter `b`.
    pub input_b: i64,
    /// Total executions accumulated across all hot-patches (never reset on recompile).
    pub preserved_executions: u64,
    /// Output produced by the latest kernel invocation.
    pub last_output: i64,
    /// Recent `(tick, output)` samples rendered on the waveform canvas.
    pub history: Vec<(u64, i64)>,
    /// Whether the live kernel is currently marked quarantined by the immune supervisor.
    pub quarantined: bool,
}

/// Pure headless-testable core driving Ahsare Studio and `--headless-check`.
pub struct StudioEngine {
    /// Content-addressed `.ahsr` vault.
    pub vault: AhsareVault,
    /// Bilingual symbol-name to `NodeHash` index.
    pub name_index: NameIndex,
    /// Cryptographic function revocation ledger.
    pub revocation: RevocationLedger,
    /// Live delta-state CRDT map tracking execution telemetry.
    pub crdt_map: DeltaCrdtMap<i64>,
    /// Incremental Cranelift JIT compiler.
    pub jit: AhsareJit,
    /// Lock-free atomic hot-patching dispatch table.
    pub dispatch: AtomicDispatchTable,
    /// Deterministic time-travel state timeline.
    pub time_travel: TimeTravelLog<LiveCanvasState>,
    /// Fault-isolating immune supervisor.
    pub immune: ImmuneSupervisor<LiveCanvasState>,
    /// Exact complex-amplitude quantum state simulator.
    pub quantum: QuantumSimulator,
    /// Active 2-parameter `(i64, i64) -> i64` live binary AST function.
    pub live_fn: FnDef,
    /// Baseline AST function used for `semantic_diff`.
    pub baseline_fn: FnDef,
    /// Currently selected structural AST operation.
    pub current_op: LiveAstOp,
    /// Latest Cranelift JIT compile duration in milliseconds.
    pub last_compile_ms: f64,
    /// Monotonic logical tick counter.
    pub tick: u64,
    /// Active projection natural language (`En` or `Tr`).
    pub lang: Lang,
    /// Active left-pane projection mode.
    pub view_mode: ViewMode,
    /// Active optimization profile for C89 and energy estimation.
    pub opt_profile: OptimizeProfile,
    /// Human-readable type-checker status badge.
    pub type_status: String,
    /// Human-readable contract-verifier status badge.
    pub contract_status: String,
    /// Human-readable WCET analyzer status badge.
    pub wcet_status: String,
    /// Human-readable revocation-ledger status badge.
    pub revocation_status: String,
    /// Live preserved execution state.
    pub live_state: LiveCanvasState,
    /// When `true`, constructs and checks an `Expr::Log(SecretWrap(...))` probe to demonstrate IFC rejection.
    pub secret_leak_test: bool,
    /// Additional capability flags toggled on `live_fn`.
    pub extra_cap: CapabilityMask,
    /// Status banner summarizing the latest Studio action.
    pub status_banner: String,
}

impl StudioEngine {
    /// Initializes all Ahsare subsystems, compiles the initial `a + b` kernel,
    /// prepares a 2-qubit Bell state, and records the initial `TimeTravelLog` checkpoint.
    pub fn new() -> Result<Self, String> {
        let mut vault = AhsareVault::new();
        let mut name_index = NameIndex::new();
        let revocation = RevocationLedger::new();
        let crdt_map = DeltaCrdtMap::new();
        let jit = AhsareJit::new().map_err(|e| format!("JIT init failed: {e}"))?;
        let dispatch = AtomicDispatchTable::new();
        let time_travel = TimeTravelLog::new();
        let immune = ImmuneSupervisor::new();

        let mut quantum = QuantumSimulator::new(2);
        quantum.hadamard(0);
        quantum.cnot(0, 1);

        let live_fn = FnDef {
            name: "compute_kernel".to_string(),
            params: vec![
                Param {
                    name: "a".to_string(),
                    ownership: Ownership::Own,
                    ty: TypeExpr::Int64,
                },
                Param {
                    name: "b".to_string(),
                    ownership: Ownership::Own,
                    ty: TypeExpr::Int64,
                },
            ],
            return_type: TypeExpr::Int64,
            capabilities: CapabilityMask::PURE,
            body: build_op_body(LiveAstOp::Add, "a", "b"),
        };

        let baseline_fn = live_fn.clone();
        let hash = vault.insert(live_fn.clone());
        name_index.bind(StoreLang::En, "compute_kernel", hash);
        name_index.bind(StoreLang::Tr, "hesapla_cekirdek", hash);

        let mut engine = Self {
            vault,
            name_index,
            revocation,
            crdt_map,
            jit,
            dispatch,
            time_travel,
            immune,
            quantum,
            live_fn,
            baseline_fn,
            current_op: LiveAstOp::Add,
            last_compile_ms: 0.0,
            tick: 0,
            lang: Lang::Tr,
            view_mode: ViewMode::CleanCode,
            opt_profile: OptimizeProfile::Energy,
            type_status: String::new(),
            contract_status: String::new(),
            wcet_status: String::new(),
            revocation_status: String::new(),
            live_state: LiveCanvasState {
                input_a: 14,
                input_b: 8,
                preserved_executions: 0,
                last_output: 0,
                history: Vec::new(),
                quarantined: false,
            },
            secret_leak_test: false,
            extra_cap: CapabilityMask::PURE,
            status_banner: "Ahsare Studio ready".to_string(),
        };

        engine.rebuild_and_hot_patch()?;
        Ok(engine)
    }

    /// Runs static type checking, revocation verification, symbolic contract proving,
    /// WCET analysis, Cranelift JIT compilation, and atomic dispatch hot-patching.
    ///
    /// Never resets `live_state.preserved_executions` or `live_state.history`.
    pub fn rebuild_and_hot_patch(&mut self) -> Result<(), String> {
        let hash = self.live_fn.semantic_hash();
        self.vault.insert(self.live_fn.clone());

        // 1. TypeChecker (+ optional live secret<T> IFC leak rejection demo)
        let checker = TypeChecker::new();
        let live_type_res = checker.check_fn(&self.live_fn);
        let type_ok = live_type_res.is_ok();
        self.type_status = match live_type_res {
            Ok(ty) => {
                if self.secret_leak_test {
                    match self.run_secret_leak_probe() {
                        Err(TypeError::SecretLeakForbidden) => {
                            "IFC REJECTED: SecretLeakForbidden".to_string()
                        }
                        Err(other) => format!("IFC Err: {other}"),
                        Ok(_) => "IFC Unexpected Ok".to_string(),
                    }
                } else {
                    format!("TypeCheck: OK ({ty:?})")
                }
            }
            Err(err) => format!("TypeCheck ERR: {err}"),
        };

        // 2. RevocationLedger
        let rev_ok = match self.revocation.check(&hash) {
            Ok(()) => {
                self.revocation_status = format!("Revocation: Clean ({} revoked)", self.revocation.len());
                true
            }
            Err(err) => {
                let latest = self.revocation.resolve_latest(hash);
                self.revocation_status = format!(
                    "REVOKED ({err}) -> upgrade {}",
                    &latest.to_hex()[..8]
                );
                false
            }
        };

        // 3. ContractVerifier
        let outcome = ContractVerifier::verify(&self.live_fn, &default_contract_spec());
        let contract_ok = matches!(outcome, VerificationOutcome::Proven { .. });
        self.contract_status = match outcome {
            VerificationOutcome::Proven { elapsed_us, .. } => {
                format!("Contract: Proven ({elapsed_us} us)")
            }
            VerificationOutcome::Counterexample { input_desc, detail } => {
                format!("Contract VIOLATION ({input_desc}): {detail}")
            }
            VerificationOutcome::FallbackRuntime { reason, fuzz_passed } => {
                format!("Contract Fallback ({fuzz_passed} fuzz ok: {reason})")
            }
        };

        // 4. WcetAnalyzer
        match WcetAnalyzer::analyze(&self.live_fn, &default_realtime_profile()) {
            Ok(report) => {
                self.wcet_status = format!(
                    "WCET: {} cyc ({:.4} us)",
                    report.worst_case_cycles, report.worst_case_us
                );
            }
            Err(err) => {
                self.wcet_status = format!("WCET ERR: {err}");
            }
        }

        // 5. Cranelift JIT compile + lock-free atomic hot-patch
        let (ptr, duration) = self
            .jit
            .compile_fn_ptr(&self.live_fn)
            .map_err(|e| format!("JIT compile failed: {e}"))?;
        self.last_compile_ms = duration.as_secs_f64() * 1000.0;
        self.dispatch.hot_patch(LIVE_KERNEL_SLOT, ptr);

        // Execute the freshly patched kernel with current inputs without resetting state
        let output = self
            .dispatch
            .call_i64_i64(
                LIVE_KERNEL_SLOT,
                self.live_state.input_a,
                self.live_state.input_b,
            )
            .ok_or_else(|| "dispatch slot missing after hot_patch".to_string())?;
        self.live_state.last_output = output;
        self.crdt_map.set(1, "last_output", output);

        // 6. Record verified checkpoint in TimeTravelLog
        self.tick += 1;
        let verified = type_ok && rev_ok && contract_ok && !self.live_state.quarantined;
        let short_hash = &hash.to_hex()[..12];
        self.time_travel.record(
            self.tick,
            CapabilityEvent::new(
                "hot_patch",
                format!(
                    "hash={short_hash} compile={:.3}ms out={output}",
                    self.last_compile_ms
                ),
            ),
            self.live_state.clone(),
            verified,
        );

        self.status_banner = format!(
            "Hot-patched {LIVE_KERNEL_SLOT} ({short_hash}) in {:.3} ms | preserved_execs={}",
            self.last_compile_ms, self.live_state.preserved_executions
        );
        Ok(())
    }

    /// Constructs and type-checks an `Expr::Log(Expr::SecretWrap(...))` probe to verify
    /// compile-time information-flow control (`SecretLeakForbidden`) rejection.
    pub fn run_secret_leak_probe(&self) -> Result<TypeExpr, TypeError> {
        let probe = FnDef {
            name: "secret_ifc_probe".to_string(),
            params: Vec::new(),
            return_type: TypeExpr::Unit,
            capabilities: CapabilityMask::PURE,
            body: Expr::Log(Box::new(Expr::SecretWrap(Box::new(Expr::IntLit(42))))),
        };
        TypeChecker::new().check_fn(&probe)
    }

    /// Mutates the binary AST structurally to `op` and hot-patches the live kernel.
    pub fn set_ast_operation(&mut self, op: LiveAstOp) -> Result<(), String> {
        self.current_op = op;
        let p0 = self
            .live_fn
            .params
            .first()
            .map(|p| p.name.as_str())
            .unwrap_or("a");
        let p1 = self
            .live_fn
            .params
            .get(1)
            .map(|p| p.name.as_str())
            .unwrap_or("b");
        self.live_fn.body = build_op_body(op, p0, p1);

        let hash = self.live_fn.semantic_hash();
        self.name_index
            .bind(to_store_lang(self.lang), self.live_fn.name.clone(), hash);
        self.rebuild_and_hot_patch()
    }

    /// Toggles `flag` inside `extra_cap`, updates `live_fn.capabilities`, and re-verifies/hot-patches.
    pub fn toggle_capability(&mut self, flag: CapabilityMask) -> Result<(), String> {
        if flag.is_pure() {
            self.extra_cap = CapabilityMask::PURE;
        } else if self.extra_cap.contains(flag) {
            self.extra_cap = CapabilityMask(self.extra_cap.0 & !flag.0);
        } else {
            self.extra_cap = self.extra_cap.union(flag);
        }
        self.live_fn.capabilities = self.extra_cap;
        self.rebuild_and_hot_patch()
    }

    /// Updates human-readable function and parameter names in `live_fn` and `NameIndex`
    /// without altering the alpha-equivalent BLAKE3 `semantic_hash()`.
    pub fn rename_symbol_live(&mut self, new_fn_name: String, new_p0: String, new_p1: String) {
        let fn_name = if new_fn_name.trim().is_empty() {
            self.live_fn.name.clone()
        } else {
            new_fn_name.trim().to_string()
        };
        let p0 = if new_p0.trim().is_empty() {
            self.live_fn.params[0].name.clone()
        } else {
            new_p0.trim().to_string()
        };
        let p1 = if new_p1.trim().is_empty() {
            self.live_fn.params[1].name.clone()
        } else {
            new_p1.trim().to_string()
        };

        self.live_fn.name = fn_name.clone();
        if let Some(param0) = self.live_fn.params.get_mut(0) {
            param0.name = p0.clone();
        }
        if let Some(param1) = self.live_fn.params.get_mut(1) {
            param1.name = p1.clone();
        }
        relabel_local_vars(&mut self.live_fn.body, &p0, &p1);

        let hash = self.live_fn.semantic_hash();
        self.vault.insert(self.live_fn.clone());
        self.name_index
            .bind(to_store_lang(self.lang), fn_name, hash);

        let diff = semantic_diff(&self.baseline_fn, &self.live_fn);
        self.status_banner = format!(
            "Renamed symbols; hash={} ({diff})",
            &hash.to_hex()[..12]
        );
    }

    /// Executes the active JIT kernel via `AtomicDispatchTable`, increments `preserved_executions`,
    /// updates `crdt_map`, appends to `history`, and records a `TimeTravelLog` snapshot.
    pub fn execute_live_step(&mut self) {
        let output = self
            .dispatch
            .call_i64_i64(
                LIVE_KERNEL_SLOT,
                self.live_state.input_a,
                self.live_state.input_b,
            )
            .unwrap_or(self.live_state.last_output);

        self.tick += 1;
        self.live_state.preserved_executions += 1;
        self.live_state.last_output = output;
        self.live_state.history.push((self.tick, output));
        if self.live_state.history.len() > 256 {
            let overflow = self.live_state.history.len() - 256;
            self.live_state.history.drain(0..overflow);
        }

        self.crdt_map
            .set(1, "executions", self.live_state.preserved_executions as i64);
        self.crdt_map.set(1, "last_output", output);

        self.time_travel.record(
            self.tick,
            CapabilityEvent::new(
                "exec_step",
                format!(
                    "a={}, b={} -> {output} (execs={})",
                    self.live_state.input_a,
                    self.live_state.input_b,
                    self.live_state.preserved_executions
                ),
            ),
            self.live_state.clone(),
            !self.live_state.quarantined,
        );
    }

    /// Rewinds and branches the timeline to `tick`, deterministically restoring `live_state`.
    pub fn rewind_to_tick(&mut self, tick: u64) -> Result<(), String> {
        let restored = self
            .time_travel
            .branch_from(tick)
            .ok_or_else(|| format!("no timeline snapshot at or before tick {tick}"))?;
        self.live_state = restored;
        self.tick = tick;
        self.crdt_map
            .set(1, "executions", self.live_state.preserved_executions as i64);
        self.crdt_map
            .set(1, "last_output", self.live_state.last_output);
        self.status_banner = format!(
            "Time-travel branched to tick {tick} (preserved_execs={})",
            self.live_state.preserved_executions
        );
        Ok(())
    }

    /// Simulates a contract violation anomaly, quarantines and rolls back via `ImmuneSupervisor`,
    /// restores clean state, and applies a verified hotfix recovery.
    pub fn simulate_anomaly_and_heal(&mut self) -> Result<(), String> {
        self.tick += 1;
        let fault_tick = self.tick;
        self.live_state.quarantined = true;

        let mut restored = self
            .immune
            .handle_fault(
                LIVE_KERNEL_SLOT,
                FaultKind::ContractViolation,
                fault_tick,
                &mut self.time_travel,
            )
            .map_err(|e| format!("immune handle_fault failed: {e}"))?;
        restored.quarantined = false;
        self.live_state = restored;

        let patch_hash = self.live_fn.semantic_hash();
        self.immune
            .apply_verified_hotfix(LIVE_KERNEL_SLOT, patch_hash, fault_tick)
            .map_err(|e| format!("immune apply_verified_hotfix failed: {e}"))?;

        self.tick = fault_tick + 1;
        self.time_travel.record(
            self.tick,
            CapabilityEvent::new(
                "immune_recovery",
                format!("healed hash={}", &patch_hash.to_hex()[..12]),
            ),
            self.live_state.clone(),
            true,
        );

        self.status_banner = format!(
            "Immune self-healed at tick {fault_tick} (canary={})",
            &patch_hash.to_hex()[..12]
        );
        Ok(())
    }

    /// Persists the active `live_fn` into an `.ahsr` binary file at `path` via [`AhsareVault`].
    pub fn save_ahsr_file(&self, path: &Path) -> Result<(), String> {
        let mut export_vault = AhsareVault::new();
        export_vault.insert(self.live_fn.clone());
        export_vault
            .save_ahsr("ahsare_studio", path)
            .map_err(|e| format!("failed to save .ahsr: {e}"))
    }

    /// Loads an `.ahsr` binary vault from `path`, selects the active kernel, and hot-patches it.
    pub fn load_ahsr_file(&mut self, path: &Path) -> Result<(), String> {
        let loaded_vault =
            AhsareVault::load_ahsr(path).map_err(|e| format!("failed to load .ahsr: {e}"))?;

        let selected = if loaded_vault.len() == 1 {
            loaded_vault.iter().next().map(|(_, f)| f.clone())
        } else {
            let current_hash = self.live_fn.semantic_hash();
            loaded_vault.get(&current_hash).cloned().or_else(|| {
                let mut candidates: Vec<(NodeHash, FnDef)> = loaded_vault
                    .iter()
                    .filter(|(_, f)| {
                        f.params.len() == 2
                            && f.params.iter().all(|p| p.ty == TypeExpr::Int64)
                            && f.return_type == TypeExpr::Int64
                    })
                    .map(|(h, f)| (*h, f.clone()))
                    .collect();
                candidates.sort_by_key(|(h, _)| *h);
                candidates.into_iter().next().map(|(_, f)| f)
            })
        }
        .ok_or_else(|| "loaded .ahsr contains no 2-arg i64 kernel".to_string())?;

        for (_, func) in loaded_vault.iter() {
            self.vault.insert(func.clone());
        }
        self.live_fn = selected;
        if let Some(op) = infer_op_from_body(&self.live_fn.body) {
            self.current_op = op;
        }
        self.extra_cap = self.live_fn.capabilities;
        let hash = self.live_fn.semantic_hash();
        self.name_index.bind(
            to_store_lang(self.lang),
            self.live_fn.name.clone(),
            hash,
        );
        self.rebuild_and_hot_patch()?;
        self.status_banner = format!(
            "Loaded .ahsr from {} (hash={})",
            path.display(),
            &hash.to_hex()[..12]
        );
        Ok(())
    }

    /// Returns the clean-code projection for `live_fn` in the active language.
    pub fn projected_clean_code(&self) -> String {
        project_clean_code(&self.live_fn, self.lang)
    }

    /// Returns the Mermaid `flowchart TD` graph projection for `live_fn`.
    pub fn projected_mermaid_graph(&self) -> String {
        project_mermaid_graph(&self.live_fn)
    }

    /// Returns the alpha-equivalent semantic diff between `baseline_fn` and `live_fn`.
    pub fn current_semantic_diff(&self) -> SemanticDiff {
        semantic_diff(&self.baseline_fn, &self.live_fn)
    }

    /// Emits C89, WAT, OpenQASM 3.0, and Energy telemetry for `live_fn`.
    pub fn universal_targets_report(&self) -> UniversalTargets {
        let c89 = emit_c89(&self.live_fn, self.opt_profile)
            .unwrap_or_else(|e| format!("/* C89 error: {e} */"));
        let wat = emit_wat(&self.live_fn).unwrap_or_else(|e| format!(";; WAT error: {e}"));
        let qasm = emit_openqasm3(
            self.quantum.num_qubits(),
            &[QGate::H(0), QGate::Cx(0, 1), QGate::MeasureAll],
        );
        let energy = estimate_energy(&self.live_fn, self.opt_profile);
        UniversalTargets {
            c89,
            wat,
            qasm,
            energy,
        }
    }

    /// Runs an end-to-end headless verification suite exercising every Ahsare subsystem.
    pub fn headless_self_test() -> Result<String, String> {
        let mut engine = Self::new()?;

        // 1. AST hash invariance on rename
        let hash_before = engine.live_fn.semantic_hash();
        engine.rename_symbol_live(
            "topla_cekirdek".to_string(),
            "x".to_string(),
            "y".to_string(),
        );
        if engine.live_fn.semantic_hash() != hash_before {
            return Err("rename altered semantic_hash".to_string());
        }
        if engine.current_semantic_diff() != SemanticDiff::RenamedOnly {
            return Err(format!(
                "expected SemanticDiff::RenamedOnly after rename, got {:?}",
                engine.current_semantic_diff()
            ));
        }

        // 2. TypeCheck
        let checked_ty = TypeChecker::new()
            .check_fn(&engine.live_fn)
            .map_err(|e| format!("TypeChecker failed: {e}"))?;
        if checked_ty != TypeExpr::Int64 {
            return Err(format!("expected Int64 return type, got {checked_ty:?}"));
        }

        // 3. secret<T> IFC rejection check
        match engine.run_secret_leak_probe() {
            Err(TypeError::SecretLeakForbidden) => {}
            other => {
                return Err(format!(
                    "expected TypeError::SecretLeakForbidden, got {other:?}"
                ))
            }
        }

        // 4. Contract verification
        match ContractVerifier::verify(&engine.live_fn, &default_contract_spec()) {
            VerificationOutcome::Proven { .. } => {}
            other => return Err(format!("expected Proven contract, got {other:?}")),
        }

        // 5. WCET check
        let wcet = WcetAnalyzer::analyze(&engine.live_fn, &default_realtime_profile())
            .map_err(|e| format!("WCET failed: {e}"))?;
        if !wcet.within_budget {
            return Err("WCET exceeded budget".to_string());
        }

        // 6. JIT hot-patch Add -> Mul preserving preserved_executions
        engine.live_state.input_a = 6;
        engine.live_state.input_b = 7;
        engine.execute_live_step();
        if engine.live_state.last_output != 13 || engine.live_state.preserved_executions != 1 {
            return Err(format!(
                "unexpected Add step output={} execs={}",
                engine.live_state.last_output, engine.live_state.preserved_executions
            ));
        }
        let rewind_target_tick = engine.tick;
        engine.execute_live_step();
        if engine.live_state.preserved_executions != 2 {
            return Err("expected preserved_executions == 2".to_string());
        }

        engine.set_ast_operation(LiveAstOp::Mul)?;
        if engine.live_state.preserved_executions != 2 {
            return Err("hot-patch reset preserved_executions".to_string());
        }
        if engine.live_state.last_output != 42 {
            return Err(format!(
                "expected 6 * 7 = 42 after hot-patch, got {}",
                engine.live_state.last_output
            ));
        }
        engine.execute_live_step();
        if engine.live_state.preserved_executions != 3 {
            return Err("expected preserved_executions == 3".to_string());
        }

        // 7. Time-Travel rewind
        engine.rewind_to_tick(rewind_target_tick)?;
        if engine.live_state.preserved_executions != 1 {
            return Err(format!(
                "expected preserved_executions == 1 after rewind, got {}",
                engine.live_state.preserved_executions
            ));
        }

        // 8. Self-Healing anomaly + recovery
        engine.simulate_anomaly_and_heal()?;
        if engine.immune.is_quarantined(LIVE_KERNEL_SLOT) || engine.live_state.quarantined {
            return Err("kernel remained quarantined after heal".to_string());
        }
        if engine.immune.history().len() < 3 {
            return Err("expected quarantine + rollback + canary_recovery events".to_string());
        }

        // 9. C89 + WAT + OpenQASM 3.0 + Energy emission
        let targets = engine.universal_targets_report();
        if !targets.c89.contains("long ") || !targets.wat.contains("(module") {
            return Err("invalid C89 or WAT codegen output".to_string());
        }
        if !targets.qasm.contains("OPENQASM 3.0;") || targets.energy.estimated_pj <= 0.0 {
            return Err("invalid OpenQASM 3.0 or energy output".to_string());
        }

        // 10. Bell state [0.5, 0.0, 0.0, 0.5]
        let probs = engine.quantum.probabilities();
        let expected = [0.5_f64, 0.0, 0.0, 0.5];
        if probs.len() != 4
            || probs
                .iter()
                .zip(expected)
                .any(|(actual, exp)| (actual - exp).abs() > 1e-9)
        {
            return Err(format!("unexpected Bell state probs: {probs:?}"));
        }

        // 11. .ahsr temp file round-trip
        let tmp_path = std::env::temp_dir().join(format!(
            "ahsare_studio_self_test_{}.ahsr",
            std::process::id()
        ));
        engine.save_ahsr_file(&tmp_path)?;
        let mut reloaded = Self::new()?;
        let load_res = reloaded.load_ahsr_file(&tmp_path);
        let _ = std::fs::remove_file(&tmp_path);
        load_res?;
        if reloaded.live_fn.semantic_hash() != engine.live_fn.semantic_hash() {
            return Err(".ahsr reload semantic hash mismatch".to_string());
        }

        Ok(format!(
            "PASS | hash={} | jit={:.3}ms | mul=42 | execs_preserved=true | bell=[0.5,0,0,0.5] | energy={:.2}pJ | ahsr=ok",
            &engine.live_fn.semantic_hash().to_hex()[..12],
            engine.last_compile_ms,
            targets.energy.estimated_pj
        ))
    }
}

/// Bundled universal codegen & energy output for UI display and verification.
#[derive(Clone, Debug)]
pub struct UniversalTargets {
    /// Emitted C89/POSIX source.
    pub c89: String,
    /// Emitted WebAssembly Text source.
    pub wat: String,
    /// Emitted OpenQASM 3.0 Bell-state circuit.
    pub qasm: String,
    /// Estimated energy consumption report.
    pub energy: EnergyReport,
}

/// Default symbolic contract bounds for the live 2-parameter `i64` kernel.
pub const fn default_contract_spec() -> ContractSpec {
    ContractSpec {
        min_param0: -100,
        max_param0: 100,
        min_result: Some(-1_000_000),
        max_result: Some(1_000_000),
        max_solver_ms: 50,
    }
}

/// Default real-time WCET profile for the live kernel.
pub const fn default_realtime_profile() -> RealtimeProfile {
    RealtimeProfile {
        target: TargetCpu::X86_64,
        max_us: 10,
        forbid_alloc: true,
    }
}

fn to_store_lang(lang: Lang) -> StoreLang {
    match lang {
        Lang::En => StoreLang::En,
        Lang::Tr => StoreLang::Tr,
    }
}

fn build_op_body(op: LiveAstOp, p0: &str, p1: &str) -> Expr {
    let var_a = || Expr::LocalVar {
        name: p0.to_string(),
        debruijn_idx: 0,
    };
    let var_b = || Expr::LocalVar {
        name: p1.to_string(),
        debruijn_idx: 1,
    };

    match op {
        LiveAstOp::Add => Expr::Return(Box::new(Expr::BinOp {
            op: BinOp::Add,
            left: Box::new(var_a()),
            right: Box::new(var_b()),
        })),
        LiveAstOp::Sub => Expr::Return(Box::new(Expr::BinOp {
            op: BinOp::Sub,
            left: Box::new(var_a()),
            right: Box::new(var_b()),
        })),
        LiveAstOp::Mul => Expr::Return(Box::new(Expr::BinOp {
            op: BinOp::Mul,
            left: Box::new(var_a()),
            right: Box::new(var_b()),
        })),
        LiveAstOp::SafeDiv => Expr::If {
            cond: Box::new(Expr::BinOp {
                op: BinOp::Gt,
                left: Box::new(var_b()),
                right: Box::new(Expr::IntLit(0)),
            }),
            then_branch: Box::new(Expr::Block(vec![Expr::Return(Box::new(Expr::BinOp {
                op: BinOp::Div,
                left: Box::new(var_a()),
                right: Box::new(var_b()),
            }))])),
            else_branch: Box::new(Expr::Block(vec![Expr::If {
                cond: Box::new(Expr::BinOp {
                    op: BinOp::Lt,
                    left: Box::new(var_b()),
                    right: Box::new(Expr::IntLit(0)),
                }),
                then_branch: Box::new(Expr::Block(vec![Expr::Return(Box::new(Expr::BinOp {
                    op: BinOp::Div,
                    left: Box::new(var_a()),
                    right: Box::new(var_b()),
                }))])),
                else_branch: Box::new(Expr::Block(vec![Expr::Return(Box::new(Expr::IntLit(0)))])),
            }])),
        },
        LiveAstOp::AbsDiffIf => Expr::If {
            cond: Box::new(Expr::BinOp {
                op: BinOp::Gt,
                left: Box::new(var_a()),
                right: Box::new(var_b()),
            }),
            then_branch: Box::new(Expr::Block(vec![Expr::Return(Box::new(Expr::BinOp {
                op: BinOp::Sub,
                left: Box::new(var_a()),
                right: Box::new(var_b()),
            }))])),
            else_branch: Box::new(Expr::Block(vec![Expr::Return(Box::new(Expr::BinOp {
                op: BinOp::Sub,
                left: Box::new(var_b()),
                right: Box::new(var_a()),
            }))])),
        },
    }
}

fn infer_op_from_body(body: &Expr) -> Option<LiveAstOp> {
    match body {
        Expr::Return(inner) => match inner.as_ref() {
            Expr::BinOp { op: BinOp::Add, .. } => Some(LiveAstOp::Add),
            Expr::BinOp { op: BinOp::Sub, .. } => Some(LiveAstOp::Sub),
            Expr::BinOp { op: BinOp::Mul, .. } => Some(LiveAstOp::Mul),
            _ => None,
        },
        Expr::If { cond, .. } => match cond.as_ref() {
            Expr::BinOp {
                op: BinOp::Gt,
                left,
                right,
            } => match (left.as_ref(), right.as_ref()) {
                (Expr::LocalVar { debruijn_idx: 1, .. }, Expr::IntLit(0)) => Some(LiveAstOp::SafeDiv),
                (
                    Expr::LocalVar { debruijn_idx: 0, .. },
                    Expr::LocalVar { debruijn_idx: 1, .. },
                ) => Some(LiveAstOp::AbsDiffIf),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}

fn relabel_local_vars(expr: &mut Expr, p0: &str, p1: &str) {
    match expr {
        Expr::LocalVar { name, debruijn_idx } => {
            if *debruijn_idx == 0 {
                *name = p0.to_string();
            } else if *debruijn_idx == 1 {
                *name = p1.to_string();
            }
        }
        Expr::Let { value, .. } | Expr::SecretWrap(value) | Expr::Log(value) | Expr::QubitMeasure(value) | Expr::Return(value) => {
            relabel_local_vars(value, p0, p1);
        }
        Expr::SyncWrite { value, .. } => relabel_local_vars(value, p0, p1),
        Expr::BinOp { left, right, .. } | Expr::CtEq(left, right) => {
            relabel_local_vars(left, p0, p1);
            relabel_local_vars(right, p0, p1);
        }
        Expr::If {
            cond,
            then_branch,
            else_branch,
        } => {
            relabel_local_vars(cond, p0, p1);
            relabel_local_vars(then_branch, p0, p1);
            relabel_local_vars(else_branch, p0, p1);
        }
        Expr::Call { args, .. } | Expr::Block(args) => {
            for item in args {
                relabel_local_vars(item, p0, p1);
            }
        }
        Expr::IntLit(_) | Expr::FloatLit(_) | Expr::BoolLit(_) | Expr::QubitNew | Expr::SyncRead { .. } => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headless_self_test_passes_end_to_end() {
        let report = StudioEngine::headless_self_test().expect("headless_self_test should pass");
        assert!(report.starts_with("PASS |"));
    }

    #[test]
    fn hot_patch_preserves_state_and_history() {
        let mut engine = StudioEngine::new().expect("engine init");
        engine.live_state.input_a = 10;
        engine.live_state.input_b = 4;
        engine.execute_live_step();
        engine.execute_live_step();
        assert_eq!(engine.live_state.preserved_executions, 2);
        assert_eq!(engine.live_state.history.len(), 2);
        assert_eq!(engine.live_state.last_output, 14);

        engine
            .set_ast_operation(LiveAstOp::Sub)
            .expect("hot patch Sub");
        assert_eq!(engine.live_state.preserved_executions, 2);
        assert_eq!(engine.live_state.history.len(), 2);
        assert_eq!(engine.live_state.last_output, 6);

        engine
            .set_ast_operation(LiveAstOp::SafeDiv)
            .expect("hot patch SafeDiv");
        engine.live_state.input_b = 0;
        engine.execute_live_step();
        assert_eq!(engine.live_state.last_output, 0);
        assert_eq!(engine.live_state.preserved_executions, 3);

        engine
            .set_ast_operation(LiveAstOp::AbsDiffIf)
            .expect("hot patch AbsDiffIf");
        engine.live_state.input_a = -5;
        engine.live_state.input_b = 12;
        engine.execute_live_step();
        assert_eq!(engine.live_state.last_output, 17);
        assert_eq!(engine.live_state.preserved_executions, 4);
    }

    #[test]
    fn rename_preserves_semantic_hash_and_updates_projections() {
        let mut engine = StudioEngine::new().expect("engine init");
        let original_hash = engine.live_fn.semantic_hash();

        engine.rename_symbol_live("cekirdek".into(), "sol".into(), "sag".into());
        assert_eq!(engine.live_fn.semantic_hash(), original_hash);
        assert_eq!(engine.current_semantic_diff(), SemanticDiff::RenamedOnly);

        let clean_tr = engine.projected_clean_code();
        assert!(clean_tr.contains("işlev cekirdek(sol: i64, sag: i64)"));
        assert!(clean_tr.contains("sol + sag"));
    }

    #[test]
    fn capability_toggle_triggers_wcet_nondet_check() {
        let mut engine = StudioEngine::new().expect("engine init");
        assert!(engine.wcet_status.starts_with("WCET:"));

        engine
            .toggle_capability(CapabilityMask::NET)
            .expect("toggle NET");
        assert!(engine.wcet_status.contains("WCET ERR"));
        assert!(engine.wcet_status.contains("NET"));

        engine
            .toggle_capability(CapabilityMask::NET)
            .expect("untoggle NET");
        assert!(engine.wcet_status.starts_with("WCET:"));
    }

    #[test]
    fn time_travel_rewind_and_immune_self_heal() {
        let mut engine = StudioEngine::new().expect("engine init");
        engine.live_state.input_a = 9;
        engine.live_state.input_b = 3;
        engine.execute_live_step();
        let snap_tick = engine.tick;
        engine.execute_live_step();
        engine.execute_live_step();
        assert_eq!(engine.live_state.preserved_executions, 3);

        engine.rewind_to_tick(snap_tick).expect("rewind");
        assert_eq!(engine.live_state.preserved_executions, 1);

        engine.simulate_anomaly_and_heal().expect("heal");
        assert!(!engine.immune.is_quarantined(LIVE_KERNEL_SLOT));
        assert!(!engine.live_state.quarantined);
        assert!(engine
            .immune
            .history()
            .iter()
            .any(|ev| ev.action.starts_with("canary_recovery:")));
    }
}
