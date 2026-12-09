//! Headless-testable core engine driving Ahsare Studio and `--headless-check`.

use ahsare_ast::{BinOp, CapabilityMask, Expr, FnDef, NodeHash, Ownership, Param, TypeExpr};
use ahsare_cegis::{CegisSynthesizer, IntentSpec, SynthesizedResult};
use ahsare_codegen::{
    emit_c89, emit_openqasm3, emit_wat, estimate_energy, EnergyReport, OptimizeProfile, QGate,
};
use ahsare_compiler::{emit_wasm_binary, package_wasm_web_app, BuildReport};
use ahsare_contracts::{
    ContractSpec, ContractVerifier, QuantumSimulator, RealtimeProfile, TargetCpu,
    VerificationOutcome, WcetAnalyzer,
};
use ahsare_jit::{AhsareJit, AtomicDispatchTable};
use ahsare_lang::{AhsareInterpreter, LangError, UiNode, Value};
use ahsare_mesh::{
    HttpMethod, MeshExecutionReport, MeshNode, MeshTask, PlanetaryMesh, QueryEngine, QueryRecord,
    RouteDef, RouteTable,
};
use ahsare_mlir::{
    autodiff_mse_linear, compile_native_executable, emit_llvm_ir, emit_mlir_dialects,
    AutodiffResult, NativeBuildReport, Tensor2D,
};
use ahsare_net::{AhsareHttpServer, CrdtPeerSync, HttpLogEntry, RouteHandler};
use ahsare_packager::{package_ahsr_bundle, package_standalone_web_app, PackageReport, WebWidgetSpec};
use ahsare_polyglot::{ForeignEcosystem, ForeignImport, PolyglotSandbox};
use ahsare_projection::{
    project_clean_code, project_mermaid_graph, semantic_diff, Lang, SemanticDiff,
};
use ahsare_runtime::{
    CapabilityEvent, DeltaCrdtMap, FaultKind, ImmuneSupervisor, TimeTravelLog,
};
use ahsare_store::{AhsareVault, Lang as StoreLang, NameIndex, RevocationLedger};
use ahsare_types::{TypeChecker, TypeError};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Dispatch slot name used for the live JIT-compiled kernel function.
pub const LIVE_KERNEL_SLOT: &str = "live_kernel";

/// Top-level guided workflow scenarios presented in Ahsare Studio.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug)]
pub enum StudioScenario {
    /// Tab 0 (Default): Freeform bilingual live IDE with instant hot-reload, real HTTP server & packaging.
    FreeformLiveIde,
    /// Scenario 2: Projectional binary AST, symbol renaming, and stateful Cranelift JIT hot-patching.
    LiveHotPatch,
    /// Scenario 3: Turkish natural-language CEGIS synthesis and reverse-mode Tensor autodiff.
    AiCegisAndTensor,
    /// Scenario 4: Capability-sandboxed polyglot imports, `secret<T>` IFC, LINQ queries, and routing.
    SecurityAndPolyglot,
    /// Scenario 5: Quantum Bell simulator, Byzantine-resilient P2P mesh, and universal/native builds.
    QuantumMeshAndBuild,
}

impl StudioScenario {
    /// All guided scenarios in display order.
    pub const ALL: [Self; 5] = [
        Self::FreeformLiveIde,
        Self::LiveHotPatch,
        Self::AiCegisAndTensor,
        Self::SecurityAndPolyglot,
        Self::QuantumMeshAndBuild,
    ];

    /// Bilingual tab label for the top navigation bar.
    pub const fn tab_label(self, lang: Lang) -> &'static str {
        match (self, lang) {
            (Self::FreeformLiveIde, Lang::Tr) => "✍️ 1. Serbest Kod & Canlı Uygulama",
            (Self::FreeformLiveIde, Lang::En) => "✍️ 1. Freeform Live App",
            (Self::LiveHotPatch, Lang::Tr) => "⚡ 2. JIT & Sıcak Güncelleme",
            (Self::LiveHotPatch, Lang::En) => "⚡ 2. JIT & Hot-Patch",
            (Self::AiCegisAndTensor, Lang::Tr) => "🤖 3. AI Niyet & Tensör",
            (Self::AiCegisAndTensor, Lang::En) => "🤖 3. AI Intent & Tensor",
            (Self::SecurityAndPolyglot, Lang::Tr) => "🛡️ 4. Güvenlik & Kafes",
            (Self::SecurityAndPolyglot, Lang::En) => "🛡️ 4. Security & Sandbox",
            (Self::QuantumMeshAndBuild, Lang::Tr) => "⚛️ 5. Kuantum, Mesh & Derle",
            (Self::QuantumMeshAndBuild, Lang::En) => "⚛️ 5. Quantum, Mesh & Build",
        }
    }
}

/// Starter templates available in the Freeform Live IDE (Tab 0).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug)]
pub enum FreeformTemplate {
    /// 5-10 line Turkish live counter with `ekran`, `Button`, `Slider`, and `rota GET`.
    TurkishCounter,
    /// Dimensional unit protection demo (`USD`, `Meter`, `Second`, `Slider`).
    UnitBudgetUsd,
    /// Live HTTP API + task dashboard (`GET /api/durum`, `POST /api/artir`).
    LiveHttpApi,
    /// v0.3 showcase: `yapı`/`model`, `List`, `Map`, `için`/`for`, `table_insert`, and `json_encode`.
    ModelTableJson,
}

impl FreeformTemplate {
    /// All starter templates in display order.
    pub const ALL: [Self; 4] = [
        Self::TurkishCounter,
        Self::UnitBudgetUsd,
        Self::LiveHttpApi,
        Self::ModelTableJson,
    ];

    /// Bilingual chip label for the template selector.
    pub const fn label(self, lang: Lang) -> &'static str {
        match (self, lang) {
            (Self::TurkishCounter, Lang::Tr) => "🇹🇷 5 Satır Canlı Sayaç",
            (Self::TurkishCounter, Lang::En) => "🇹🇷 5-Line Live Counter",
            (Self::UnitBudgetUsd, Lang::Tr) => "💰 Bütçe & Birim Koruması (USD)",
            (Self::UnitBudgetUsd, Lang::En) => "💰 Budget & Unit Guard (USD)",
            (Self::LiveHttpApi, Lang::Tr) => "🌐 Canlı HTTP API + Görev Paneli",
            (Self::LiveHttpApi, Lang::En) => "🌐 Live HTTP API + Task Panel",
            (Self::ModelTableJson, Lang::Tr) => "📋 Görev Modeli, Döngü & JSON",
            (Self::ModelTableJson, Lang::En) => "📋 Model, Loop & JSON",
        }
    }

    /// Validated bilingual Ahsare source code for this starter template.
    pub const fn source(self) -> &'static str {
        match self {
            Self::TurkishCounter => {
                r#"eşzamanlı sayac = 0
eşzamanlı hedef = 10

ekran AnaEkran():
    Card:
        Title("Canlı Sayaç: {sayac}")
        Badge("Durum Korunuyor • Sıcak Yama")
        HStack:
            Button("Artır (+1)", || sayac += 1)
            Button("Sıfırla", || sayac = 0)
        Slider("Hedef", hedef, 1..50)
        Progress("İlerleme", sayac, hedef)

rota GET "/api/sayac": "Canlı Sayaç: {sayac}"
rota GET "/api/durum": "Canlı Sayaç: {sayac}"
"#
            }
            Self::UnitBudgetUsd => {
                r#"eşzamanlı adet = 5
değişken birim_fiyat = 120 USD
değişken mesafe = 100.0 Meter
değişken sure = 4.0 Second

işlev hiz_hesapla():
    döndür mesafe / sure

// Dene: `var hata = 50 Meter + 10 USD` yazarsan birim koruması engeller!
ekran ButceEkrani():
    Card:
        Title("Bütçe: {birim_fiyat * adet}")
        Badge("Birim Koruması Aktif (USD / Meter / Second)")
        Text("Birim Fiyat: {birim_fiyat} | Hız: {hiz_hesapla()}")
        HStack:
            Button("Adet +1", || adet += 1)
            Button("Adet -1", || adet -= 1)
        Slider("Adet", adet, 1..50)
        Progress("Kota", adet, 50)

rota GET "/api/durum": "Bütçe={birim_fiyat * adet} Hız={hiz_hesapla()}"
"#
            }
            Self::LiveHttpApi => {
                r#"eşzamanlı gorev_sayisi = 3
eşzamanlı oncelik = 5

ekran ApiPaneli():
    Card:
        Title("Canlı HTTP API & Görev Paneli")
        Badge("Aktif Görevler: {gorev_sayisi}")
        Text("Sunucuyu başlatıp GET /api/durum veya POST /api/artir dene!")
        HStack:
            Button("Görev Ekle (+1)", || gorev_sayisi += 1)
            Button("Tamamla (-1)", || gorev_sayisi -= 1)
        Slider("Öncelik", oncelik, 1..10)
        Progress("Kapasite", gorev_sayisi, 20)

route GET "/api/durum":
    return "gorevler={gorev_sayisi}, oncelik={oncelik}"

route POST "/api/artir":
    gorev_sayisi += 1
    return "artirildi -> gorevler={gorev_sayisi}"
"#
            }
            Self::ModelTableJson => {
                r#"yapı Gorev:
    ad: Metin
    puan: Tam = 10

eşzamanlı toplam = 0

işlev ozet_hazirla():
    eğer table_count("gorevler") == 0:
        table_insert("gorevler", Gorev(ad: "Derleyici"))
        table_insert("gorevler", Gorev(ad: "WebAssembly", puan: 20))
    tanım gorevler: List = table_all("gorevler")
    değişken tablo_puan = 0
    için g içinde gorevler:
        tablo_puan += g.puan
    tanım ozet = {"toplam": toplam, "tablo_puan": tablo_puan, "gorev_sayisi": gorevler.len()}
    döndür json_encode(ozet)

ekran AnaEkran():
    Card:
        Title("Görev Modeli, Döngü & JSON: {toplam}")
        Badge("yapı • Liste • Harita • için • Tablo • JSON")
        Button("Yeni Görev Ekle (+10)", || toplam += 10)
        Text("JSON Özeti: {ozet_hazirla()}")
        Progress("Hedef Puan", toplam, 100)

rota GET "/api/gorevler": ozet_hazirla()
"#
            }
        }
    }
}

