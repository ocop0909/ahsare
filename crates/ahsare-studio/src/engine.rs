//! Headless-testable core engine driving Ahsare Studio and `--headless-check`.

use crate::ai_studio::{AiBareMetalState, PRESET_BAD_SHAPE_TEST, PRESET_FUSED_TERNARY_FFN};
use crate::living_world::LivingWorldState;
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
use ahsare_llvm::{
    compile_llvm_ir_native, export_cross_target, CrossBuildReport, CrossTarget, LlvmOptLevel,
    NativeLlvmReport,
};
use ahsare_mesh::{
    HttpMethod, MeshExecutionReport, MeshNode, MeshTask, PlanetaryMesh, QueryEngine, QueryRecord,
    RouteDef, RouteTable,
};
use ahsare_mlir::{
    autodiff_mse_linear, compile_native_executable, emit_llvm_ir, emit_mlir_dialects,
    AutodiffResult, NativeBuildReport, Tensor2D,
};
use ahsare_net::{AhsareHttpServer, CrdtPeerSync, HttpLogEntry, RouteHandler};
use ahsare_p2p::{decrypt_frame, encrypt_frame, EncryptedP2pPeer, P2pError, NONCE_LEN, ROOM_KEY_LEN};
use ahsare_packager::{package_ahsr_bundle, package_standalone_web_app, PackageReport, WebWidgetSpec};
use ahsare_polyglot::{ForeignEcosystem, ForeignImport, PolyglotSandbox};
use ahsare_projection::{
    project_clean_code, project_mermaid_graph, semantic_diff, Lang, SemanticDiff,
};
use ahsare_runtime::{
    CapabilityEvent, DeltaCrdtMap, FaultKind, ImmuneSupervisor, TimeTravelLog,
};
use ahsare_smt::{ProofOutcome, SmtConstraint, SmtExpr, SmtSolver};
use ahsare_store::{AhsareVault, Lang as StoreLang, NameIndex, RevocationLedger};
use ahsare_types::{TypeChecker, TypeError};
use ahsare_workspace::{AhsareProject, ProjectTestReport};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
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
    /// Scenario 6: Visual UI Designer, SMT formal verifier, Encrypted P2P gossip, and Cross-Target exporter.
    VisualDesignerAndTargets,
}

impl StudioScenario {
    /// All guided scenarios in display order.
    pub const ALL: [Self; 6] = [
        Self::FreeformLiveIde,
        Self::LiveHotPatch,
        Self::AiCegisAndTensor,
        Self::SecurityAndPolyglot,
        Self::QuantumMeshAndBuild,
        Self::VisualDesignerAndTargets,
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
            (Self::VisualDesignerAndTargets, Lang::Tr) => "🎨 6. Görsel Tasarımcı & Çoklu Hedef",
            (Self::VisualDesignerAndTargets, Lang::En) => "🎨 6. Visual Designer & Export",
        }
    }
}

/// Starter templates available in the Freeform Live IDE (Tab 0).
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug)]
pub enum FreeformTemplate {
    /// Clean 14-line pure-Turkish/English café POS register (`sayfa`/`page`, `USD`, `çubuk`/`meter`, `rota`/`route`).
    KafeKasasi,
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
    pub const ALL: [Self; 5] = [
        Self::KafeKasasi,
        Self::TurkishCounter,
        Self::UnitBudgetUsd,
        Self::LiveHttpApi,
        Self::ModelTableJson,
    ];