/// Live state for Tab 0: Freeform Live IDE backed by `ahsare-lang`, `ahsare-net`, and `ahsare-packager`.
pub struct FreeformIdeState {
    /// Editable bilingual Ahsare source code.
    pub source: String,
    /// Thread-safe live interpreter shared with the optional embedded HTTP server.
    pub interpreter: Arc<Mutex<AhsareInterpreter>>,
    /// Latest Turkish diagnostic error when hot-reload fails (previous live UI stays intact).
    pub last_error: Option<String>,
    /// Latest hot-reload check & compile duration in milliseconds.
    pub last_reload_ms: f64,
    /// Optional running OS-TCP HTTP/1.1 server wired to `interpreter`.
    pub http_server: Option<AhsareHttpServer>,
    /// Base URL (`http://127.0.0.1:<port>`) when `http_server` is active.
    pub http_url: Option<String>,
    /// Summary of the most recent Web HTML / `.ahsr` export or HTTP action.
    pub last_export_status: String,
    /// Active starter template selection.
    pub active_template: FreeformTemplate,
}

impl FreeformIdeState {
    /// Initializes the Freeform Live IDE with the default Turkish live counter template.
    pub fn initial() -> Result<Self, String> {
        let tpl = FreeformTemplate::TurkishCounter;
        let source = tpl.source().to_string();
        let t0 = Instant::now();
        let interpreter = AhsareInterpreter::from_source(&source)
            .map_err(|e| format!("Freeform interpreter init failed: {e}"))?;
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;

        Ok(Self {
            source,
            interpreter: Arc::new(Mutex::new(interpreter)),
            last_error: None,
            last_reload_ms: elapsed_ms,
            http_server: None,
            http_url: None,
            last_export_status: String::new(),
            active_template: tpl,
        })
    }
}

/// Projection sub-view selectable in Scenario 1.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug)]
pub enum ViewMode {
    /// Bilingual Clean Code projection (`project_clean_code`).
    CleanCode,
    /// Structural Mermaid graph projection (`project_mermaid_graph`).
    NodeGraph,
    /// Alpha-equivalent BLAKE3 semantic diff (`semantic_diff`).
    SemanticDiff,
}

/// Export target tabs available in Scenario 4.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug)]
pub enum ExportTarget {
    /// Multi-dialect MLIR (`ahsare.core`, `ahsare.tensor`, `ahsare.secret`, `ahsare.quantum`).
    Mlir,
    /// LLVM IR (`.ll`).
    LlvmIr,
    /// WebAssembly Text (`.wat`).
    Wat,
    /// Portable C89/POSIX source.
    C89,
    /// OpenQASM 3.0 quantum circuit.
    OpenQasm,
}

impl ExportTarget {
    /// All export tabs in display order.
    pub const ALL: [Self; 5] = [
        Self::Mlir,
        Self::LlvmIr,
        Self::Wat,
        Self::C89,
        Self::OpenQasm,
    ];

    /// Display label for export tab selector.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Mlir => "MLIR",
            Self::LlvmIr => "LLVM IR",
            Self::Wat => "WebAssembly (.wat)",
            Self::C89 => "C89",
            Self::OpenQasm => "OpenQASM 3.0",
        }
    }
}

/// Supported live binary AST kernel operations selectable from the Studio UI.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug)]
pub enum LiveAstOp {
    /// `a + b`
    Add,
    /// `a * b`
    Mul,
    /// `a - b`
    Sub,
    /// Conditional absolute difference `if a > b { a - b } else { b - a }`.
    AbsDiffIf,
    /// Guarded division `if b > 0 { a / b } else { if b < 0 { a / b } else { 0 } }`.
    SafeDiv,
}

impl LiveAstOp {
    /// Returns all supported operations in display order.
    pub const ALL: [Self; 5] = [
        Self::Add,
        Self::Mul,
        Self::Sub,
        Self::AbsDiffIf,
        Self::SafeDiv,
    ];

    /// Friendly bilingual formula label for UI buttons.
    pub const fn button_label(self, lang: Lang) -> &'static str {
        match (self, lang) {
            (Self::Add, Lang::Tr) => "Topla (+)",
            (Self::Add, Lang::En) => "Add (+)",
            (Self::Mul, Lang::Tr) => "Çarp (*)",
            (Self::Mul, Lang::En) => "Multiply (*)",
            (Self::Sub, Lang::Tr) => "Fark (-)",
            (Self::Sub, Lang::En) => "Subtract (-)",
            (Self::AbsDiffIf, Lang::Tr) => "Mutlak Fark |a-b|",
            (Self::AbsDiffIf, Lang::En) => "Abs Diff |a-b|",
            (Self::SafeDiv, Lang::Tr) => "Güvenli Böl (a/b)",
            (Self::SafeDiv, Lang::En) => "Safe Div (a/b)",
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

/// Interactive reverse-mode autodiff training state backed by `ahsare-mlir`.
#[derive(Clone, Debug)]
pub struct AutodiffState {
    /// Input feature matrix `(2x2)`.
    pub inputs: Tensor2D,
    /// Target output matrix `(2x1)`.
    pub targets: Tensor2D,
    /// Trainable linear weights `(2x1)`.
    pub weights: Tensor2D,
    /// SGD learning rate.
    pub learning_rate: f64,
    /// Completed SGD step count.
    pub step_count: usize,
    /// Latest forward + backward autodiff output.
    pub last_result: AutodiffResult,
    /// Recorded MSE loss across steps.
    pub loss_history: Vec<f64>,
}

impl AutodiffState {
    /// Creates a deterministic 2-sample linear-ReLU regression task (`y = x0 + 2*x1`).
    pub fn initial() -> Result<Self, String> {
        let inputs = Tensor2D::new(2, 2, vec![1.0, 2.0, 2.0, 1.0])
            .map_err(|e| format!("autodiff inputs failed: {e}"))?;
        let targets = Tensor2D::new(2, 1, vec![5.0, 4.0])
            .map_err(|e| format!("autodiff targets failed: {e}"))?;
        let weights = Tensor2D::new(2, 1, vec![0.2, 0.3])
            .map_err(|e| format!("autodiff weights failed: {e}"))?;
        let last_result = autodiff_mse_linear(&inputs, &weights, &targets)
            .map_err(|e| format!("autodiff initial pass failed: {e}"))?;
        let initial_loss = last_result.loss;
        Ok(Self {
            inputs,
            targets,
            weights,
            learning_rate: 0.08,
            step_count: 0,
            last_result,
            loss_history: vec![initial_loss],
        })
    }
}

/// State for Scenario 2 CEGIS natural-language intent synthesis.
#[derive(Clone, Debug)]
pub struct CegisState {
    /// Natural-language intent prompt edited by the user.
    pub prompt: String,
    /// Latest verified synthesis result from `CegisSynthesizer`.
    pub last_result: Option<SynthesizedResult>,
    /// Latest synthesis error, if any.
    pub last_error: Option<String>,
}

/// State for Scenario 3 polyglot sandbox and `secret<T>` IFC checks.
#[derive(Clone, Debug)]
pub struct PolyglotState {
    /// Capability-enforcing foreign import sandbox.
    pub sandbox: PolyglotSandbox,
    /// Most recent guarded call outcome for `sklearn`.
    pub sklearn_status: Option<Result<String, String>>,
    /// Most recent guarded call outcome for `threejs`.
    pub threejs_status: Option<Result<String, String>>,
    /// Currently inspected foreign bridge stub alias.
    pub selected_stub_alias: String,
    /// Outcome of the latest `secret<T>` IFC leak probe.
    pub ifc_probe_status: String,
}

/// State for Scenario 3 built-in LINQ `QueryEngine` and `RouteTable`.
#[derive(Clone, Debug)]
pub struct MeshLinqState {
    /// In-memory records queried via `QueryEngine`.
    pub records: Vec<QueryRecord>,
    /// Minimum amount filter in cents.
    pub min_cents: i64,
    /// Whether inactive records are excluded.
    pub only_active: bool,
    /// Framework-free capability-checked HTTP route table.
    pub route_table: RouteTable,
    /// Latest route authorization check result.
    pub last_route_status: String,
    /// Planetary P2P compute mesh nodes.
    pub mesh: PlanetaryMesh,
    /// Latest distributed quorum execution report.
    pub last_mesh_report: Option<MeshExecutionReport>,
    /// Latest mesh execution error, if any.
    pub last_mesh_error: Option<String>,
}

/// State for Scenario 4 quantum circuit measurement, native binary, and WebAssembly export.
#[derive(Clone, Debug)]
pub struct QuantumBuildState {
    /// Latest sampled measurement bits from `QuantumSimulator::measure_all`.
    pub last_measurement: Option<Vec<u8>>,
    /// Monotonic deterministic PRNG seed for measurements.
    pub measure_seed: u64,
    /// Active codegen/IR export tab.
    pub export_target: ExportTarget,
    /// Latest compiled native executable report from `compile_native_executable`.
    pub native_build: Option<NativeBuildReport>,
    /// Latest native compilation error, if any.
    pub native_build_error: Option<String>,
    /// Latest real WebAssembly 1.0 binary or HTML+Wasm build report from `ahsare-compiler`.
    pub wasm_build: Option<BuildReport>,
    /// Latest WebAssembly compilation/packaging error, if any.
    pub wasm_build_error: Option<String>,
}

/// Pure headless-testable core driving Ahsare Studio and `--headless-check`.
pub struct StudioEngine {
    /// Active top-level guided scenario tab.
    pub active_scenario: StudioScenario,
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
    /// Active Scenario 1 projection sub-view.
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
    /// Tab 0: Freeform Live IDE state.
    pub freeform: FreeformIdeState,
    /// Scenario 2 CEGIS synthesis state.
    pub cegis: CegisState,
    /// Scenario 2 Tensor autodiff state.
    pub autodiff: AutodiffState,
    /// Scenario 3 Polyglot sandbox & IFC state.
    pub polyglot: PolyglotState,
    /// Scenario 3 & 4 LINQ, RouteTable & Planetary P2P Mesh state.
    pub mesh_linq: MeshLinqState,
    /// Scenario 4 Quantum & Native build state.
    pub quantum_build: QuantumBuildState,
}

impl StudioEngine {
    /// Initializes all 13 Ahsare crate subsystems, compiles the initial `a + b` kernel,
    /// prepares a 2-qubit Bell state, registers polyglot/mesh/route defaults, and records
    /// the initial `TimeTravelLog` checkpoint.
    pub fn new() -> Result<Self, String> {
        let mut vault = AhsareVault::new();
        let mut name_index = NameIndex::new();
        let revocation = RevocationLedger::new();
        let crdt_map = DeltaCrdtMap::new();
        let jit = AhsareJit::new().map_err(|e| format!("JIT init failed: {e}"))?;
        let dispatch = AtomicDispatchTable::new();
        let time_travel = TimeTravelLog::new();
        let immune = ImmuneSupervisor::new();

        let quantum = create_bell_simulator();

        let live_fn = FnDef {
            name: "hesapla_cekirdek".to_string(),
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

        let mut sandbox = PolyglotSandbox::new();
        sandbox.register_import(ForeignImport {
            ecosystem: ForeignEcosystem::Python,
            package: "scikit-learn".to_string(),
            alias: "sklearn".to_string(),
            allowed_caps: CapabilityMask::PURE,
        });
        sandbox.register_import(ForeignImport {
            ecosystem: ForeignEcosystem::Npm,
            package: "three".to_string(),
            alias: "threejs".to_string(),
            allowed_caps: CapabilityMask::PURE,
        });

        let mut route_table = RouteTable::new();
        route_table.register(RouteDef {
            method: HttpMethod::Get,
            path: "/health".to_string(),
            required_caps: CapabilityMask::PURE,
        });
        route_table.register(RouteDef {
            method: HttpMethod::Post,
            path: "/execute".to_string(),
            required_caps: CapabilityMask::NET | CapabilityMask::ENCLAVE,
        });

        let records = vec![
            QueryRecord {
                id: 101,
                label: "Kurumsal Bulut Aboneliği".to_string(),
                amount_cents: 4500,
                active: true,
            },
            QueryRecord {
                id: 102,
                label: "Eski Deneme Paketi".to_string(),
                amount_cents: 1800,
                active: false,
            },
            QueryRecord {
                id: 103,
                label: "Kuantum Simülasyon Birimi".to_string(),
                amount_cents: 3200,
                active: true,
            },
            QueryRecord {
                id: 104,
                label: "Sıfır-Güven Enklav Lisansı".to_string(),
                amount_cents: 2900,
                active: true,
            },
            QueryRecord {
                id: 105,
                label: "Arşivlenmiş Veri Aktarımı".to_string(),
                amount_cents: 950,
                active: false,
            },
            QueryRecord {
                id: 106,
                label: "Anlık Çekirdek Çağrı Paketi".to_string(),
                amount_cents: 1250,
                active: true,
            },
        ];

        let mut mesh = PlanetaryMesh::new();
        register_default_mesh_nodes(&mut mesh);

        let autodiff = AutodiffState::initial()?;
        let freeform = FreeformIdeState::initial()?;

        let mut engine = Self {
            active_scenario: StudioScenario::FreeformLiveIde,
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
            status_banner: "Ahsare Studio hazır".to_string(),
            cegis: CegisState {
                prompt: "iki sayıyı çarp".to_string(),
                last_result: None,
                last_error: None,
            },
            autodiff,
            polyglot: PolyglotState {
                sandbox,
                sklearn_status: None,
                threejs_status: None,
                selected_stub_alias: "sklearn".to_string(),
                ifc_probe_status: "Hazır — test etmek için düğmeye tıklayın".to_string(),
            },
            mesh_linq: MeshLinqState {
                records,
                min_cents: 1000,
                only_active: true,
                route_table,
                last_route_status: "Hazır — rota yetkilendirmesi test edilebilir".to_string(),
                mesh,
                last_mesh_report: None,
                last_mesh_error: None,
            },
            quantum_build: QuantumBuildState {
                last_measurement: None,
                measure_seed: 1,
                export_target: ExportTarget::Mlir,
                native_build: None,
                native_build_error: None,
                wasm_build: None,
                wasm_build_error: None,
            },
            freeform,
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

        let checker = TypeChecker::new();
        let live_type_res = checker.check_fn(&self.live_fn);
        let type_ok = live_type_res.is_ok();
        self.type_status = match live_type_res {
            Ok(ty) => {
                if self.secret_leak_test {
                    match self.run_secret_leak_probe() {
                        Err(TypeError::SecretLeakForbidden) => {
                            "IFC ENGELLEDİ: SecretLeakForbidden".to_string()
                        }
                        Err(other) => format!("IFC Hata: {other}"),
                        Ok(_) => "IFC Beklenmeyen Ok".to_string(),
                    }
                } else {
                    format!("Tip: OK ({ty:?})")
                }
            }
            Err(err) => format!("Tip HATA: {err}"),
        };

        let rev_ok = match self.revocation.check(&hash) {
            Ok(()) => {
                self.revocation_status = format!("İptal: Temiz ({})", self.revocation.len());
                true
            }
            Err(err) => {
                let latest = self.revocation.resolve_latest(hash);
                self.revocation_status =
                    format!("İPTAL ({err}) -> {}", &latest.to_hex()[..8]);
                false
            }
        };

        let outcome = ContractVerifier::verify(&self.live_fn, &default_contract_spec());
        let contract_ok = matches!(outcome, VerificationOutcome::Proven { .. });
        self.contract_status = match outcome {
            VerificationOutcome::Proven { elapsed_us, .. } => {
                format!("Sözleşme: Kanıtlandı ({elapsed_us} µs)")
            }
            VerificationOutcome::Counterexample { input_desc, detail } => {
                format!("Sözleşme İHLAL ({input_desc}): {detail}")
            }
            VerificationOutcome::FallbackRuntime {
                reason,
                fuzz_passed,
            } => {
                format!("Sözleşme Fallback ({fuzz_passed} test: {reason})")
            }
        };

        match WcetAnalyzer::analyze(&self.live_fn, &default_realtime_profile()) {
            Ok(report) => {
                self.wcet_status = format!(
                    "WCET: {} cyc ({:.4} µs)",
                    report.worst_case_cycles, report.worst_case_us
                );
            }
            Err(err) => {
                self.wcet_status = format!("WCET ERR: {err}");
            }
        }

        let (ptr, duration) = self
            .jit
            .compile_fn_ptr(&self.live_fn)
            .map_err(|e| format!("JIT compile failed: {e}"))?;
        self.last_compile_ms = duration.as_secs_f64() * 1000.0;
        self.dispatch.hot_patch(LIVE_KERNEL_SLOT, ptr);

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
            "Sıcak yama {LIVE_KERNEL_SLOT} ({short_hash}) {:.3} ms | korunan_sayaç={}",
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

    /// Runs the `secret<T>` IFC leak probe and updates `polyglot.ifc_probe_status`.
    pub fn trigger_ifc_probe(&mut self) {
        self.polyglot.ifc_probe_status = match self.run_secret_leak_probe() {
            Err(TypeError::SecretLeakForbidden) => {
                "ENGELLEDİ: TypeError::SecretLeakForbidden (gizli veri loglanamaz!)".to_string()
            }
            Err(other) => format!("ENGELLEDİ: {other}"),
            Ok(_) => "Beklenmeyen izin".to_string(),
        };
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
            "Sembol yeniden adlandırıldı; hash={} ({diff})",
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
            "Zaman yolculuğu tick={tick} noktasına dallandı (korunan_sayaç={})",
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
            "Bağışıklık tick={fault_tick} anında iyileşti (canary={})",
            &patch_hash.to_hex()[..12]
        );
        Ok(())
    }

    /// Synthesizes a verified AST from a Turkish or English natural-language `prompt`
    /// via `CegisSynthesizer::synthesize` and hot-patches the live Cranelift JIT kernel
    /// without resetting `live_state.preserved_executions`.
    pub fn synthesize_and_hot_patch(&mut self, prompt: &str) -> Result<SynthesizedResult, String> {
        self.cegis.prompt = prompt.to_string();
        let normalized_prompt = normalize_cegis_prompt(prompt);
        let contract = contract_for_prompt(&normalized_prompt);
        let spec = IntentSpec {
            prompt: normalized_prompt,
            contract,
            fn_name: sanitize_fn_ident(&self.live_fn.name),
        };

        match CegisSynthesizer::synthesize(&spec) {
            Ok(result) => {
                if result.func.params.len() == 2 {
                    let mut patched = result.func.clone();
                    patched.body = ensure_return_tail(patched.body);
                    self.live_fn = patched;
                    if let Some(op) = infer_op_from_body(&self.live_fn.body) {
                        self.current_op = op;
                    }
                    self.extra_cap = self.live_fn.capabilities;
                    self.rebuild_and_hot_patch()?;
                }
                self.cegis.last_error = None;
                self.cegis.last_result = Some(result.clone());
                self.status_banner = format!(
                    "CEGIS sentezledi ({} yineleme, {} elendi) -> JIT sıcak yama tamam!",
                    result.iterations, result.counterexamples_pruned
                );
                Ok(result)
            }
            Err(err) => {
                let msg = err.to_string();
                self.cegis.last_error = Some(msg.clone());
                Err(msg)
            }
        }
    }

    /// Runs one reverse-mode SGD training step on `autodiff` using `ahsare_mlir::autodiff_mse_linear`.
    pub fn step_autodiff_sgd(&mut self) -> Result<AutodiffResult, String> {
        let current = autodiff_mse_linear(
            &self.autodiff.inputs,
            &self.autodiff.weights,
            &self.autodiff.targets,
        )
        .map_err(|e| format!("autodiff forward/backward failed: {e}"))?;

        for (w, g) in self
            .autodiff
            .weights
            .data
            .iter_mut()
            .zip(current.grad_weights.data.iter())
        {
            *w -= self.autodiff.learning_rate * g;
        }

        let updated = autodiff_mse_linear(
            &self.autodiff.inputs,
            &self.autodiff.weights,
            &self.autodiff.targets,
        )
        .map_err(|e| format!("autodiff post-step eval failed: {e}"))?;

        self.autodiff.step_count += 1;
        self.autodiff.loss_history.push(updated.loss);
        if self.autodiff.loss_history.len() > 64 {
            let overflow = self.autodiff.loss_history.len() - 64;
            self.autodiff.loss_history.drain(0..overflow);
        }
        self.autodiff.last_result = updated.clone();
        self.status_banner = format!(
            "Tensör SGD adım #{}: MSE loss = {:.6}",
            self.autodiff.step_count, updated.loss
        );
        Ok(updated)
    }

    /// Resets the Scenario 2 Tensor autodiff weights and loss history.
    pub fn reset_autodiff(&mut self) -> Result<(), String> {
        self.autodiff = AutodiffState::initial()?;
        self.status_banner = "Tensör ağırlıkları başlangıç değerine sıfırlandı".to_string();
        Ok(())
    }

    /// Invokes a sandboxed foreign symbol via `PolyglotSandbox::invoke_guarded` and records the outcome.
    pub fn invoke_polyglot_guarded(
        &mut self,
        alias: &str,
        symbol: &str,
        required_caps: CapabilityMask,
    ) -> Result<String, String> {
        let res = self
            .polyglot
            .sandbox
            .invoke_guarded(alias, symbol, required_caps)
            .map_err(|e| format!("ENGELLEDİ: {e}"));

        match alias {
            "sklearn" => self.polyglot.sklearn_status = Some(res.clone()),
            "threejs" => self.polyglot.threejs_status = Some(res.clone()),
            _ => {}
        }
        res
    }

    /// Returns filtered and descending-sorted LINQ records from `QueryEngine`.
    pub fn linq_filtered_records(&self) -> Vec<QueryRecord> {
        QueryEngine::filter_sort_desc(
            &self.mesh_linq.records,
            self.mesh_linq.min_cents,
            self.mesh_linq.only_active,
        )
    }

    /// Returns the total `amount_cents` for the active LINQ filter.
    pub fn linq_filtered_sum_cents(&self) -> i64 {
        let filtered = self.linq_filtered_records();
        QueryEngine::sum_cents(&filtered)
    }

    /// Checks `RouteTable::authorize_dispatch` and records the result in `last_route_status`.
    pub fn test_route_dispatch(
        &mut self,
        method: HttpMethod,
        path: &str,
        caller_caps: CapabilityMask,
    ) -> Result<(), String> {
        match self
            .mesh_linq
            .route_table
            .authorize_dispatch(method, path, caller_caps)
        {
            Ok(()) => {
                self.mesh_linq.last_route_status = format!(
                    "İZİN VERİLDİ: {method:?} {path} (caller={caller_caps})"
                );
                Ok(())
            }
            Err(err) => {
                let msg = format!("ENGELLEDİ: {err}");
                self.mesh_linq.last_route_status = msg.clone();
                Err(msg)
            }
        }
    }

    /// Resets the 3-node Planetary P2P Mesh (2 honest + 1 Byzantine node).
    pub fn reset_planetary_mesh(&mut self) {
        self.mesh_linq.mesh = PlanetaryMesh::new();
        register_default_mesh_nodes(&mut self.mesh_linq.mesh);
        self.mesh_linq.last_mesh_report = None;
        self.mesh_linq.last_mesh_error = None;
    }

    /// Executes the live kernel across 3 mesh nodes (including 1 Byzantine node), verifying
    /// majority quorum and automatically quarantining the dissenting node.
    pub fn run_planetary_mesh_demo(&mut self) -> Result<MeshExecutionReport, String> {
        let active_count = self
            .mesh_linq
            .mesh
            .nodes()
            .iter()
            .filter(|n| !n.quarantined)
            .count();
        if active_count < 3 {
            self.reset_planetary_mesh();
        }

        let task = MeshTask {
            fn_hash: self.live_fn.semantic_hash(),
            input_a: self.live_state.input_a,
            input_b: self.live_state.input_b,
            redundancy: 3,
            max_watts: 80,
        };
        let slot_dispatch = &self.dispatch;
        let fallback_out = self.live_state.last_output;
        let res = self
            .mesh_linq
            .mesh
            .execute_distributed(&task, |a, b| {
                slot_dispatch
                    .call_i64_i64(LIVE_KERNEL_SLOT, a, b)
                    .unwrap_or(fallback_out)
            })
            .map_err(|e| e.to_string());

        match res {
            Ok(report) => {
                self.mesh_linq.last_mesh_error = None;
                self.mesh_linq.last_mesh_report = Some(report.clone());
                self.status_banner = format!(
                    "P2P Mesh quorum={} | karantina={:?}",
                    report.verified_output, report.quarantined_byzantine_nodes
                );
                Ok(report)
            }
            Err(err) => {
                self.mesh_linq.last_mesh_error = Some(err.clone());
                Err(err)
            }
        }
    }

    /// Resets `quantum` to a fresh 2-qubit Bell state `(H(0); CNOT(0, 1))`.
    pub fn reset_bell_circuit(&mut self) {
        self.quantum = create_bell_simulator();
        self.quantum_build.last_measurement = None;
        self.status_banner = "Kuantum Bell devresi (H + CNOT) yeniden kuruldu".to_string();
    }

    /// Samples a deterministic measurement outcome from the active quantum state.
    pub fn measure_bell_state(&mut self) -> Vec<u8> {
        self.quantum_build.measure_seed = self.quantum_build.measure_seed.wrapping_add(1);
        let bits = self.quantum.measure_all(self.quantum_build.measure_seed);
        self.quantum_build.last_measurement = Some(bits.clone());
        bits
    }

    /// Compiles and executes `live_fn` as a real standalone native binary via `clang -O2`.
    pub fn compile_native_binary(&mut self, output_path: &Path) -> Result<NativeBuildReport, String> {
        match compile_native_executable(
            &self.live_fn,
            self.live_state.input_a,
            self.live_state.input_b,
            output_path,
        ) {
            Ok(report) => {
                self.quantum_build.native_build_error = None;
                self.quantum_build.native_build = Some(report.clone());
                self.status_banner = format!(
                    "Yerel ikili derlendi: {} ({} bayt, çıktı={})",
                    report.output_path.display(),
                    report.binary_size_bytes,
                    report.stdout_output.trim()
                );
                Ok(report)
            }
            Err(err) => {
                let msg = err.to_string();
                self.quantum_build.native_build_error = Some(msg.clone());
                Err(msg)
            }
        }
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
        self.name_index
            .bind(to_store_lang(self.lang), self.live_fn.name.clone(), hash);
        self.rebuild_and_hot_patch()?;
        self.status_banner = format!(
            ".ahsr yüklendi: {} (hash={})",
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

    /// Emits MLIR, LLVM IR, C89, WAT, OpenQASM 3.0, and Energy telemetry for `live_fn`.
    pub fn universal_targets_report(&self) -> UniversalTargets {
        let mlir = emit_mlir_dialects(&self.live_fn);
        let llvm_ir =
            emit_llvm_ir(&self.live_fn).unwrap_or_else(|e| format!("; LLVM IR error: {e}"));
        let c89 = emit_c89(&self.live_fn, self.opt_profile)
            .unwrap_or_else(|e| format!("/* C89 error: {e} */"));
        let wat = emit_wat(&self.live_fn).unwrap_or_else(|e| format!(";; WAT error: {e}"));
        let qasm = emit_openqasm3(
            self.quantum.num_qubits(),
            &[QGate::H(0), QGate::Cx(0, 1), QGate::MeasureAll],
        );
        let energy = estimate_energy(&self.live_fn, self.opt_profile);
        UniversalTargets {
            mlir,
            llvm_ir,
            c89,
            wat,
            qasm,
            energy,
        }
    }

    /// Applies updated freeform Ahsare source code via `hot_reload_source`, preserving live
    /// variable state (`var` / `sync var`) on success and recording a Turkish diagnostic in
    /// `freeform.last_error` without wiping the previous running UI on failure.
    pub fn apply_freeform_source(&mut self, new_source: &str) {
        self.freeform.source = new_source.to_string();
        let t0 = Instant::now();
        let res = match self.freeform.interpreter.lock() {
            Ok(mut interp) => interp.hot_reload_source(new_source),
            Err(_) => {
                self.freeform.last_error =
                    Some("Yorumlayıcı kilidi alınamadı (eşzamanlı erişim hatası)".to_string());
                return;
            }
        };
        self.freeform.last_reload_ms = t0.elapsed().as_secs_f64() * 1000.0;

        match res {
            Ok(()) => {
                self.freeform.last_error = None;
                self.status_banner = format!(
                    "Serbest kod sıcak yamalandı ({:.2} ms) — canlı durum korundu",
                    self.freeform.last_reload_ms
                );
            }
            Err(err) => {
                let msg = format_lang_error_tr(&err);
                self.freeform.last_error = Some(msg.clone());
                self.status_banner = format!("Serbest kod derlenemedi (önceki canlı uygulama aktif): {msg}");
            }
        }
    }

    /// Loads one of the 1-click starter templates into the Freeform Live IDE and applies it.
    pub fn load_freeform_template(&mut self, tpl: FreeformTemplate) {
        self.freeform.active_template = tpl;
        self.apply_freeform_source(tpl.source());
    }

    /// Renders the live `UiNode` tree from the active freeform Ahsare interpreter.
    pub fn render_freeform_ui(&self) -> Result<Vec<UiNode>, String> {
        let mut interp = self
            .freeform
            .interpreter
            .lock()
            .map_err(|_| "Yorumlayıcı kilidi alınamadı".to_string())?;
        interp.render_ui().map_err(|e| format_lang_error_tr(&e))
    }

    /// Dispatches a UI button click (`action_id`) against the live freeform interpreter.
    pub fn dispatch_freeform_action(&self, action_id: usize) {
        if let Ok(mut interp) = self.freeform.interpreter.lock() {
            let _ = interp.dispatch_ui_action(action_id);
        }
    }

    /// Updates a live integer variable (e.g. from a `Slider` widget) in the freeform interpreter.
    pub fn set_freeform_var_i64(&self, name: &str, value: i64) {
        if let Ok(mut interp) = self.freeform.interpreter.lock() {
            interp.set_var_i64(name, value);
        }
    }

    /// Returns a snapshot of recent HTTP request log entries from the running freeform server.
    pub fn freeform_http_logs(&self) -> Vec<HttpLogEntry> {
        self.freeform
            .http_server
            .as_ref()
            .map(|srv| srv.logs())
            .unwrap_or_default()
    }

    /// Starts an `AhsareHttpServer` bound to `127.0.0.1:0` wired directly to the live
    /// freeform interpreter (`eval_route`), or shuts it down cleanly if already running.
    pub fn toggle_http_server(&mut self) -> Result<(), String> {
        if let Some(mut existing) = self.freeform.http_server.take() {
            existing.shutdown();
            self.freeform.http_url = None;
            self.freeform.last_export_status = "HTTP sunucusu durduruldu.".to_string();
            self.status_banner = self.freeform.last_export_status.clone();
            return Ok(());
        }

        let interp_arc = Arc::clone(&self.freeform.interpreter);
        let handler: RouteHandler = Arc::new(move |method, path, _body| {
            let clean_path = path.split('?').next().unwrap_or(path);
            match interp_arc.lock() {
                Ok(mut interp) => match interp.eval_route(method, clean_path) {
                    Ok(body) => (200, "text/plain; charset=utf-8".to_string(), body),
                    Err(LangError::UnknownSymbol(msg)) => (
                        404,
                        "text/plain; charset=utf-8".to_string(),
                        format!("Rota bulunamadı: {msg}"),
                    ),
                    Err(err) => (
                        500,
                        "text/plain; charset=utf-8".to_string(),
                        format!("Rota hatası: {}", format_lang_error_tr(&err)),
                    ),
                },
                Err(_) => (
                    500,
                    "text/plain; charset=utf-8".to_string(),
                    "Yorumlayıcı kilidi alınamadı".to_string(),
                ),
            }
        });

        let server = AhsareHttpServer::start("127.0.0.1:0", handler)
            .map_err(|e| format!("HTTP sunucusu başlatılamadı: {e}"))?;
        let url = server.url();
        self.freeform.http_url = Some(url.clone());
        self.freeform.http_server = Some(server);
        self.freeform.last_export_status = format!("Canlı HTTP sunucusu aktif: {url}");
        self.status_banner = self.freeform.last_export_status.clone();
        Ok(())
    }

    /// Exports the current freeform UI as a standalone single-file HTML5 + JS app via
    /// `ahsare_packager::package_standalone_web_app`.
    pub fn export_freeform_web_html(&mut self, path: &Path) -> Result<PackageReport, String> {
        let (nodes, vars_snapshot) = {
            let mut interp = self
                .freeform
                .interpreter
                .lock()
                .map_err(|_| "Yorumlayıcı kilidi alınamadı".to_string())?;
            let nodes = interp.render_ui().map_err(|e| format_lang_error_tr(&e))?;
            let vars: Vec<(String, i64)> = interp
                .vars()
                .iter()
                .filter_map(|(k, v)| match v {
                    Value::Int(n) => Some((k.clone(), *n)),
                    _ => None,
                })
                .collect();
            (nodes, vars)
        };

        let widgets = ui_nodes_to_web_widgets(&nodes, &vars_snapshot);
        let report = package_standalone_web_app("Ahsare Canlı Uygulama", &widgets, path)
            .map_err(|e| format!("Web HTML dışa aktarma hatası: {e}"))?;
        self.freeform.last_export_status = report.summary.clone();
        self.status_banner = format!(
            "Web uygulaması dışa aktarıldı: {} ({} bayt)",
            report.output_path.display(),
            report.size_bytes
        );
        Ok(report)
    }

    /// Lowers the current freeform Ahsare program into a content-addressed `.ahsr` binary
    /// bundle via `lower_to_binary_ast` and `ahsare_packager::package_ahsr_bundle`.
    pub fn export_freeform_ahsr(&mut self, path: &Path) -> Result<PackageReport, String> {
        let module = {
            let interp = self
                .freeform
                .interpreter
                .lock()
                .map_err(|_| "Yorumlayıcı kilidi alınamadı".to_string())?;
            interp.lower_to_binary_ast("ahsare_serbest_uygulama")
        };

        let report = package_ahsr_bundle(&module, path)
            .map_err(|e| format!(".ahsr dışa aktarma hatası: {e}"))?;
        self.freeform.last_export_status = report.summary.clone();
        self.status_banner = format!(
            ".ahsr paketi kaydedildi: {} ({} bayt)",
            report.output_path.display(),
            report.size_bytes
        );
        Ok(report)
    }

    /// Emits a real WebAssembly 1.0 binary module (`.wasm`) for `self.live_fn` via
    /// `ahsare_compiler::emit_wasm_binary` and writes it to `path`.
    pub fn export_wasm_binary(&mut self, path: &Path) -> Result<BuildReport, String> {
        let wasm_bytes = match emit_wasm_binary(&self.live_fn) {
            Ok(bytes) => bytes,
            Err(err) => {
                let msg = format!("Gerçek .wasm derleme hatası: {err}");
                self.quantum_build.wasm_build_error = Some(msg.clone());
                self.freeform.last_export_status = msg.clone();
                self.status_banner = msg.clone();
                return Err(msg);
            }
        };

        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                if let Err(err) = std::fs::create_dir_all(parent) {
                    let msg = format!(".wasm dizini oluşturulamadı: {err}");
                    self.quantum_build.wasm_build_error = Some(msg.clone());
                    self.freeform.last_export_status = msg.clone();
                    self.status_banner = msg.clone();
                    return Err(msg);
                }
            }
        }
        if let Err(err) = std::fs::write(path, &wasm_bytes) {
            let msg = format!(".wasm dosyası yazılamadı: {err}");
            self.quantum_build.wasm_build_error = Some(msg.clone());
            self.freeform.last_export_status = msg.clone();
            self.status_banner = msg.clone();
            return Err(msg);
        }

        let size_bytes = wasm_bytes.len() as u64;
        let summary = format!(
            "Gerçek .wasm derlendi: {} ({} bayt)",
            path.display(),
            size_bytes
        );
        let report = BuildReport {
            target: "wasm32".to_string(),
            output_path: Some(path.to_path_buf()),
            size_bytes,
            summary: summary.clone(),
        };
        self.quantum_build.wasm_build_error = None;
        self.quantum_build.wasm_build = Some(report.clone());
        self.freeform.last_export_status = summary.clone();
        self.status_banner = summary;
        Ok(report)
    }

    /// Packages `self.live_fn` into a standalone HTML5 + embedded Base64 WebAssembly 1.0 web
    /// application via `ahsare_compiler::package_wasm_web_app` and writes it to `path`.
    pub fn export_wasm_web_app(&mut self, path: &Path) -> Result<BuildReport, String> {
        let wasm_len = match emit_wasm_binary(&self.live_fn) {
            Ok(bytes) => bytes.len(),
            Err(err) => {
                let msg = format!("HTML+Wasm derleme hatası: {err}");
                self.quantum_build.wasm_build_error = Some(msg.clone());
                self.freeform.last_export_status = msg.clone();
                self.status_banner = msg.clone();
                return Err(msg);
            }
        };

        let title = format!("Ahsare WebAssembly: {}", self.live_fn.name);
        match package_wasm_web_app(&title, &self.live_fn, path) {
            Ok(report) => {
                let summary = format!(
                    "HTML+Wasm paketlendi: {} (.wasm={} bayt, HTML={} bayt)",
                    path.display(),
                    wasm_len,
                    report.size_bytes
                );
                self.quantum_build.wasm_build_error = None;
                self.quantum_build.wasm_build = Some(report.clone());
                self.freeform.last_export_status = summary.clone();
                self.status_banner = summary;
                Ok(report)
            }
            Err(err) => {
                let msg = format!("HTML+Wasm paketleme hatası: {err}");
                self.quantum_build.wasm_build_error = Some(msg.clone());
                self.freeform.last_export_status = msg.clone();
                self.status_banner = msg.clone();
                Err(msg)
            }
        }
    }

    /// Runs an end-to-end headless verification suite exercising ALL Ahsare workspace crates.
    pub fn headless_self_test() -> Result<String, String> {
        let mut engine = Self::new()?;

        // 1. AST hash invariance on rename (ahsare-ast, ahsare-store, ahsare-projection)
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

        // 2. TypeCheck & secret<T> IFC rejection (ahsare-types)
        let checked_ty = TypeChecker::new()
            .check_fn(&engine.live_fn)
            .map_err(|e| format!("TypeChecker failed: {e}"))?;
        if checked_ty != TypeExpr::Int64 {
            return Err(format!("expected Int64 return type, got {checked_ty:?}"));
        }
        match engine.run_secret_leak_probe() {
            Err(TypeError::SecretLeakForbidden) => {}
            other => {
                return Err(format!(
                    "expected TypeError::SecretLeakForbidden, got {other:?}"
                ))
            }
        }

        // 3. Contract verification & WCET check (ahsare-contracts)
        match ContractVerifier::verify(&engine.live_fn, &default_contract_spec()) {
            VerificationOutcome::Proven { .. } => {}
            other => return Err(format!("expected Proven contract, got {other:?}")),
        }
        let wcet = WcetAnalyzer::analyze(&engine.live_fn, &default_realtime_profile())
            .map_err(|e| format!("WCET failed: {e}"))?;
        if !wcet.within_budget {
            return Err("WCET exceeded budget".to_string());
        }

        // 4. JIT hot-patch Add -> Mul preserving preserved_executions (ahsare-jit)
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

        // 5. Time-Travel rewind & Self-Healing recovery (ahsare-runtime)
        engine.rewind_to_tick(rewind_target_tick)?;
        if engine.live_state.preserved_executions != 1 {
            return Err(format!(
                "expected preserved_executions == 1 after rewind, got {}",
                engine.live_state.preserved_executions
            ));
        }
        engine.simulate_anomaly_and_heal()?;
        if engine.immune.is_quarantined(LIVE_KERNEL_SLOT) || engine.live_state.quarantined {
            return Err("kernel remained quarantined after heal".to_string());
        }
        if engine.immune.history().len() < 3 {
            return Err("expected quarantine + rollback + canary_recovery events".to_string());
        }

        // 6. CEGIS natural-language synthesis + pruning + live hot-patch (ahsare-cegis)
        let abs_diff_synth = engine.synthesize_and_hot_patch("iki sayının mutlak farkını al")?;
        if abs_diff_synth.counterexamples_pruned < 1 {
            return Err("expected CEGIS to prune naive subtraction counterexample".to_string());
        }
        let mul_synth = engine.synthesize_and_hot_patch("iki sayıyı çarp")?;
        if engine.live_state.last_output != 42 {
            return Err(format!(
                "expected 6 * 7 = 42 after CEGIS mul hot-patch, got {}",
                engine.live_state.last_output
            ));
        }

        // 7. Reverse-mode Tensor Autodiff SGD step (ahsare-mlir)
        let initial_loss = engine.autodiff.last_result.loss;
        let autodiff_after = engine.step_autodiff_sgd()?;
        if autodiff_after.loss >= initial_loss {
            return Err(format!(
                "expected autodiff SGD to decrease loss: before={initial_loss}, after={}",
                autodiff_after.loss
            ));
        }

        // 8. Polyglot sandbox rejection check (ahsare-polyglot)
        let pure_call = engine.invoke_polyglot_guarded("sklearn", "predict", CapabilityMask::PURE);
        if pure_call.is_err() {
            return Err("expected PURE polyglot call to succeed".to_string());
        }
        let net_call = engine.invoke_polyglot_guarded("sklearn", "exfiltrate", CapabilityMask::NET);
        if net_call.is_ok() {
            return Err("expected NET polyglot call to be blocked by SandboxViolation".to_string());
        }

        // 9. LINQ QueryEngine, RouteTable, and PlanetaryMesh Byzantine quarantine (ahsare-mesh)
        let filtered = engine.linq_filtered_records();
        if filtered.is_empty() || engine.linq_filtered_sum_cents() <= 0 {
            return Err("expected non-empty LINQ query results".to_string());
        }
        if engine
            .test_route_dispatch(HttpMethod::Post, "/execute", CapabilityMask::PURE)
            .is_ok()
        {
            return Err("expected unauthorized route dispatch to fail".to_string());
        }
        let mesh_report = engine.run_planetary_mesh_demo()?;
        if mesh_report.verified_output != 42
            || !mesh_report
                .quarantined_byzantine_nodes
                .contains(&"node-rogue-3".to_string())
        {
            return Err(format!("unexpected mesh quorum report: {mesh_report:?}"));
        }

        // 10. MLIR, LLVM IR, C89, WAT, OpenQASM 3.0, Energy & Native clang -O2 binary (ahsare-codegen + ahsare-mlir)
        let targets = engine.universal_targets_report();
        if !targets.mlir.contains("ahsare.core.func")
            || !targets.llvm_ir.contains("define i64")
            || !targets.c89.contains("long ")
            || !targets.wat.contains("(module")
            || !targets.qasm.contains("OPENQASM 3.0;")
            || targets.energy.estimated_pj <= 0.0
        {
            return Err("invalid universal target emission".to_string());
        }

        let native_bin_path = std::env::temp_dir().join(format!(
            "ahsare_studio_native_check_{}",
            std::process::id()
        ));
        let native_res = engine.compile_native_binary(&native_bin_path);
        let _ = std::fs::remove_file(&native_bin_path);
        let native_report = native_res?;
        if !native_report.clang_used || native_report.stdout_output.trim() != "42" {
            return Err(format!(
                "unexpected native binary output: {:?}",
                native_report.stdout_output
            ));
        }

        // 11. Quantum Bell state [0.5, 0.0, 0.0, 0.5] (ahsare-contracts)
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

        // 12. .ahsr temp file round-trip (ahsare-store)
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

        // 13. Freeform Turkish AhsareInterpreter + action dispatch + state-preserving hot_reload (ahsare-lang)
        let ui_before = engine.render_freeform_ui()?;
        if ui_before.is_empty() {
            return Err("expected non-empty freeform UI".to_string());
        }
        engine.dispatch_freeform_action(0);
        engine.dispatch_freeform_action(0);
        {
            let interp = engine
                .freeform
                .interpreter
                .lock()
                .map_err(|_| "freeform interpreter lock failed".to_string())?;
            if interp.get_var("sayac") != Some(&Value::Int(2)) {
                return Err(format!(
                    "expected freeform sayac == 2 after 2 button clicks, got {:?}",
                    interp.get_var("sayac")
                ));
            }
        }
        let modified_turkish_src = r#"eşzamanlı sayac = 0
eşzamanlı hedef = 10

ekran AnaEkran():
    Card:
        Title("Güncellenmiş Sayaç: {sayac}")
        Button("Artır (+1)", || sayac += 1)
        Slider("Hedef", hedef, 1..50)

rota GET "/api/sayac": "Canlı Sayaç: {sayac}"
rota GET "/api/durum": "Canlı Sayaç: {sayac}"
"#;
        engine.apply_freeform_source(modified_turkish_src);
        if let Some(err) = &engine.freeform.last_error {
            return Err(format!("freeform hot-reload failed: {err}"));
        }
        let ui_after_reload = engine.render_freeform_ui()?;
        let has_updated_title = format!("{ui_after_reload:?}").contains("Güncellenmiş Sayaç: 2");
        if !has_updated_title {
            return Err(format!(
                "expected preserved sayac == 2 after hot-reload, got {ui_after_reload:?}"
            ));
        }

        // 14. Real AhsareHttpServer localhost request hitting the user's Ahsare route (ahsare-net)
        engine.toggle_http_server()?;
        let addr = engine
            .freeform
            .http_server
            .as_ref()
            .map(|s| s.local_addr())
            .ok_or_else(|| "missing http_server after toggle_http_server".to_string())?;
        let http_resp = send_raw_http_request(addr, "GET", "/api/sayac")?;
        if !http_resp.contains("200 OK") || !http_resp.contains("Canlı Sayaç: 2") {
            let _ = engine.toggle_http_server();
            return Err(format!("unexpected HTTP route response: {http_resp}"));
        }
        let logs = engine.freeform_http_logs();
        if logs.is_empty() || logs.last().map(|l| l.status) != Some(200) {
            let _ = engine.toggle_http_server();
            return Err(format!("expected 200 HTTP log entry, got {logs:?}"));
        }
        engine.toggle_http_server()?;

        // 15. Real CrdtPeerSync TCP sync between two DeltaCrdtMap instances (ahsare-net + ahsare-runtime)
        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|e| format!("CRDT sync bind failed: {e}"))?;
        let sync_addr = listener
            .local_addr()
            .map_err(|e| format!("CRDT sync local_addr failed: {e}"))?;
        let mut crdt_sender = DeltaCrdtMap::new();
        crdt_sender.set(1, "sayac", 2);
        let entries = CrdtPeerSync::extract_i64_entries(&crdt_sender);
        let sender_thread = std::thread::spawn(move || CrdtPeerSync::send_i64_entries(sync_addr, &entries));
        let mut crdt_receiver = DeltaCrdtMap::new();
        let merged = CrdtPeerSync::receive_and_merge(&listener, 1, &mut crdt_receiver)
            .map_err(|e| format!("CRDT receive_and_merge failed: {e}"))?;
        sender_thread
            .join()
            .map_err(|_| "CRDT sender thread panicked".to_string())?
            .map_err(|e| format!("CRDT send failed: {e}"))?;
        if merged == 0 || crdt_receiver.get("sayac") != Some(&2) {
            return Err(format!(
                "CRDT TCP sync mismatch: merged={merged}, val={:?}",
                crdt_receiver.get("sayac")
            ));
        }

        // 16. Standalone Web HTML app export (ahsare-packager)
        let web_tmp_path = std::env::temp_dir().join(format!(
            "ahsare_studio_web_check_{}.html",
            std::process::id()
        ));
        let web_res = engine.export_freeform_web_html(&web_tmp_path);
        let html_content = std::fs::read_to_string(&web_tmp_path).ok();
        let _ = std::fs::remove_file(&web_tmp_path);
        let web_report = web_res?;
        let html_str = html_content.ok_or_else(|| "missing exported HTML file".to_string())?;
        if !html_str.contains("<!DOCTYPE html>") || !html_str.contains("updateState") {
            return Err("exported HTML missing expected web app structure".to_string());
        }

        // 17. v0.3 ModelTableJson starter template + real binary .wasm & HTML+Wasm packaging (ahsare-lang v0.3 + ahsare-compiler)
        engine.load_freeform_template(FreeformTemplate::ModelTableJson);
        if let Some(err) = &engine.freeform.last_error {
            return Err(format!("ModelTableJson template failed: {err}"));
        }
        let v3_ui_before = engine.render_freeform_ui()?;
        if !format!("{v3_ui_before:?}").contains("Görev Modeli, Döngü & JSON: 0") {
            return Err(format!("unexpected ModelTableJson UI: {v3_ui_before:?}"));
        }
        engine.dispatch_freeform_action(0);
        let v3_ui_after = engine.render_freeform_ui()?;
        let v3_dbg = format!("{v3_ui_after:?}");
        if !v3_dbg.contains("Görev Modeli, Döngü & JSON: 10")
            || !v3_dbg.contains(r#"\"toplam\":10"#)
        {
            return Err(format!(
                "expected ModelTableJson action to update toplam=10 and JSON summary: {v3_dbg}"
            ));
        }
        let gorevler_json = {
            let mut interp = engine
                .freeform
                .interpreter
                .lock()
                .map_err(|_| "freeform interpreter lock failed".to_string())?;
            interp
                .eval_route("GET", "/api/gorevler")
                .map_err(|e| format!("GET /api/gorevler failed: {e}"))?
        };
        if !gorevler_json.contains("\"toplam\":10")
            || !gorevler_json.contains("\"tablo_puan\":30")
            || !gorevler_json.contains("\"gorev_sayisi\":2")
        {
            return Err(format!("unexpected /api/gorevler JSON: {gorevler_json}"));
        }

        let wasm_bytes = emit_wasm_binary(&engine.live_fn)
            .map_err(|e| format!("emit_wasm_binary failed: {e}"))?;
        let wasm_magic = [0x00_u8, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];
        if !wasm_bytes.starts_with(&wasm_magic) {
            return Err("emit_wasm_binary produced invalid Wasm 1.0 magic/version".to_string());
        }
        let wasm_tmp_path = std::env::temp_dir().join(format!(
            "ahsare_studio_check_{}.wasm",
            std::process::id()
        ));
        let wasm_export_res = engine.export_wasm_binary(&wasm_tmp_path);
        let wasm_disk_bytes = std::fs::read(&wasm_tmp_path).ok();
        let _ = std::fs::remove_file(&wasm_tmp_path);
        let wasm_report = wasm_export_res?;
        if wasm_disk_bytes.as_deref() != Some(wasm_bytes.as_slice()) {
            return Err("exported .wasm file bytes mismatch".to_string());
        }

        let wasm_html_tmp_path = std::env::temp_dir().join(format!(
            "ahsare_studio_wasm_app_{}.html",
            std::process::id()
        ));
        let wasm_html_res = engine.export_wasm_web_app(&wasm_html_tmp_path);
        let wasm_html_str = std::fs::read_to_string(&wasm_html_tmp_path).ok();
        let _ = std::fs::remove_file(&wasm_html_tmp_path);
        let _wasm_html_report = wasm_html_res?;
        let wasm_html =
            wasm_html_str.ok_or_else(|| "missing exported HTML+Wasm file".to_string())?;
        if !wasm_html.contains("<!DOCTYPE html>")
            || !wasm_html.contains("WebAssembly.instantiate")
            || !wasm_html.contains("WASM_BASE64")
        {
            return Err("exported HTML+Wasm missing expected WebAssembly bootstrap".to_string());
        }

        Ok(format!(
            "PASS | hash={} | jit={:.3}ms | cegis_pruned={} | loss={:.4} | polyglot=sandboxed | mesh_quorum=42 | native={}B | bell=[0.5,0,0,0.5] | energy={:.2}pJ | ahsr=ok | freeform=ok | http=200 | crdt_sync=ok | web_html={}B | wasm={}B",
            &mul_synth.proof_hash.to_hex()[..12],
            engine.last_compile_ms,
            abs_diff_synth.counterexamples_pruned,
            autodiff_after.loss,
            native_report.binary_size_bytes,
            targets.energy.estimated_pj,
            web_report.size_bytes,
            wasm_report.size_bytes
        ))
    }
}

/// Bundled universal codegen, MLIR/LLVM IR, & energy output for UI display and verification.
#[derive(Clone, Debug)]
pub struct UniversalTargets {
    /// Emitted multi-dialect MLIR text.
    pub mlir: String,
    /// Emitted LLVM IR (`.ll`) text.
    pub llvm_ir: String,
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

fn create_bell_simulator() -> QuantumSimulator {
    let mut quantum = QuantumSimulator::new(2);
    quantum.hadamard(0);
    quantum.cnot(0, 1);
    quantum
}

fn register_default_mesh_nodes(mesh: &mut PlanetaryMesh) {
    mesh.register_node(MeshNode {
        id: "node-eu-west".to_string(),
        max_watts: 120,
        honest: true,
        quarantined: false,
    });
    mesh.register_node(MeshNode {
        id: "node-us-east".to_string(),
        max_watts: 110,
        honest: true,
        quarantined: false,
    });
    mesh.register_node(MeshNode {
        id: "node-rogue-3".to_string(),
        max_watts: 100,
        honest: false,
        quarantined: false,
    });
}

fn normalize_cegis_prompt(prompt: &str) -> String {
    let norm = prompt.replace('İ', "i").to_lowercase();
    if (norm.contains("büyüğ") || norm.contains("buyug") || norm.contains("büyük"))
        && !norm.contains("maksimum")
        && !norm.contains("max")
    {
        format!("{prompt} maksimum")
    } else if (norm.contains("küçüğ") || norm.contains("kucug") || norm.contains("küçük"))
        && !norm.contains("minimum")
        && !norm.contains("min")
    {
        format!("{prompt} minimum")
    } else {
        prompt.to_string()
    }
}

fn contract_for_prompt(prompt: &str) -> ContractSpec {
    let norm = prompt.replace('İ', "i").to_lowercase();
    if norm.contains("mutlak") || norm.contains("abs") {
        ContractSpec {
            min_param0: -100,
            max_param0: 100,
            min_result: Some(0),
            max_result: Some(1_000_000),
            max_solver_ms: 100,
        }
    } else {
        default_contract_spec()
    }
}

fn ensure_return_tail(expr: Expr) -> Expr {
    match expr {
        Expr::Return(_) => expr,
        Expr::If {
            cond,
            then_branch,
            else_branch,
        } => Expr::If {
            cond,
            then_branch: Box::new(Expr::Block(vec![ensure_return_tail(*then_branch)])),
            else_branch: Box::new(Expr::Block(vec![ensure_return_tail(*else_branch)])),
        },
        Expr::Block(mut exprs) => {
            if let Some(last) = exprs.pop() {
                exprs.push(ensure_return_tail(last));
            }
            Expr::Block(exprs)
        }
        other => Expr::Return(Box::new(other)),
    }
}

fn sanitize_fn_ident(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "hesapla_cekirdek".to_string()
    } else {
        cleaned
    }
}

fn send_raw_http_request(
    addr: std::net::SocketAddr,
    method: &str,
    path: &str,
) -> Result<String, String> {
    let mut stream =
        std::net::TcpStream::connect(addr).map_err(|e| format!("TCP connect failed: {e}"))?;
    let req = format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("HTTP write failed: {e}"))?;
    stream
        .flush()
        .map_err(|e| format!("HTTP flush failed: {e}"))?;
    let mut resp = String::new();
    stream
        .read_to_string(&mut resp)
        .map_err(|e| format!("HTTP read failed: {e}"))?;
    Ok(resp)
}

fn format_lang_error_tr(err: &LangError) -> String {
    match err {
        LangError::LexError { line, msg } => format!("Sözcük Hatası (Satır {line}): {msg}"),
        LangError::ParseError { line, msg } => format!("Sözdizimi Hatası (Satır {line}): {msg}"),
        LangError::DimensionMismatch { left, right, op } => format!(
            "Birim Uyumsuzluğu (`{op}`): Farklı fiziksel/parasal birimler işleme sokulamaz ({left:?} vs {right:?})"
        ),
        LangError::SecretLeak(msg) => format!("Gizli Veri Sızıntısı Engellendi (IFC): {msg}"),
        LangError::CapabilityViolation { fn_name, missing } => format!(
            "Yetki İhlali (`{fn_name}`): Eksik yetki `{missing}` (`yetki {missing}` ekleyin)"
        ),
        LangError::UnknownSymbol(sym) => format!("Tanımsız Sembol: `{sym}` bulunamadı"),
        LangError::RuntimeError(msg) => format!("Çalışma Zamanı Hatası: {msg}"),
    }
}

fn ui_nodes_to_web_widgets(nodes: &[UiNode], vars: &[(String, i64)]) -> Vec<WebWidgetSpec> {
    let mut widgets = Vec::new();
    let mut counter_vars_added = std::collections::HashSet::new();

    for (var_name, val) in vars {
        counter_vars_added.insert(var_name.clone());
        widgets.push(WebWidgetSpec::Counter {
            label: var_name.clone(),
            var_name: var_name.clone(),
            initial: *val,
        });
    }

    let primary_var = vars
        .first()
        .map(|(k, _)| k.clone())
        .unwrap_or_else(|| "sayac".to_string());

    collect_web_widgets(nodes, &primary_var, &mut counter_vars_added, &mut widgets);
    widgets
}

fn collect_web_widgets(
    nodes: &[UiNode],
    primary_var: &str,
    counter_vars_added: &mut std::collections::HashSet<String>,
    out: &mut Vec<WebWidgetSpec>,
) {
    for node in nodes {
        match node {
            UiNode::Title(t) => out.push(WebWidgetSpec::Title(t.clone())),
            UiNode::Text(t) => out.push(WebWidgetSpec::Text(t.clone())),
            UiNode::Badge(b) => out.push(WebWidgetSpec::Badge(b.clone())),
            UiNode::Slider {
                var_name,
                label,
                current,
                ..
            } => {
                if counter_vars_added.insert(var_name.clone()) {
                    out.push(WebWidgetSpec::Counter {
                        label: label.clone(),
                        var_name: var_name.clone(),
                        initial: *current,
                    });
                }
            }
            UiNode::Progress { label, value, max } => {
                out.push(WebWidgetSpec::Text(format!("{label}: {value} / {max}")));
            }
            UiNode::Button { label, .. } => {
                let delta = if label.contains("-10") {
                    -10
                } else if label.contains('-') || label.contains("Azalt") || label.contains("Tamamla") {
                    -1
                } else if label.contains("+10") {
                    10
                } else {
                    1
                };
                out.push(WebWidgetSpec::Button {
                    label: label.clone(),
                    var_name: primary_var.to_string(),
                    delta,
                });
            }
            UiNode::Container { children, .. } => {
                collect_web_widgets(children, primary_var, counter_vars_added, out);
            }
        }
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
                (Expr::LocalVar { debruijn_idx: 1, .. }, Expr::IntLit(0)) => {
                    Some(LiveAstOp::SafeDiv)
                }
                (
                    Expr::LocalVar { debruijn_idx: 0, .. },
                    Expr::LocalVar { debruijn_idx: 1, .. },
                ) => Some(LiveAstOp::AbsDiffIf),
                _ => None,
            },
            _ => None,
        },
        Expr::Block(exprs) => {
            if exprs.iter().any(|e| matches!(e, Expr::Let { name, .. } if name == "diff")) {
                Some(LiveAstOp::AbsDiffIf)
            } else {
                None
            }
        }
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
        Expr::Let { value, .. }
        | Expr::SecretWrap(value)
        | Expr::Log(value)
        | Expr::QubitMeasure(value)
        | Expr::Return(value) => {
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
        Expr::IntLit(_)
        | Expr::FloatLit(_)
        | Expr::BoolLit(_)
        | Expr::QubitNew
        | Expr::SyncRead { .. } => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ahsare_ast::AstModule;

    #[test]
    fn headless_self_test_passes_end_to_end() {
        let report = StudioEngine::headless_self_test().expect("headless_self_test should pass");
        assert!(report.starts_with("PASS |"), "report: {report}");
    }

    #[test]
    fn scenario1_hot_patch_rename_and_time_travel_work() {
        let mut engine = StudioEngine::new().expect("engine init");
        let original_hash = engine.live_fn.semantic_hash();
        engine.rename_symbol_live("cekirdek".into(), "sol".into(), "sag".into());
        assert_eq!(engine.live_fn.semantic_hash(), original_hash);
        assert_eq!(engine.current_semantic_diff(), SemanticDiff::RenamedOnly);

        engine.live_state.input_a = 10;
        engine.live_state.input_b = 4;
        engine.execute_live_step();
        let snap_tick = engine.tick;
        engine.execute_live_step();
        assert_eq!(engine.live_state.preserved_executions, 2);
        assert_eq!(engine.live_state.last_output, 14);

        engine.set_ast_operation(LiveAstOp::Mul).expect("mul");
        assert_eq!(engine.live_state.preserved_executions, 2);
        assert_eq!(engine.live_state.last_output, 40);

        engine.rewind_to_tick(snap_tick).expect("rewind");
        assert_eq!(engine.live_state.preserved_executions, 1);

        engine.simulate_anomaly_and_heal().expect("heal");
        assert!(!engine.immune.is_quarantined(LIVE_KERNEL_SLOT));
        assert!(!engine.live_state.quarantined);
    }

    #[test]
    fn scenario2_cegis_synthesis_and_autodiff_sgd() {
        let mut engine = StudioEngine::new().expect("engine init");
        engine.live_state.input_a = -5;
        engine.live_state.input_b = 12;

        let abs_diff = engine
            .synthesize_and_hot_patch("iki sayının mutlak farkını al")
            .expect("abs diff synth");
        assert!(abs_diff.counterexamples_pruned >= 1);
        assert_eq!(engine.live_state.last_output, 17);

        let max_res = engine
            .synthesize_and_hot_patch("iki sayıdan büyüğünü seç")
            .expect("max synth");
        assert!(max_res.iterations >= 1);
        assert_eq!(engine.live_state.last_output, 12);

        let loss0 = engine.autodiff.last_result.loss;
        let step1 = engine.step_autodiff_sgd().expect("sgd 1");
        let step2 = engine.step_autodiff_sgd().expect("sgd 2");
        assert!(step1.loss < loss0);
        assert!(step2.loss < step1.loss);
    }

    #[test]
    fn scenario3_polyglot_sandbox_ifc_linq_and_routes() {
        let mut engine = StudioEngine::new().expect("engine init");

        assert!(engine
            .invoke_polyglot_guarded("sklearn", "predict", CapabilityMask::PURE)
            .is_ok());
        let net_err = engine
            .invoke_polyglot_guarded("threejs", "fetch_remote", CapabilityMask::NET)
            .expect_err("NET should be blocked");
        assert!(net_err.contains("ENGELLEDİ"));

        engine.trigger_ifc_probe();
        assert!(engine
            .polyglot
            .ifc_probe_status
            .contains("SecretLeakForbidden"));

        engine
            .toggle_capability(CapabilityMask::NET)
            .expect("toggle NET");
        assert!(engine.wcet_status.contains("WCET ERR"));
        engine
            .toggle_capability(CapabilityMask::NET)
            .expect("untoggle NET");
        assert!(engine.wcet_status.starts_with("WCET:"));

        engine.mesh_linq.min_cents = 2500;
        engine.mesh_linq.only_active = true;
        let filtered = engine.linq_filtered_records();
        assert_eq!(filtered.len(), 3);
        assert_eq!(engine.linq_filtered_sum_cents(), 4500 + 3200 + 2900);

        assert!(engine
            .test_route_dispatch(HttpMethod::Get, "/health", CapabilityMask::PURE)
            .is_ok());
        assert!(engine
            .test_route_dispatch(HttpMethod::Post, "/execute", CapabilityMask::NET)
            .is_err());
        assert!(engine
            .test_route_dispatch(
                HttpMethod::Post,
                "/execute",
                CapabilityMask::NET | CapabilityMask::ENCLAVE,
            )
            .is_ok());
    }

    #[test]
    fn scenario4_quantum_mesh_and_native_compilation() {
        let mut engine = StudioEngine::new().expect("engine init");
        engine.live_state.input_a = 6;
        engine.live_state.input_b = 7;
        engine.set_ast_operation(LiveAstOp::Mul).expect("mul");

        let probs = engine.quantum.probabilities();
        assert!((probs[0] - 0.5).abs() < 1e-9);
        assert!((probs[3] - 0.5).abs() < 1e-9);
        let bits = engine.measure_bell_state();
        assert_eq!(bits.len(), 2);
        assert_eq!(bits[0], bits[1]);

        let mesh_report = engine.run_planetary_mesh_demo().expect("mesh quorum");
        assert_eq!(mesh_report.verified_output, 42);
        assert_eq!(
            mesh_report.quarantined_byzantine_nodes,
            vec!["node-rogue-3".to_string()]
        );

        let targets = engine.universal_targets_report();
        assert!(targets.mlir.contains("ahsare.core.func"));
        assert!(targets.llvm_ir.contains("define i64"));
        assert!(targets.wat.contains("(module"));
        assert!(targets.c89.contains("long "));
        assert!(targets.qasm.contains("OPENQASM 3.0;"));

        let bin_path = std::env::temp_dir().join("ahsare_studio_unit_native_test");
        let native = engine
            .compile_native_binary(&bin_path)
            .expect("native compile");
        let _ = std::fs::remove_file(&bin_path);
        assert!(native.clang_used);
        assert!(native.binary_size_bytes > 0);
        assert_eq!(native.stdout_output.trim(), "42");
    }

    #[test]
    fn freeform_templates_hot_reload_and_error_isolation() {
        let mut engine = StudioEngine::new().expect("engine init");
        assert_eq!(engine.active_scenario, StudioScenario::FreeformLiveIde);

        for tpl in FreeformTemplate::ALL {
            engine.load_freeform_template(tpl);
            assert!(
                engine.freeform.last_error.is_none(),
                "template {tpl:?} failed: {:?}",
                engine.freeform.last_error
            );
            let ui = engine.render_freeform_ui().expect("render template UI");
            assert!(!ui.is_empty());
        }

        // Back to TurkishCounter, increment state, then hot-reload keeping live state
        engine.load_freeform_template(FreeformTemplate::TurkishCounter);
        engine.dispatch_freeform_action(0);
        engine.dispatch_freeform_action(0);
        engine.set_freeform_var_i64("hedef", 25);

        let v2 = r#"eşzamanlı sayac = 0
eşzamanlı hedef = 10

ekran AnaEkran():
    Card:
        Title("Sıcak Güncel Sayaç: {sayac}")
        Button("Artır (+1)", || sayac += 1)
        Slider("Hedef", hedef, 1..50)
"#;
        engine.apply_freeform_source(v2);
        assert!(engine.freeform.last_error.is_none());
        let ui_v2 = engine.render_freeform_ui().expect("render v2");
        let dbg_v2 = format!("{ui_v2:?}");
        assert!(dbg_v2.contains("Sıcak Güncel Sayaç: 2"));
        assert!(dbg_v2.contains("current: 25"));

        // Dimensional mismatch error must populate Turkish error without wiping previous live UI
        engine.apply_freeform_source("işlev bozuk():\n    döndür 50 Meter + 10 USD\n");
        let err = engine
            .freeform
            .last_error
            .as_ref()
            .expect("dimension mismatch should set last_error");
        assert!(err.contains("Birim Uyumsuzluğu"));
        let ui_preserved = engine.render_freeform_ui().expect("previous UI preserved");
        assert!(format!("{ui_preserved:?}").contains("Sıcak Güncel Sayaç: 2"));
    }

    #[test]
    fn freeform_live_http_server_dispatches_routes_and_logs() {
        let mut engine = StudioEngine::new().expect("engine init");
        engine.load_freeform_template(FreeformTemplate::LiveHttpApi);
        engine.toggle_http_server().expect("start http server");

        let addr = engine
            .freeform
            .http_server
            .as_ref()
            .expect("server active")
            .local_addr();

        let get_before = send_raw_http_request(addr, "GET", "/api/durum").expect("GET durum");
        assert!(get_before.contains("200 OK"));
        assert!(get_before.contains("gorevler=3"));

        let post_inc = send_raw_http_request(addr, "POST", "/api/artir").expect("POST artir");
        assert!(post_inc.contains("200 OK"));
        assert!(post_inc.contains("artirildi -> gorevler=4"));

        let get_after = send_raw_http_request(addr, "GET", "/api/durum").expect("GET durum 2");
        assert!(get_after.contains("gorevler=4"));

        let logs = engine.freeform_http_logs();
        assert_eq!(logs.len(), 3);
        assert_eq!(logs[1].method, "POST");
        assert_eq!(logs[1].path, "/api/artir");
        assert_eq!(logs[1].status, 200);

        engine.toggle_http_server().expect("stop http server");
        assert!(engine.freeform.http_server.is_none());
        assert!(engine.freeform.http_url.is_none());
    }

    #[test]
    fn freeform_web_html_and_ahsr_export() {
        let mut engine = StudioEngine::new().expect("engine init");
        engine.dispatch_freeform_action(0);

        let pid = std::process::id();
        let html_path = std::env::temp_dir().join(format!("ahsare_studio_export_{pid}.html"));
        let ahsr_path = std::env::temp_dir().join(format!("ahsare_studio_export_{pid}.ahsr"));

        let web_report = engine
            .export_freeform_web_html(&html_path)
            .expect("web export");
        assert!(web_report.size_bytes > 0);
        let html = std::fs::read_to_string(&html_path).expect("read exported html");
        let _ = std::fs::remove_file(&html_path);
        assert!(html.contains("<!DOCTYPE html>"));
        assert!(html.contains("Canlı Sayaç: 1"));
        assert!(html.contains("updateState"));

        // Load UnitBudgetUsd (contains a function `hiz_hesapla`) and export .ahsr bundle
        engine.load_freeform_template(FreeformTemplate::UnitBudgetUsd);
        let ahsr_report = engine
            .export_freeform_ahsr(&ahsr_path)
            .expect("ahsr export");
        assert!(ahsr_report.size_bytes > 0);
        let bytes = std::fs::read(&ahsr_path).expect("read ahsr");
        let _ = std::fs::remove_file(&ahsr_path);
        let decoded = AstModule::decode_ahsr(&bytes).expect("decode exported .ahsr");
        assert_eq!(decoded.name, "ahsare_serbest_uygulama");
        assert_eq!(decoded.functions.len(), 1);
        assert_eq!(decoded.functions[0].name, "hiz_hesapla");
    }

    #[test]
    fn freeform_model_table_json_template_and_route() {
        let mut engine = StudioEngine::new().expect("engine init");
        engine.load_freeform_template(FreeformTemplate::ModelTableJson);
        assert!(
            engine.freeform.last_error.is_none(),
            "ModelTableJson failed: {:?}",
            engine.freeform.last_error
        );

        let ui0 = format!("{:?}", engine.render_freeform_ui().expect("render ui0"));
        assert!(ui0.contains("Görev Modeli, Döngü & JSON: 0"));
        assert!(ui0.contains(r#"\"tablo_puan\":30"#));
        assert!(ui0.contains(r#"\"gorev_sayisi\":2"#));

        engine.dispatch_freeform_action(0);
        let ui1 = format!("{:?}", engine.render_freeform_ui().expect("render ui1"));
        assert!(ui1.contains("Görev Modeli, Döngü & JSON: 10"));
        assert!(ui1.contains(r#"\"toplam\":10"#));

        let route_json = {
            let mut interp = engine.freeform.interpreter.lock().expect("lock");
            interp
                .eval_route("GET", "/api/gorevler")
                .expect("GET /api/gorevler")
        };
        assert!(route_json.contains("\"toplam\":10"));
        assert!(route_json.contains("\"tablo_puan\":30"));
        assert!(route_json.contains("\"gorev_sayisi\":2"));
    }

    #[test]
    fn wasm_binary_and_html_wasm_export() {
        let mut engine = StudioEngine::new().expect("engine init");
        engine.set_ast_operation(LiveAstOp::Mul).expect("mul");

        let pid = std::process::id();
        let wasm_path = std::env::temp_dir().join(format!("ahsare_studio_unit_{pid}.wasm"));
        let html_path = std::env::temp_dir().join(format!("ahsare_studio_unit_wasm_{pid}.html"));

        let wasm_report = engine
            .export_wasm_binary(&wasm_path)
            .expect("export_wasm_binary");
        assert_eq!(wasm_report.target, "wasm32");
        assert!(wasm_report.size_bytes > 8);
        let wasm_bytes = std::fs::read(&wasm_path).expect("read wasm");
        let _ = std::fs::remove_file(&wasm_path);
        assert_eq!(&wasm_bytes[..8], b"\0asm\x01\x00\x00\x00");
        assert_eq!(wasm_bytes.len() as u64, wasm_report.size_bytes);
        assert!(engine
            .status_banner
            .contains(&format!("{} bayt", wasm_report.size_bytes)));
        assert!(engine
            .freeform
            .last_export_status
            .contains(&format!("{} bayt", wasm_report.size_bytes)));

        let web_report = engine
            .export_wasm_web_app(&html_path)
            .expect("export_wasm_web_app");
        assert_eq!(web_report.target, "wasm32-web");
        assert!(web_report.size_bytes > wasm_report.size_bytes);
        let html = std::fs::read_to_string(&html_path).expect("read wasm html");
        let _ = std::fs::remove_file(&html_path);
        assert!(html.contains("<!DOCTYPE html>"));
        assert!(html.contains("WebAssembly.instantiate"));
        assert!(html.contains("WASM_BASE64"));
        assert!(engine
            .status_banner
            .contains(&format!(".wasm={} bayt", wasm_report.size_bytes)));
        assert!(engine
            .freeform
            .last_export_status
            .contains(&format!(".wasm={} bayt", wasm_report.size_bytes)));
    }
}