    /// Bilingual chip label for the template selector.
    pub const fn label(self, lang: Lang) -> &'static str {
        match (self, lang) {
            (Self::KafeKasasi, Lang::Tr) => "☕ Kafe Kasası",
            (Self::KafeKasasi, Lang::En) => "☕ Cafe Register",
            (Self::TurkishCounter, Lang::Tr) => "🇹🇷 Canlı Sayaç",
            (Self::TurkishCounter, Lang::En) => "🇹🇷 Live Counter",
            (Self::UnitBudgetUsd, Lang::Tr) => "💰 USD Bütçe",
            (Self::UnitBudgetUsd, Lang::En) => "💰 USD Budget",
            (Self::LiveHttpApi, Lang::Tr) => "🌐 HTTP API",
            (Self::LiveHttpApi, Lang::En) => "🌐 HTTP API",
            (Self::ModelTableJson, Lang::Tr) => "📋 Model & JSON",
            (Self::ModelTableJson, Lang::En) => "📋 Model & JSON",
        }
    }

    /// Validated default (Turkish) Ahsare source code for this starter template.
    pub const fn source(self) -> &'static str {
        self.source_for(Lang::Tr)
    }

    /// Validated bilingual Ahsare source code for this starter template in the given language.
    pub const fn source_for(self, lang: Lang) -> &'static str {
        match (self, lang) {
            (Self::KafeKasasi, Lang::Tr) => {
                r#"sayfa "☕ Ahsare Kafe":
    ciro = 0 USD
    adet = 0
    indirim = 0 USD

    başlık "☕ Ahsare Kafe — Canlı Kasa"
    rozet "Sipariş: {adet} | Brüt: {ciro} | İndirim: {indirim}"
    çubuk "Günlük Hedef (200 USD)", ciro - indirim, 200
    düğme "☕ Kahve Ekle (+12 USD)": ciro += 12 USD; adet += 1
    düğme "🥐 Kruvasan (+5 USD)": ciro += 5 USD; adet += 1
    düğme "🏷️ 2 USD İndirim": indirim += 2 USD
    düğme "🔄 Kasayı Sıfırla": ciro = 0 USD; adet = 0; indirim = 0 USD

rota GET "/api/ciro":
    "Ciro: {ciro} | Sipariş: {adet}"
"#
            }
            (Self::KafeKasasi, Lang::En) => {
                r#"page "☕ Ahsare Cafe":
    revenue = 0 USD
    orders = 0
    discount = 0 USD

    heading "☕ Ahsare Cafe — Live Register"
    badge "Orders: {orders} | Gross: {revenue} | Discount: {discount}"
    meter "Daily Goal (200 USD)", revenue - discount, 200
    button "☕ Add Coffee (+12 USD)": revenue += 12 USD; orders += 1
    button "🥐 Croissant (+5 USD)": revenue += 5 USD; orders += 1
    button "🏷️ 2 USD Discount": discount += 2 USD
    button "🔄 Reset Register": revenue = 0 USD; orders = 0; discount = 0 USD

route GET "/api/ciro":
    "Revenue: {revenue} | Orders: {orders}"
"#
            }
            (Self::TurkishCounter, _) => {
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
            (Self::UnitBudgetUsd, _) => {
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
            (Self::LiveHttpApi, _) => {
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
            (Self::ModelTableJson, _) => {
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
    /// Initializes the Freeform Live IDE with the default clean Kafe Kasası showcase.
    pub fn initial() -> Result<Self, String> {
        let tpl = FreeformTemplate::KafeKasasi;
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

/// UI building blocks supported by the bidirectional visual designer in Tab 6.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DesignerBlock {
    /// Heading title node (`Title(...)`).
    Title(String),
    /// Body text node (`Text(...)`).
    Text(String),
    /// Status badge node (`Badge(...)`).
    Badge(String),
    /// Interactive counter increment/decrement button (`Button(label, || var += delta)`).
    ButtonInc {
        /// Display label for the button.
        label: String,
        /// Signed delta applied to `DesignerState::counter_var`.
        delta: i64,
    },
    /// Interactive range slider (`Slider(label, target_var, min..max)`).
    Slider {
        /// Display label for the slider.
        label: String,
        /// Minimum integer bound.
        min: i64,
        /// Maximum integer bound.
        max: i64,
    },
    /// Progress bar (`Progress(label, counter_var, max)`).
    Progress {
        /// Display label for the progress bar.
        label: String,
        /// Maximum target value.
        max: i64,
    },
}

/// Bidirectional visual UI builder state generating live bilingual Ahsare code.
#[derive(Clone, Debug)]
pub struct DesignerState {
    /// Application title used in generated view/route metadata and cross-target exports.
    pub app_title: String,
    /// Live state variable name updated by `ButtonInc` and displayed by `Progress`.
    pub counter_var: String,
    /// Ordered list of UI blocks inside the generated `Card:` container.
    pub blocks: Vec<DesignerBlock>,
}

impl Default for DesignerState {
    fn default() -> Self {
        Self {
            app_title: "Ahsare Akıllı Sayaç".to_string(),
            counter_var: "sayac".to_string(),
            blocks: vec![
                DesignerBlock::Title("Ahsare Akıllı Sayaç: {sayac}".to_string()),
                DesignerBlock::Badge("Görsel Tasarımcı v1.0 • Canlı".to_string()),
                DesignerBlock::Text("Aktif değer: {sayac}".to_string()),
                DesignerBlock::ButtonInc {
                    label: "Artır (+1)".to_string(),
                    delta: 1,
                },
                DesignerBlock::ButtonInc {
                    label: "Hızlı Artır (+5)".to_string(),
                    delta: 5,
                },
                DesignerBlock::Slider {
                    label: "Hedef".to_string(),
                    min: 1,
                    max: 50,
                },
                DesignerBlock::Progress {
                    label: "İlerleme".to_string(),
                    max: 50,
                },
            ],
        }
    }
}

impl DesignerState {
    /// Appends a new [`DesignerBlock`] to the canvas layout.
    pub fn add_block(&mut self, block: DesignerBlock) {
        self.blocks.push(block);
    }

    /// Removes the block at `idx` if in bounds.
    pub fn remove_block(&mut self, idx: usize) {
        if idx < self.blocks.len() {
            self.blocks.remove(idx);
        }
    }

    /// Moves the block at `idx` one slot earlier if possible.
    pub fn move_up(&mut self, idx: usize) {
        if idx > 0 && idx < self.blocks.len() {
            self.blocks.swap(idx - 1, idx);
        }
    }

    /// Moves the block at `idx` one slot later if possible.
    pub fn move_down(&mut self, idx: usize) {
        if idx + 1 < self.blocks.len() {
            self.blocks.swap(idx, idx + 1);
        }
    }

    /// Generates valid bilingual Ahsare (`ekran` / `view` + `rota` / `route`) source code.
    pub fn generate_ahsare_source(&self, lang: Lang) -> String {
        let var_name = sanitize_ahsare_ident(&self.counter_var, "sayac");
        let is_tr = lang == Lang::Tr;
        let sync_kw = if is_tr { "eşzamanlı" } else { "sync" };
        let view_kw = if is_tr { "ekran" } else { "view" };
        let view_name = if is_tr { "TasarimEkrani" } else { "DesignerView" };
        let route_kw = if is_tr { "rota" } else { "route" };
        let route_path = if is_tr { "/api/durum" } else { "/api/status" };
        let base_slider_var = if is_tr {
            if var_name == "hedef" { "ayar" } else { "hedef" }
        } else if var_name == "target" {
            "setting"
        } else {
            "target"
        };

        let mut out = String::new();
        out.push_str(&format!("{sync_kw} {var_name} = 0\n"));

        let mut slider_vars = Vec::new();
        let mut slider_count = 0usize;
        for block in &self.blocks {
            if let DesignerBlock::Slider { min, max, .. } = block {
                let lo = (*min).min(*max);
                let hi = if *max <= lo { lo + 1 } else { *max };
                let init = lo.saturating_add((hi - lo) / 2);
                let s_var = if slider_count == 0 {
                    base_slider_var.to_string()
                } else {
                    format!("{base_slider_var}_{slider_count}")
                };
                slider_count += 1;
                out.push_str(&format!("{sync_kw} {s_var} = {init}\n"));
                slider_vars.push((s_var, lo, hi));
            }
        }

        out.push('\n');
        out.push_str(&format!("{view_kw} {view_name}():\n"));
        out.push_str("    Card:\n");

        if self.blocks.is_empty() {
            let fallback_title = escape_ahsare_string(&self.app_title);
            out.push_str(&format!("        Title(\"{fallback_title}: {{{var_name}}}\")\n"));
        } else {
            let mut slider_idx = 0usize;
            for block in &self.blocks {
                match block {
                    DesignerBlock::Title(txt) => {
                        let esc = escape_ahsare_string(txt);
                        out.push_str(&format!("        Title(\"{esc}\")\n"));
                    }
                    DesignerBlock::Text(txt) => {
                        let esc = escape_ahsare_string(txt);
                        out.push_str(&format!("        Text(\"{esc}\")\n"));
                    }
                    DesignerBlock::Badge(txt) => {
                        let esc = escape_ahsare_string(txt);
                        out.push_str(&format!("        Badge(\"{esc}\")\n"));
                    }
                    DesignerBlock::ButtonInc { label, delta } => {
                        let esc = escape_ahsare_string(label);
                        if *delta >= 0 {
                            out.push_str(&format!(
                                "        Button(\"{esc}\", || {var_name} += {delta})\n"
                            ));
                        } else {
                            out.push_str(&format!(
                                "        Button(\"{esc}\", || {var_name} -= {})\n",
                                delta.unsigned_abs()
                            ));
                        }
                    }
                    DesignerBlock::Slider { label, .. } => {
                        let esc = escape_ahsare_string(label);
                        let (s_var, lo, hi) = &slider_vars[slider_idx];
                        slider_idx += 1;
                        out.push_str(&format!(
                            "        Slider(\"{esc}\", {s_var}, {lo}..{hi})\n"
                        ));
                    }
                    DesignerBlock::Progress { label, max } => {
                        let esc = escape_ahsare_string(label);
                        let safe_max = (*max).max(1);
                        out.push_str(&format!(
                            "        Progress(\"{esc}\", {var_name}, {safe_max})\n"
                        ));
                    }
                }
            }
        }

        let app_title_esc = escape_ahsare_string(&self.app_title);
        out.push('\n');
        out.push_str(&format!(
            "{route_kw} GET \"{route_path}\": \"{app_title_esc}: {{{var_name}}}\"\n"
        ));
        out
    }
}

/// State for the interactive SMT formal verification demo in Tab 6 (`ahsare-smt`).
#[derive(Clone, Debug)]
pub struct SmtDemoState {
    /// Upper bound for integer variables (`a`, `b`, `amt`) during bounded SMT verification.
    pub max_bound: i64,
    /// Solver timeout budget in milliseconds.
    pub timeout_ms: u64,
    /// Label of the most recently executed verification query.
    pub last_query_label: String,
    /// Structured outcome returned by `ahsare_smt::SmtSolver`.
    pub last_outcome: Option<ProofOutcome>,
    /// Human-readable summary of the latest SMT proof or counterexample.
    pub status: String,
}

impl Default for SmtDemoState {
    fn default() -> Self {
        Self {
            max_bound: 1000,
            timeout_ms: 500,
            last_query_label: "Hazır".to_string(),
            last_outcome: None,
            status: "Henüz SMT kanıtı çalıştırılmadı".to_string(),
        }
    }
}

/// State for the 3-peer authenticated encrypted TCP CRDT gossip demo in Tab 6 (`ahsare-p2p`).
#[derive(Clone, Debug)]
pub struct P2pDemoState {
    /// Bound `127.0.0.1:<port>` addresses of the 3 TCP peers from the latest gossip run.
    pub peer_addrs: Vec<String>,
    /// Total CRDT entries merged during `EncryptedP2pPeer::gossip_round`.
    pub merged_entries: usize,
    /// Converged `(key, value)` pairs verified across all 3 peers.
    pub converged_entries: Vec<(String, i64)>,
    /// Whether wrong-key / tampered frame rejection (`P2pError::AuthenticationFailed`) succeeded.
    pub auth_rejection_verified: bool,
    /// Human-readable status summary.
    pub status: String,
    /// Latest error message, if any.
    pub error: Option<String>,
}

impl Default for P2pDemoState {
    fn default() -> Self {
        Self {
            peer_addrs: Vec::new(),
            merged_entries: 0,
            converged_entries: Vec::new(),
            auth_rejection_verified: false,
            status: "3 eşli şifreli TCP gossip henüz çalıştırılmadı".to_string(),
            error: None,
        }
    }
}

/// State for Tab 6 universal cross-target exports and LLVM `.ll` native ELF compilation (`ahsare-llvm`).
#[derive(Clone, Debug)]
pub struct LlvmExportState {
    /// Selected clang optimization level for native LLVM IR compilation.
    pub opt_level: LlvmOptLevel,
    /// Most recent cross-target bundle report (`AndroidGradle`, `IosSwiftUi`, `WebGpuWasm`, `EmbeddedCortexM`).
    pub last_cross_report: Option<CrossBuildReport>,
    /// Most recent native LLVM IR -> ELF compilation report.
    pub last_native_report: Option<NativeLlvmReport>,
    /// Latest export/compilation error, if any.
    pub last_error: Option<String>,
}

impl Default for LlvmExportState {
    fn default() -> Self {
        Self {
            opt_level: LlvmOptLevel::LatencyO3,
            last_cross_report: None,
            last_native_report: None,
            last_error: None,
        }
    }
}

/// State for multi-file workspace verification, lockfile integrity, and test running (`ahsare-workspace`).
#[derive(Clone, Debug, Default)]
pub struct WorkspaceCheckState {
    /// Project name loaded from `ahsare.toml`.
    pub project_name: String,
    /// Merkle root hash across workspace `.ahs` modules.
    pub merkle_root: String,
    /// Number of verified modules in `ahsare.lock`.
    pub module_count: usize,
    /// Test pass/total summary from `AhsareProject::run_project_tests`.
    pub test_summary: String,
    /// Latest error, if any.
    pub last_error: Option<String>,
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
    /// Scenario 6: Bidirectional visual UI designer state.
    pub designer: DesignerState,
    /// Scenario 6: Interactive SMT formal verification state (`ahsare-smt`).
    pub smt_demo: SmtDemoState,
    /// Scenario 6: Encrypted 3-peer TCP CRDT gossip demo state (`ahsare-p2p`).
    pub p2p_demo: P2pDemoState,
    /// Scenario 6: Universal cross-target & native LLVM ELF export state (`ahsare-llvm`).
    pub llvm_export: LlvmExportState,
    /// Scenario 6: Multi-file workspace & lockfile verification state (`ahsare-workspace`).
    pub workspace_check: WorkspaceCheckState,
    /// Default view: Interactive 2D Tangible Living-World Canvas & X-Ray PBE Rule Engine.
    pub living_world: LivingWorldState,
    /// New v2.0 default view: AI-First Bare-Metal Matrix IDE (`ahsare-ai-dsl` + `ahsare-matrix`).
    pub ai_bare_metal: AiBareMetalState,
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
            designer: DesignerState::default(),
            smt_demo: SmtDemoState::default(),
            p2p_demo: P2pDemoState::default(),
            llvm_export: LlvmExportState::default(),
            workspace_check: WorkspaceCheckState::default(),
            living_world: LivingWorldState::new(),
            ai_bare_metal: AiBareMetalState::new(),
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

    /// Loads one of the 1-click starter templates into the Freeform Live IDE and applies it
    /// using the engine's current language (`self.lang`).
    pub fn load_freeform_template(&mut self, tpl: FreeformTemplate) {
        self.freeform.active_template = tpl;
        let src = tpl.source_for(self.lang);
        self.apply_freeform_source(src);
    }

    /// Reloads the currently active starter template in `self.lang`.
    pub fn reload_freeform_template(&mut self) {
        let tpl = self.freeform.active_template;
        self.load_freeform_template(tpl);
    }

    /// Switches the Studio UI language (`Lang::Tr` / `Lang::En`) and, if the freeform editor
    /// still matches the unmodified starter template of the previous language, automatically
    /// switches the editor source to the new language.
    pub fn set_language(&mut self, lang: Lang) {
        let prev_lang = self.lang;
        self.lang = lang;
        if prev_lang != lang {
            let tpl = self.freeform.active_template;
            let prev_default = tpl.source_for(prev_lang).trim();
            if self.freeform.source.trim() == prev_default {
                self.load_freeform_template(tpl);
            }
        }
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

    /// Generates bilingual Ahsare source from the Tab 6 Visual Designer, transfers it into
    /// `FreeformIdeState` via [`Self::apply_freeform_source`], and switches to Tab 1 (`FreeformLiveIde`).
    pub fn transfer_designer_to_freeform(&mut self) {
        let src = self.designer.generate_ahsare_source(self.lang);
        self.apply_freeform_source(&src);
        self.active_scenario = StudioScenario::FreeformLiveIde;
        if self.freeform.last_error.is_none() {
            self.status_banner =
                "Görsel Tasarımcı kodu Serbest Editöre (Tab 1) aktarıldı ve canlı başlatıldı"
                    .to_string();
        }
    }

    /// Runs `ahsare_smt::SmtSolver::prove_implication` for money conservation
    /// `((a - amt) + (b + amt)) == (a + b)` under precondition `a >= amt`.
    pub fn run_smt_money_conservation(&mut self) -> ProofOutcome {
        let solver = SmtSolver::new();
        let a = SmtExpr::var("a");
        let b = SmtExpr::var("b");
        let amt = SmtExpr::var("amt");

        let pre = vec![
            SmtConstraint::ge(a.clone(), SmtExpr::c(0)),
            SmtConstraint::ge(b.clone(), SmtExpr::c(0)),
            SmtConstraint::gt(amt.clone(), SmtExpr::c(0)),
            SmtConstraint::ge(a.clone(), amt.clone()),
        ];
        let lhs = SmtExpr::add(
            SmtExpr::sub(a.clone(), amt.clone()),
            SmtExpr::add(b.clone(), amt),
        );
        let rhs = SmtExpr::add(a, b);
        let post = SmtConstraint::eq(lhs, rhs);

        let max_b = self.smt_demo.max_bound.max(1);
        let bounds = BTreeMap::from([
            ("a".to_string(), (0, max_b)),
            ("b".to_string(), (0, max_b)),
            ("amt".to_string(), (0, max_b)),
        ]);

        let outcome = solver.prove_implication(&pre, &post, &bounds, self.smt_demo.timeout_ms);
        self.smt_demo.last_query_label =
            "Para Korunumu: (a - amt) + (b + amt) == a + b [a >= amt]".to_string();
        self.smt_demo.status = match &outcome {
            ProofOutcome::Proven {
                proof_hash,
                elapsed_us,
            } => format!(
                "KANITLANDI (Proven) | proof_hash={} | elapsed={} µs",
                &proof_hash.to_hex()[..16],
                elapsed_us
            ),
            ProofOutcome::Counterexample(m) => {
                format!("KARŞI ÖRNEK (Counterexample): {m:?}")
            }
            ProofOutcome::Timeout => "ZAMAN AŞIMI (Timeout)".to_string(),
        };
        self.smt_demo.last_outcome = Some(outcome.clone());
        self.status_banner = format!("SMT: {}", self.smt_demo.status);
        outcome
    }

    /// Runs `ahsare_smt::SmtSolver::prove_implication` for `a - amt >= 0` WITHOUT precondition
    /// `a >= amt`, demonstrating deterministic counterexample discovery.
    pub fn run_smt_missing_precondition(&mut self) -> ProofOutcome {
        let solver = SmtSolver::new();
        let a = SmtExpr::var("a");
        let amt = SmtExpr::var("amt");
        let post = SmtConstraint::ge(SmtExpr::sub(a, amt), SmtExpr::c(0));

        let max_b = self.smt_demo.max_bound.max(1);
        let bounds = BTreeMap::from([
            ("a".to_string(), (0, max_b)),
            ("amt".to_string(), (0, max_b)),
        ]);

        let outcome = solver.prove_implication(&[], &post, &bounds, self.smt_demo.timeout_ms);
        self.smt_demo.last_query_label =
            "Eksik Koşul: a - amt >= 0 [önkoşul YOK]".to_string();
        self.smt_demo.status = match &outcome {
            ProofOutcome::Counterexample(m) => {
                let a_val = m.get("a").copied().unwrap_or(0);
                let amt_val = m.get("amt").copied().unwrap_or(0);
                format!(
                    "KARŞI ÖRNEK BULUNDU (Counterexample): a={a_val}, amt={amt_val} -> a - amt = {}",
                    a_val - amt_val
                )
            }
            ProofOutcome::Proven {
                proof_hash,
                elapsed_us,
            } => format!(
                "KANITLANDI | hash={} | {} µs",
                &proof_hash.to_hex()[..16],
                elapsed_us
            ),
            ProofOutcome::Timeout => "ZAMAN AŞIMI (Timeout)".to_string(),
        };
        self.smt_demo.last_outcome = Some(outcome.clone());
        self.status_banner = format!("SMT: {}", self.smt_demo.status);
        outcome
    }

    /// Binds 3 real [`EncryptedP2pPeer`] TCP listeners, writes distinct keys on peers 1..3,
    /// executes [`EncryptedP2pPeer::gossip_round`], verifies full convergence across all 3 peers,
    /// and verifies wrong-key & tampered frames return [`P2pError::AuthenticationFailed`].
    pub fn run_p2p_encrypted_gossip_demo(&mut self) -> Result<(), String> {
        let room_key = [0x42_u8; ROOM_KEY_LEN];
        let wrong_key = [0x99_u8; ROOM_KEY_LEN];

        let mut p1 = EncryptedP2pPeer::bind(1, room_key)
            .map_err(|e| format!("Peer 1 bind failed: {e}"))?;
        let mut p2 = EncryptedP2pPeer::bind(2, room_key)
            .map_err(|e| format!("Peer 2 bind failed: {e}"))?;
        let mut p3 = EncryptedP2pPeer::bind(3, room_key)
            .map_err(|e| format!("Peer 3 bind failed: {e}"))?;

        p1.set("peer1_bakiye", 100);
        p2.set("peer2_gpu", 250);
        p3.set("peer3_mesh", 42);

        let peer_addrs = vec![
            p1.addr().to_string(),
            p2.addr().to_string(),
            p3.addr().to_string(),
        ];

        let mut peers = vec![p1, p2, p3];
        let merged_entries = EncryptedP2pPeer::gossip_round(&mut peers)
            .map_err(|e| format!("gossip_round failed: {e}"))?;

        let expected = [
            ("peer1_bakiye", 100_i64),
            ("peer2_gpu", 250_i64),
            ("peer3_mesh", 42_i64),
        ];
        for (idx, peer) in peers.iter().enumerate() {
            for &(k, v) in &expected {
                if peer.get(k) != Some(v) {
                    let msg = format!(
                        "Peer {} did not converge on {k}={v} (got {:?})",
                        idx + 1,
                        peer.get(k)
                    );
                    self.p2p_demo.error = Some(msg.clone());
                    return Err(msg);
                }
            }
        }

        // Verify wrong-key TCP rejection AND bit-flip frame tamper rejection -> AuthenticationFailed
        let mut rogue_peer = EncryptedP2pPeer::bind(99, wrong_key)
            .map_err(|e| format!("Rogue peer bind failed: {e}"))?;
        peers[0]
            .sync_to_peer(rogue_peer.addr())
            .map_err(|e| format!("sync_to_peer rogue failed: {e}"))?;
        let tcp_auth_rejected = matches!(
            rogue_peer.accept_and_merge_one_wait(std::time::Duration::from_secs(2)),
            Err(P2pError::AuthenticationFailed)
        );
        let mut frame = encrypt_frame(&room_key, [7_u8; NONCE_LEN], b"ahsare-p2p-tamper");
        if let Some(last) = frame.last_mut() {
            *last ^= 0xFF;
        }
        let tamper_rejected = matches!(
            decrypt_frame(&room_key, &frame),
            Err(P2pError::AuthenticationFailed)
        );
        if !tcp_auth_rejected || !tamper_rejected {
            let msg = format!(
                "Expected AuthenticationFailed on wrong-key/tampered frame (tcp={tcp_auth_rejected}, tamper={tamper_rejected})"
            );
            self.p2p_demo.error = Some(msg.clone());
            return Err(msg);
        }

        self.p2p_demo.peer_addrs = peer_addrs;
        self.p2p_demo.merged_entries = merged_entries;
        self.p2p_demo.converged_entries = expected
            .iter()
            .map(|(k, v)| ((*k).to_string(), *v))
            .collect();
        self.p2p_demo.auth_rejection_verified = true;
        self.p2p_demo.error = None;
        self.p2p_demo.status = format!(
            "3 Eş Yakınsadı (merged={merged_entries}) | Yanlış Anahtar / Kurcalama -> AuthenticationFailed doğrulandı"
        );
        self.status_banner = format!("P2P Gossip: {}", self.p2p_demo.status);
        Ok(())
    }

    /// Exports `self.live_fn` as a self-contained project bundle for `target` via `ahsare_llvm::export_cross_target`.
    pub fn export_llvm_cross_target(
        &mut self,
        target: CrossTarget,
        out_dir: &Path,
    ) -> Result<CrossBuildReport, String> {
        let app_name = if self.designer.app_title.trim().is_empty() {
            "AhsareApp"
        } else {
            self.designer.app_title.trim()
        };
        match export_cross_target(app_name, &self.live_fn, target, out_dir) {
            Ok(report) => {
                self.llvm_export.last_cross_report = Some(report.clone());
                self.llvm_export.last_error = None;
                self.status_banner = report.summary.clone();
                Ok(report)
            }
            Err(err) => {
                let msg = format!("{} dışa aktarım hatası: {err}", target.label());
                self.llvm_export.last_error = Some(msg.clone());
                self.status_banner = msg.clone();
                Err(msg)
            }
        }
    }

    /// Compiles `self.live_fn` via `ahsare_llvm::compile_llvm_ir_native` (`-O3` or `-Oz`) into a
    /// native ELF executable and runs it.
    pub fn compile_llvm_native_elf(
        &mut self,
        opt: LlvmOptLevel,
        output_path: &Path,
    ) -> Result<NativeLlvmReport, String> {
        self.llvm_export.opt_level = opt;
        match compile_llvm_ir_native(
            &self.live_fn,
            self.live_state.input_a,
            self.live_state.input_b,
            opt,
            output_path,
        ) {
            Ok(report) => {
                self.llvm_export.last_native_report = Some(report.clone());
                self.llvm_export.last_error = None;
                self.status_banner = format!(
                    "LLVM ELF ({:?}): {} ({} bayt, IR={} bayt) -> çıktı: {}",
                    opt,
                    report.output_path.display(),
                    report.binary_size_bytes,
                    report.llvm_ir_bytes,
                    report.stdout_output.trim()
                );
                Ok(report)
            }
            Err(err) => {
                let msg = format!("LLVM native ELF derleme hatası: {err}");
                self.llvm_export.last_error = Some(msg.clone());
                self.status_banner = msg.clone();
                Err(msg)
            }
        }
    }

    /// Creates a sample multi-file Ahsare project inside `dir`, loads it via
    /// [`AhsareProject::load`], writes and verifies `ahsare.lock` against `self.revocation`,
    /// and executes [`AhsareProject::run_project_tests`].
    pub fn run_workspace_project_check(
        &mut self,
        dir: &Path,
    ) -> Result<ProjectTestReport, String> {
        let setup_res = (|| -> Result<ProjectTestReport, String> {
            let src_dir = dir.join("src");
            std::fs::create_dir_all(&src_dir)
                .map_err(|e| format!("Workspace mkdir failed: {e}"))?;
            std::fs::write(
                dir.join("ahsare.toml"),
                "name = \"ahsare_studio_v1_workspace\"\n",
            )
            .map_err(|e| format!("Workspace manifest write failed: {e}"))?;
            std::fs::write(src_dir.join("math.ahs"), "fn cekirdek_deger() -> Int: 42\n")
                .map_err(|e| format!("Workspace math.ahs write failed: {e}"))?;
            std::fs::write(
                src_dir.join("main.ahs"),
                "içe_aktar math\nfn test_workspace_integrity() -> Bool:\n    return cekirdek_deger() == 42\n",
            )
            .map_err(|e| format!("Workspace main.ahs write failed: {e}"))?;

            let project = AhsareProject::load(dir)
                .map_err(|e| format!("AhsareProject::load failed: {e}"))?;
            project
                .write_lockfile()
                .map_err(|e| format!("write_lockfile failed: {e}"))?;
            let verified = AhsareProject::verify_lockfile(dir, Some(&self.revocation))
                .map_err(|e| format!("verify_lockfile failed: {e}"))?;
            let report = AhsareProject::run_project_tests(dir)
                .map_err(|e| format!("run_project_tests failed: {e}"))?;

            if report.total == 0 || report.passed != report.total || report.failed != 0 {
                return Err(format!("Unexpected workspace test report: {report:?}"));
            }

            self.workspace_check.project_name = verified.name;
            self.workspace_check.merkle_root = verified.merkle_root;
            self.workspace_check.module_count = verified.modules.len();
            self.workspace_check.test_summary =
                format!("{}/{} test geçti", report.passed, report.total);
            self.workspace_check.last_error = None;
            Ok(report)
        })();

        match setup_res {
            Ok(report) => {
                self.status_banner = format!(
                    "Workspace '{}' doğrulandı: {} modül, Merkle={}..., {}",
                    self.workspace_check.project_name,
                    self.workspace_check.module_count,
                    &self.workspace_check.merkle_root.chars().take(12).collect::<String>(),
                    self.workspace_check.test_summary
                );
                Ok(report)
            }
            Err(err) => {
                self.workspace_check.last_error = Some(err.clone());
                self.status_banner = format!("Workspace hatası: {err}");
                Err(err)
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

        // 13. Default KafeKasasi + Freeform Turkish AhsareInterpreter + action dispatch + state-preserving hot_reload (ahsare-lang)
        let kafe_ui_before = engine.render_freeform_ui()?;
        if kafe_ui_before.is_empty() {
            return Err("expected non-empty KafeKasasi freeform UI".to_string());
        }
        engine.dispatch_freeform_action(0);
        let kafe_ui_after = engine.render_freeform_ui()?;
        if !format!("{kafe_ui_after:?}").contains("Sipariş: 1 | Brüt: 12 USD") {
            return Err(format!(
                "expected KafeKasasi action 0 to increment order and revenue, got {kafe_ui_after:?}"
            ));
        }
        {
            let mut interp = engine
                .freeform
                .interpreter
                .lock()
                .map_err(|_| "freeform interpreter lock failed".to_string())?;
            let ciro = interp
                .eval_route("GET", "/api/ciro")
                .map_err(|e| format!("GET /api/ciro failed: {e}"))?;
            if ciro != "Ciro: 12 USD | Sipariş: 1" {
                return Err(format!("unexpected /api/ciro output: {ciro}"));
            }
        }

        engine.load_freeform_template(FreeformTemplate::TurkishCounter);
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

        // 18. Visual Designer codegen -> AhsareInterpreter + Tab 1 transfer
        let designer_src = engine.designer.generate_ahsare_source(Lang::Tr);
        let mut designer_interp = AhsareInterpreter::from_source(&designer_src)
            .map_err(|e| format!("Visual Designer Turkish source failed: {e}"))?;
        let designer_ui = designer_interp
            .render_ui()
            .map_err(|e| format!("Visual Designer render_ui failed: {e}"))?;
        if designer_ui.is_empty() {
            return Err("Visual Designer rendered empty UI".to_string());
        }
        let designer_route = designer_interp
            .eval_route("GET", "/api/durum")
            .map_err(|e| format!("Visual Designer route failed: {e}"))?;
        if !designer_route.contains(": 0") {
            return Err(format!("unexpected designer route output: {designer_route}"));
        }
        engine.transfer_designer_to_freeform();
        if engine.active_scenario != StudioScenario::FreeformLiveIde
            || engine.freeform.last_error.is_some()
        {
            return Err(format!(
                "transfer_designer_to_freeform failed: {:?}",
                engine.freeform.last_error
            ));
        }

        // 19. SMT formal proof & counterexample discovery (ahsare-smt)
        match engine.run_smt_money_conservation() {
            ProofOutcome::Proven { proof_hash, .. } if proof_hash != NodeHash::ZERO => {}
            other => {
                return Err(format!(
                    "expected SMT Proven for money conservation, got {other:?}"
                ))
            }
        }
        match engine.run_smt_missing_precondition() {
            ProofOutcome::Counterexample(m) => {
                let a_val = m.get("a").copied().unwrap_or(0);
                let amt_val = m.get("amt").copied().unwrap_or(0);
                if a_val - amt_val >= 0 {
                    return Err(format!(
                        "expected counterexample with a - amt < 0, got {m:?}"
                    ));
                }
            }
            other => {
                return Err(format!(
                    "expected SMT Counterexample for missing precondition, got {other:?}"
                ))
            }
        }

        // 20. LLVM IR -> native executable + Cross-Target exports (ahsare-llvm)
        let llvm_elf_path = unique_studio_temp_path("llvm_elf_check");
        let llvm_elf_res =
            engine.compile_llvm_native_elf(LlvmOptLevel::LatencyO3, &llvm_elf_path);
        let llvm_elf_report = llvm_elf_res?;
        let llvm_elf_bytes = std::fs::read(&llvm_elf_report.output_path).ok();
        let _ = std::fs::remove_file(&llvm_elf_report.output_path);
        let elf_magic = llvm_elf_bytes.as_deref().unwrap_or(&[]);
        if !has_native_exec_magic(elf_magic) || llvm_elf_report.stdout_output.trim() != "42" {
            return Err(format!(
                "unexpected LLVM native result: stdout={:?}",
                llvm_elf_report.stdout_output
            ));
        }

        for target in [
            CrossTarget::AndroidGradle,
            CrossTarget::IosSwiftUi,
            CrossTarget::WebGpuWasm,
            CrossTarget::EmbeddedCortexM,
        ] {
            let export_dir = unique_studio_temp_path(&format!("cross_{}", target.label()));
            let cross_res = engine.export_llvm_cross_target(target, &export_dir);
            let _ = std::fs::remove_dir_all(&export_dir);
            let report = cross_res?;
            if report.generated_files.is_empty() || report.total_bytes == 0 {
                return Err(format!(
                    "cross target {} produced empty export",
                    target.label()
                ));
            }
        }

        // 21. Encrypted 3-peer TCP CRDT gossip + AuthenticationFailed verification (ahsare-p2p)
        engine.run_p2p_encrypted_gossip_demo()?;
        if engine.p2p_demo.peer_addrs.len() != 3 || !engine.p2p_demo.auth_rejection_verified {
            return Err("unexpected P2P demo state after gossip".to_string());
        }

        // 22. Multi-file workspace load, lockfile write/verify, and test runner (ahsare-workspace)
        let ws_dir = unique_studio_temp_path("workspace_check");
        let ws_res = engine.run_workspace_project_check(&ws_dir);
        let _ = std::fs::remove_dir_all(&ws_dir);
        let ws_report = ws_res?;
        if ws_report.passed < 1 || ws_report.failed != 0 {
            return Err(format!("unexpected workspace test report: {ws_report:?}"));
        }

        // 23. Living-World Canvas + X-Ray PBE Rule Synthesis + Invariant Shield + Multi-Timeline (ahsare-pbe)
        let initial_rule_hash = engine.living_world.rule_fn_hash;
        engine.living_world.trigger_action(0);
        if engine.living_world.gross_usd != 12
            || engine.living_world.order_count != 1
            || engine.living_world.pulses.is_empty()
        {
            return Err("LivingWorld trigger_action(0) failed to update vault/pulse".to_string());
        }
        engine.living_world.test_illegal_drain();
        if engine.living_world.gross_usd != 12 || engine.living_world.shield_flash <= 0.0 {
            return Err("LivingWorld invariant shield failed to block illegal drain".to_string());
        }
        engine.living_world.apply_example_preset(
            ahsare_pbe::ExamplePair {
                input: 40,
                output: 40,
            },
            ahsare_pbe::ExamplePair {
                input: 100,
                output: 90,
            },
        );
        if engine.living_world.rule_error.is_some()
            || engine.living_world.rule_fn_hash == initial_rule_hash
        {
            return Err("LivingWorld X-Ray PBE re-synthesis failed to update rule/hash".to_string());
        }
        let futures = engine.living_world.futures();
        if futures.len() != 3 {
            return Err(format!("expected 3 future branches, got {}", futures.len()));
        }
        if !engine.living_world.rewind_to_step(0)
            || engine.living_world.gross_usd != 0
            || engine.living_world.order_count != 0
        {
            return Err("LivingWorld rewind_to_step(0) failed".to_string());
        }

        // 24. AI-First Bare-Metal Matrix IDE (ahsare-ai-dsl + ahsare-matrix)
        if engine
            .ai_bare_metal
            .shape_proof
            .as_ref()
            .is_none_or(|p| !p.verified)
        {
            return Err("AiBareMetalState default AHSARE_FFN_V2 failed shape proof".to_string());
        }
        let token_save_pct = engine.ai_bare_metal.token_report.savings_percent;
        if token_save_pct < 75.0 {
            return Err(format!(
                "expected AI-DSL token savings >= 75%, got {token_save_pct:.2}%"
            ));
        }

        // Verify compile-time ShapeMismatch catches w2:t158[D,D]
        engine.ai_bare_metal.apply_source(PRESET_BAD_SHAPE_TEST);
        if engine.ai_bare_metal.shape_proof.is_some() || engine.ai_bare_metal.error_msg.is_none() {
            return Err("AiBareMetalState failed to reject bad [D,D] shape".to_string());
        }
        engine.ai_bare_metal.apply_source(PRESET_FUSED_TERNARY_FFN);
        if engine
            .ai_bare_metal
            .shape_proof
            .as_ref()
            .is_none_or(|p| !p.verified)
        {
            return Err("AiBareMetalState failed to re-verify AHSARE_FFN_V2".to_string());
        }

        // Verify live CPU matrix benchmarks & BitMat158 16x RAM reduction
        let bench = engine.ai_bare_metal.run_live_benchmark()?.clone();
        if bench.bitmat_ram_ratio < 15.9 || bench.bitmat_ram_ratio > 16.1 {
            return Err(format!(
                "expected BitMat158 ~16x RAM reduction, got {:.3}x",
                bench.bitmat_ram_ratio
            ));
        }

        // Verify -O3 -march=native clang compile & execution
        let bare_report = engine.ai_bare_metal.compile_and_run_native()?.clone();
        if bare_report.binary_size_bytes == 0 || !bare_report.checksum.is_finite() {
            return Err("AiBareMetalState bare-metal compile/run produced invalid report".to_string());
        }

        Ok(format!(
            "PASS | hash={} | jit={:.3}ms | cegis_pruned={} | loss={:.4} | polyglot=sandboxed | mesh_quorum=42 | native={}B | bell=[0.5,0,0,0.5] | energy={:.2}pJ | ahsr=ok | freeform=ok | http=200 | crdt_sync=ok | web_html={}B | wasm={}B | smt=ok | llvm_elf={}B | p2p_peers=3 | ws_tests=ok | pbe=ok | living_world=ok | ai_dsl=ok | token_save={:.1}% | t158_ram=16x",
            &mul_synth.proof_hash.to_hex()[..12],
            engine.last_compile_ms,
            abs_diff_synth.counterexamples_pruned,
            autodiff_after.loss,
            native_report.binary_size_bytes,
            targets.energy.estimated_pj,
            web_report.size_bytes,
            wasm_report.size_bytes,
            llvm_elf_report.binary_size_bytes,
            token_save_pct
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

static STUDIO_TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn unique_studio_temp_path(label: &str) -> std::path::PathBuf {
    let seq = STUDIO_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "ahsare_studio_{}_{}_{}",
        std::process::id(),
        seq,
        label
    ))
}

fn has_native_exec_magic(bytes: &[u8]) -> bool {
    #[cfg(target_os = "linux")]
    {
        bytes.starts_with(b"\x7fELF")
    }
    #[cfg(target_os = "macos")]
    {
        bytes.starts_with(b"\xcf\xfa\xed\xfe")
            || bytes.starts_with(b"\xfe\xed\xfa\xcf")
            || bytes.starts_with(b"\xca\xfe\xba\xbe")
    }
    #[cfg(target_os = "windows")]
    {
        bytes.starts_with(b"MZ")
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        !bytes.is_empty()
    }
}

fn sanitize_ahsare_ident(input: &str, fallback: &str) -> String {
    let mut cleaned: String = input
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    if cleaned.is_empty() {
        return fallback.to_string();
    }
    if cleaned
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_digit())
    {
        cleaned.insert_str(0, "v_");
    }
    cleaned
}

fn escape_ahsare_string(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push(' '),
            '\r' => {}
            _ => out.push(ch),
        }
    }
    out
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
        assert!(html.contains("Sipariş: 1 | Brüt: 12 USD"));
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

    #[test]
    fn tab6_visual_designer_codegen_and_freeform_transfer() {
        let mut engine = StudioEngine::new().expect("engine init");
        engine.designer.app_title = "Deneme Uygulama".to_string();
        engine.designer.counter_var = "puan".to_string();
        engine.designer.blocks = vec![
            DesignerBlock::Title("Puan: {puan}".to_string()),
            DesignerBlock::Badge("v1.0".to_string()),
            DesignerBlock::Text("Durum: {puan}".to_string()),
            DesignerBlock::ButtonInc {
                label: "Ekle (+3)".to_string(),
                delta: 3,
            },
            DesignerBlock::Slider {
                label: "Seviye".to_string(),
                min: 1,
                max: 20,
            },
            DesignerBlock::Progress {
                label: "Hedef".to_string(),
                max: 30,
            },
        ];
        engine
            .designer
            .add_block(DesignerBlock::Badge("Ek Rozet".to_string()));
        assert_eq!(engine.designer.blocks.len(), 7);
        engine.designer.move_up(6);
        assert!(matches!(engine.designer.blocks[5], DesignerBlock::Badge(_)));
        engine.designer.move_down(5);
        assert!(matches!(engine.designer.blocks[6], DesignerBlock::Badge(_)));
        engine.designer.remove_block(6);
        assert_eq!(engine.designer.blocks.len(), 6);

        // Verify both Turkish and English codegen compile cleanly
        let tr_src = engine.designer.generate_ahsare_source(Lang::Tr);
        assert!(tr_src.contains("ekran TasarimEkrani():"));
        assert!(tr_src.contains("rota GET \"/api/durum\""));
        let mut tr_interp = AhsareInterpreter::from_source(&tr_src).expect("TR source valid");
        assert!(!tr_interp.render_ui().expect("render TR UI").is_empty());

        let en_src = engine.designer.generate_ahsare_source(Lang::En);
        assert!(en_src.contains("view DesignerView():"));
        assert!(en_src.contains("route GET \"/api/status\""));
        let mut en_interp = AhsareInterpreter::from_source(&en_src).expect("EN source valid");
        assert!(!en_interp.render_ui().expect("render EN UI").is_empty());

        // Transfer to Tab 1 (FreeformLiveIde) and execute button click live
        engine.lang = Lang::Tr;
        engine.transfer_designer_to_freeform();
        assert_eq!(engine.active_scenario, StudioScenario::FreeformLiveIde);
        assert!(engine.freeform.last_error.is_none());
        engine.dispatch_freeform_action(0);
        let ui_dbg = format!("{:?}", engine.render_freeform_ui().expect("render transferred UI"));
        assert!(ui_dbg.contains("Puan: 3"));
    }

    #[test]
    fn tab6_smt_proof_and_counterexample() {
        let mut engine = StudioEngine::new().expect("engine init");
        match engine.run_smt_money_conservation() {
            ProofOutcome::Proven {
                proof_hash,
                elapsed_us,
            } => {
                assert_ne!(proof_hash, NodeHash::ZERO);
                assert!(engine.smt_demo.status.contains("KANITLANDI"));
                assert!(elapsed_us < 500_000);
            }
            other => panic!("expected Proven, got {other:?}"),
        }

        match engine.run_smt_missing_precondition() {
            ProofOutcome::Counterexample(m) => {
                assert!(m["a"] - m["amt"] < 0);
                assert!(engine.smt_demo.status.contains("KARŞI ÖRNEK"));
            }
            other => panic!("expected Counterexample, got {other:?}"),
        }
    }

    #[test]
    fn tab6_encrypted_p2p_gossip_converges_and_rejects_tamper() {
        let mut engine = StudioEngine::new().expect("engine init");
        engine
            .run_p2p_encrypted_gossip_demo()
            .expect("P2P gossip should succeed");
        assert_eq!(engine.p2p_demo.peer_addrs.len(), 3);
        assert_eq!(engine.p2p_demo.converged_entries.len(), 3);
        assert!(engine.p2p_demo.auth_rejection_verified);
        assert!(engine.p2p_demo.error.is_none());
    }

    #[test]
    fn tab6_cross_target_exports_and_llvm_elf() {
        let mut engine = StudioEngine::new().expect("engine init");
        engine.live_state.input_a = 6;
        engine.live_state.input_b = 7;
        engine.set_ast_operation(LiveAstOp::Mul).expect("mul");

        for target in [
            CrossTarget::AndroidGradle,
            CrossTarget::IosSwiftUi,
            CrossTarget::WebGpuWasm,
            CrossTarget::EmbeddedCortexM,
        ] {
            let out_dir = unique_studio_temp_path(&format!("unit_{}", target.label()));
            let report = engine
                .export_llvm_cross_target(target, &out_dir)
                .expect("cross export");
            assert!(!report.generated_files.is_empty());
            assert!(report.total_bytes > 0);
            let _ = std::fs::remove_dir_all(&out_dir);
        }

        let elf_path = unique_studio_temp_path("unit_llvm_oz");
        let elf_report = engine
            .compile_llvm_native_elf(LlvmOptLevel::EnergyOz, &elf_path)
            .expect("compile_llvm_native_elf");
        let elf_bytes = std::fs::read(&elf_report.output_path).expect("read native binary");
        let _ = std::fs::remove_file(&elf_report.output_path);
        assert!(has_native_exec_magic(&elf_bytes));
        assert_eq!(elf_report.stdout_output.trim(), "42");
    }

    #[test]
    fn kafe_kasasi_bilingual_tr_en_and_set_language() {
        let mut engine = StudioEngine::new().expect("engine init");
        assert_eq!(engine.freeform.active_template, FreeformTemplate::KafeKasasi);
        assert_eq!(
            engine.freeform.source.trim(),
            FreeformTemplate::KafeKasasi.source_for(Lang::Tr).trim()
        );

        // Turkish KafeKasasi interaction + /api/ciro route
        engine.dispatch_freeform_action(0); // +12 USD coffee
        engine.dispatch_freeform_action(1); // +5 USD croissant
        engine.dispatch_freeform_action(2); // +2 USD discount
        let tr_ui = format!("{:?}", engine.render_freeform_ui().expect("render TR kafe"));
        assert!(tr_ui.contains("Sipariş: 2 | Brüt: 17 USD | İndirim: 2 USD"));

        // Switch language to English while source is unmodified -> auto-loads English page
        engine.set_language(Lang::En);
        assert_eq!(engine.lang, Lang::En);
        assert!(engine.freeform.last_error.is_none());
        assert!(engine.freeform.source.contains("page \"☕ Ahsare Cafe\":"));
        engine.dispatch_freeform_action(0); // +12 USD coffee
        let en_ui = format!("{:?}", engine.render_freeform_ui().expect("render EN kafe"));
        assert!(en_ui.contains("Orders: 1 | Gross: 12 USD | Discount: 0 USD"));
        {
            let mut interp = engine.freeform.interpreter.lock().expect("lock");
            let route_res = interp.eval_route("GET", "/api/ciro").expect("EN /api/ciro");
            assert_eq!(route_res, "Revenue: 12 USD | Orders: 1");
        }

        // Custom user edit must NOT be overwritten on language toggle
        let custom = "page \"Custom\":\n    heading \"My Shop\"\n";
        engine.apply_freeform_source(custom);
        engine.set_language(Lang::Tr);
        assert_eq!(engine.freeform.source, custom);
    }

    #[test]
    fn tab6_workspace_load_lockfile_and_tests() {
        let mut engine = StudioEngine::new().expect("engine init");
        let ws_dir = unique_studio_temp_path("unit_ws");
        let report = engine
            .run_workspace_project_check(&ws_dir)
            .expect("workspace check");
        let _ = std::fs::remove_dir_all(&ws_dir);
        assert_eq!(report.total, 1);
        assert_eq!(report.passed, 1);
        assert_eq!(report.failed, 0);
        assert_eq!(engine.workspace_check.module_count, 2);
    }

    #[test]
    fn living_world_action_triggers_pulse_and_updates_vault() {
        let mut lw = LivingWorldState::new();
        assert_eq!(lw.gross_usd, 0);
        assert_eq!(lw.order_count, 0);
        assert!(lw.pulses.is_empty());

        lw.trigger_action(0); // +12 USD Coffee
        assert_eq!(lw.gross_usd, 12);
        assert_eq!(lw.order_count, 1);
        assert_eq!(lw.action_cards[0].pulse_count, 1);
        assert_eq!(lw.pulses.len(), 1);
        assert_eq!(lw.pulses[0].label, "+12 USD");
        assert_eq!(lw.timeline.len(), 2);

        lw.trigger_action(1); // +5 USD Croissant
        assert_eq!(lw.gross_usd, 17);
        assert_eq!(lw.order_count, 2);
        assert_eq!(lw.pulses.len(), 2);
        assert_eq!(lw.timeline.len(), 3);
    }

    #[test]
    fn living_world_invariant_shield_blocks_illegal_drain() {
        let mut lw = LivingWorldState::new();
        lw.trigger_action(0);
        assert_eq!(lw.gross_usd, 12);

        lw.test_illegal_drain();
        assert_eq!(lw.gross_usd, 12);
        assert_eq!(lw.order_count, 1);
        assert!(lw.shield_flash > 0.0);
        assert!(lw.last_shield_msg.contains("Değişmez Kural Engelledi"));

        // Negative custom action card must also be blocked when gross_usd + delta < 0
        lw.new_card_title = "💸 İade (-50 USD)".to_string();
        lw.new_card_delta = -50;
        lw.create_action_card();
        let neg_idx = lw.action_cards.len() - 1;
        lw.shield_flash = 0.0;
        lw.trigger_action(neg_idx);
        assert_eq!(lw.gross_usd, 12);
        assert!(lw.shield_flash > 0.0);
    }

    #[test]
    fn living_world_xray_pbe_edits_update_rule_and_hash() {
        let mut lw = LivingWorldState::new();
        let orig_hash = lw.rule_fn_hash;
        assert_eq!(lw.inferred_rule.apply(100), 90);
        assert!(lw.inferred_rule.describe_tr().contains("%10 İndirim"));

        // Edit examples in X-Ray mode: 40->40, 100->90 => 50+ USD for 10 USD Discount
        lw.examples[0] = ahsare_pbe::ExamplePair {
            input: 40,
            output: 40,
        };
        lw.examples[1] = ahsare_pbe::ExamplePair {
            input: 100,
            output: 90,
        };
        lw.infer_from_examples();

        assert!(lw.rule_error.is_none());
        assert_ne!(lw.rule_fn_hash, orig_hash);
        assert_eq!(
            lw.inferred_rule.kind,
            ahsare_pbe::LearnedRuleKind::ThresholdDiscount {
                threshold: 50,
                discount: 10,
            }
        );
        assert_eq!(lw.inferred_rule.apply(40), 40);
        assert_eq!(lw.inferred_rule.apply(100), 90);

        // Contradictory examples must surface rule_error cleanly
        lw.examples[0] = ahsare_pbe::ExamplePair {
            input: 100,
            output: 90,
        };
        lw.examples[1] = ahsare_pbe::ExamplePair {
            input: 100,
            output: 80,
        };
        lw.infer_from_examples();
        assert!(lw.rule_error.is_some());
    }

    #[test]
    fn living_world_timeline_rewind_and_future_branches() {
        let mut lw = LivingWorldState::new();
        lw.trigger_action(0); // +12
        lw.trigger_action(0); // +24
        assert_eq!(lw.gross_usd, 24);
        assert_eq!(lw.order_count, 2);

        let futures = lw.futures();
        assert_eq!(futures.len(), 3);
        assert_eq!(futures[0].projected_gross, 24 + 36);
        assert_eq!(futures[1].projected_gross, 24 + 120);
        assert_eq!(futures[2].projected_gross, 24 + 240);
        assert!(futures[2].reaches_goal);

        assert!(lw.rewind_to_step(0));
        assert_eq!(lw.gross_usd, 0);
        assert_eq!(lw.order_count, 0);
        assert_eq!(lw.active_step, 0);

        // Synthesized X-Ray code includes bilingual AST + BLAKE3 hash
        let xray_tr = lw.synthesize_xray_ahsare_code(Lang::Tr);
        assert!(xray_tr.contains("canli_kural"));
        assert!(xray_tr.contains(&lw.rule_fn_hash.to_hex()));
        let xray_en = lw.synthesize_xray_ahsare_code(Lang::En);
        assert!(xray_en.contains("Living World Vault"));
    }
}
