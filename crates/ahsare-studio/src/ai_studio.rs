//! AI-First Bare-Metal Matrix IDE view (`⚡ AI Bare-Metal`) for Ahsare Studio v2.0.
//!
//! Combines the zero-layer [`ahsare_ai_dsl`] parser, symbolic shape proof verifier,
//! LLM subword token-savings comparator, and native `-O3 -march=native` C99/SIMD compiler
//! with live CPU benchmarks from [`ahsare_matrix`] (`DenseMatF32`, `BitMat158`,
//! `SparseZeroSkipMat`, `LowRankMat`, `FusedFfnKernel`).

use ahsare_ai_dsl::{
    compare_tokens, compile_and_run_bare_metal, emit_bare_metal_c, parse_ai_kernel, verify_shapes,
    AiKernel, BareMetalRunReport, ShapeProof, TokenSavingsReport, AHSARE_FFN_V2, PYTORCH_FFN_REF,
};
use ahsare_matrix::{
    BitMat158, DenseMatF32, FusedFfnKernel, LowRankMat, SparseZeroSkipMat,
};
use ahsare_projection::Lang;
use eframe::egui::{self, Color32, RichText, Stroke};
use std::hint::black_box;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

/// Default benchmark batch size (`B`).
pub const BENCH_BATCH: usize = 8;
/// Default benchmark embedding dimension (`D`).
pub const BENCH_DIM: usize = 256;
/// Default benchmark FFN hidden dimension (`H`).
pub const BENCH_HIDDEN: usize = 512;

/// Preset 1: Default 3-line fused 1.58-bit ternary FFN kernel.
pub const PRESET_FUSED_TERNARY_FFN: &str = AHSARE_FFN_V2;

/// Preset 2: Deliberate shape mismatch (`w2:t158[D,D]` instead of `[H,D]`).
pub const PRESET_BAD_SHAPE_TEST: &str = "\
@bare @noalloc @tile(64)
fn ffn[B,D,H](x:f16[B,D], w1:t158[D,H], w2:t158[D,D]) -> f16[B,D]:
    rms(x) |> (w1 ⊕ silu) |> w2";

/// Preset 3: 2:4 structured sparse (`sp24`) FFN kernel.
pub const PRESET_SPARSE_2_4: &str = "\
@bare @noalloc @tile(64)
fn ffn_sp24[B,D,H](x:f16[B,D], w1:sp24[D,H], w2:sp24[H,D]) -> f16[B,D]:
    rms(x) |> (w1 ⊕ silu) |> w2";

static BARE_METAL_SEQ: AtomicU64 = AtomicU64::new(0);

/// Visual accent category for a benchmarked matrix engine row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BenchAccent {
    /// Baseline `f32` dense matrix.
    Baseline,
    /// 1.58-bit ternary packed add-only matrix (`BitMat158`).
    Ternary,
    /// 2:4 structured sparse zero-skipping CSR matrix.
    Sparse,
    /// Factorized `U · V` low-rank matrix.
    LowRank,
    /// Zero-DRAM L1-tiled fused FFN kernel (`FusedFfnKernel`).
    Fused,
}

/// Single row in the live CPU benchmark comparison table and bar charts.
#[derive(Debug, Clone, PartialEq)]
pub struct AiBenchEntry {
    /// Engine name.
    pub label: &'static str,
    /// Turkish subtitle describing the representation.
    pub detail_tr: &'static str,
    /// English subtitle describing the representation.
    pub detail_en: &'static str,
    /// Weight buffer memory footprint in bytes.
    pub memory_bytes: usize,
    /// Measured execution latency per forward pass in microseconds.
    pub latency_us: f64,
    /// Color accent category.
    pub accent: BenchAccent,
}

/// Live CPU benchmark results across all five [`ahsare_matrix`] representations.
#[derive(Debug, Clone, PartialEq)]
pub struct AiBenchMetrics {
    /// Benchmark batch size (`B`).
    pub batch: usize,
    /// Benchmark embedding dimension (`D`).
    pub dim: usize,
    /// Benchmark hidden dimension (`H`).
    pub hidden: usize,
    /// L1 cache tile size used by [`FusedFfnKernel`].
    pub tile_size: usize,
    /// `DenseMatF32` `[D, H]` weight bytes.
    pub dense_bytes: usize,
    /// `BitMat158` `[D, H]` packed weight bytes (~16x smaller than `DenseMatF32`).
    pub bitmat_bytes: usize,
    /// `SparseZeroSkipMat` 2:4 CSR `[D, H]` weight bytes.
    pub sparse_bytes: usize,
    /// `LowRankMat` (`rank = 32`) `[D, H]` factor bytes.
    pub lowrank_bytes: usize,
    /// `FusedFfnKernel` total (`w1 + w2`) packed ternary weight bytes.
    pub fused_ffn_bytes: usize,
    /// `DenseMatF32` average latency in microseconds.
    pub dense_us: f64,
    /// `BitMat158` add-only average latency in microseconds.
    pub bitmat_us: f64,
    /// `SparseZeroSkipMat` zero-skipping average latency in microseconds.
    pub sparse_us: f64,
    /// `LowRankMat` factorized average latency in microseconds.
    pub lowrank_us: f64,
    /// `FusedFfnKernel` L1-tiled full-FFN average latency in microseconds.
    pub fused_ffn_us: f64,
    /// Memory compression ratio `dense_bytes / bitmat_bytes` (~16.0x).
    pub bitmat_ram_ratio: f64,
    /// Measured structured sparsity ratio of `SparseZeroSkipMat` (`>= 0.5`).
    pub sparse_sparsity: f32,
    /// Combined finite output checksum confirming non-elided computation.
    pub checksum: f32,
}

impl AiBenchMetrics {
    /// Returns all five benchmark entries in display order for uniform bar rendering.
    pub fn entries(&self) -> [AiBenchEntry; 5] {
        [
            AiBenchEntry {
                label: "DenseMatF32",
                detail_tr: "Taban f32 [256x512]",
                detail_en: "Baseline f32 [256x512]",
                memory_bytes: self.dense_bytes,
                latency_us: self.dense_us,
                accent: BenchAccent::Baseline,
            },
            AiBenchEntry {
                label: "BitMat158 (t158)",
                detail_tr: "1.58-bit 4 ağırlık/byte · yalnızca toplama",
                detail_en: "1.58-bit 4 weights/byte · add-only",
                memory_bytes: self.bitmat_bytes,
                latency_us: self.bitmat_us,
                accent: BenchAccent::Ternary,
            },
            AiBenchEntry {
                label: "SparseZeroSkip (sp24)",
                detail_tr: "2:4 CSR seyrek · sıfır atlamalı",
                detail_en: "2:4 CSR sparse · zero-skipping",
                memory_bytes: self.sparse_bytes,
                latency_us: self.sparse_us,
                accent: BenchAccent::Sparse,
            },
            AiBenchEntry {
                label: "LowRankMat (r=32)",
                detail_tr: "U·V çarpanlı · sıfır tahsis",
                detail_en: "Factorized U·V · zero-alloc",
                memory_bytes: self.lowrank_bytes,
                latency_us: self.lowrank_us,
                accent: BenchAccent::LowRank,
            },
            AiBenchEntry {
                label: "FusedFfnKernel (L1)",
                detail_tr: "RMSNorm→t158→SiLU→t158 (w1+w2)",
                detail_en: "RMSNorm→t158→SiLU→t158 (w1+w2)",
                memory_bytes: self.fused_ffn_bytes,
                latency_us: self.fused_ffn_us,
                accent: BenchAccent::Fused,
            },
        ]
    }
}

/// Self-contained headless-testable state for the `⚡ AI Bare-Metal` Matrix IDE view.
pub struct AiBareMetalState {
    /// Editable 3-line Ahsare AI-DSL kernel source.
    pub kernel_source: String,
    /// Latest parsed kernel AST when syntax is valid.
    pub parsed_kernel: Option<AiKernel>,
    /// Latest symbolic shape proof certificate when `verify_shapes` succeeds.
    pub shape_proof: Option<ShapeProof>,
    /// Latest parse or symbolic `ShapeMismatch` diagnostic message.
    pub error_msg: Option<String>,
    /// Live token comparison against [`PYTORCH_FFN_REF`].
    pub token_report: TokenSavingsReport,
    /// Live generated zero-alloc C99/SIMD bare-metal preview.
    pub c99_preview: String,
    /// Most recent live CPU matrix benchmark results.
    pub bench_metrics: Option<AiBenchMetrics>,
    /// Most recent `-O3 -march=native` `clang` compilation and execution report.
    pub bare_metal_report: Option<BareMetalRunReport>,
    /// Error from the latest bare-metal compilation attempt, if any.
    pub bare_metal_error: Option<String>,
}

impl Default for AiBareMetalState {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for AiBareMetalState {
    fn drop(&mut self) {
        if let Some(report) = self.bare_metal_report.take() {
            let _ = std::fs::remove_file(&report.output_path);
        }
    }
}

impl AiBareMetalState {
    /// Initializes [`AiBareMetalState`] with [`AHSARE_FFN_V2`], verifying shapes,
    /// token savings, and C99 preview immediately.
    pub fn new() -> Self {
        let mut state = Self {
            kernel_source: AHSARE_FFN_V2.to_string(),
            parsed_kernel: None,
            shape_proof: None,
            error_msg: None,
            token_report: compare_tokens(PYTORCH_FFN_REF, AHSARE_FFN_V2),
            c99_preview: String::new(),
            bench_metrics: None,
            bare_metal_report: None,
            bare_metal_error: None,
        };
        state.reparse_and_verify();
        state
    }

    /// Replaces `kernel_source` (e.g., from a 1-click preset) and immediately
    /// reparses, verifies symbolic shapes, updates token savings, and emits C99.
    pub fn apply_source(&mut self, src: impl Into<String>) {
        self.kernel_source = src.into();
        self.reparse_and_verify();
    }

    /// Reparses `kernel_source`, verifies symbolic tensor shapes, refreshes
    /// `token_report`, and regenerates `c99_preview` on every edit.
    pub fn reparse_and_verify(&mut self) {
        self.token_report = compare_tokens(PYTORCH_FFN_REF, &self.kernel_source);

        match parse_ai_kernel(&self.kernel_source) {
            Ok(kernel) => {
                self.c99_preview = emit_bare_metal_c(&kernel);
                match verify_shapes(&kernel) {
                    Ok(proof) => {
                        self.shape_proof = Some(proof);
                        self.error_msg = None;
                    }
                    Err(err) => {
                        self.shape_proof = None;
                        self.error_msg = Some(err.to_string());
                    }
                }
                self.parsed_kernel = Some(kernel);
            }
            Err(err) => {
                self.parsed_kernel = None;
                self.shape_proof = None;
                self.error_msg = Some(err.to_string());
                self.c99_preview.clear();
            }
        }
    }

    /// Executes a live CPU benchmark (`8x256x512`) comparing [`DenseMatF32`],
    /// [`BitMat158`], [`SparseZeroSkipMat`], [`LowRankMat`], and [`FusedFfnKernel`].
    pub fn run_live_benchmark(&mut self) -> Result<&AiBenchMetrics, String> {
        const ITERS: usize = 8;

        let batch = BENCH_BATCH;
        let dim = BENCH_DIM;
        let hidden = BENCH_HIDDEN;
        let tile_size = self
            .parsed_kernel
            .as_ref()
            .map(|k| k.tile_size)
            .unwrap_or(64)
            .max(1);

        let x: Vec<f32> = (0..(batch * dim))
            .map(|i| {
                if i % 5 == 0 {
                    0.0
                } else {
                    ((i % 29) as f32 - 14.0) * 0.05
                }
            })
            .collect();

        let w1_dense = DenseMatF32::deterministic_init(dim, hidden, 42);
        let w2_dense = DenseMatF32::deterministic_init(hidden, dim, 99);
        let bitmat_w1 = BitMat158::from_f32_absmean(&w1_dense.data, dim, hidden)
            .map_err(|e| format!("BitMat158 w1 init failed: {e}"))?;
        let bitmat_w2 = BitMat158::from_f32_absmean(&w2_dense.data, hidden, dim)
            .map_err(|e| format!("BitMat158 w2 init failed: {e}"))?;
        let sparse_w1 = SparseZeroSkipMat::from_2_4_structured(&w1_dense.data, dim, hidden)
            .map_err(|e| format!("SparseZeroSkipMat init failed: {e}"))?;
        let lowrank_w1 = LowRankMat::deterministic_init(dim, hidden, 32, 77)
            .map_err(|e| format!("LowRankMat init failed: {e}"))?;
        let fused_kernel =
            FusedFfnKernel::new(dim, hidden, tile_size, bitmat_w1.clone(), bitmat_w2.clone())
                .map_err(|e| format!("FusedFfnKernel init failed: {e}"))?;

        let mut out_hidden = vec![0.0_f32; batch * hidden];
        let mut out_dim = vec![0.0_f32; batch * dim];
        let mut lowrank_scratch = vec![0.0_f32; batch * lowrank_w1.rank];
        let mut fused_scratch = vec![0.0_f32; batch * dim + tile_size];

        let mut checksum = 0.0_f32;

        // Warmup once to stabilize caches before timing.
        w1_dense
            .matmul(&x, batch, &mut out_hidden)
            .map_err(|e| e.to_string())?;
        bitmat_w1
            .matmul_add_only(&x, batch, &mut out_hidden)
            .map_err(|e| e.to_string())?;
        sparse_w1
            .matmul_zero_skip(&x, batch, &mut out_hidden)
            .map_err(|e| e.to_string())?;
        lowrank_w1
            .matmul_factorized(&x, batch, &mut lowrank_scratch, &mut out_hidden)
            .map_err(|e| e.to_string())?;
        fused_kernel
            .forward(&x, batch, &mut fused_scratch, &mut out_dim)
            .map_err(|e| e.to_string())?;

        let dense_us = time_iters_us(ITERS, || {
            w1_dense
                .matmul(black_box(&x), batch, &mut out_hidden)
                .map_err(|e| e.to_string())?;
            checksum += black_box(out_hidden[0]);
            Ok(())
        })?;

        let bitmat_us = time_iters_us(ITERS, || {
            bitmat_w1
                .matmul_add_only(black_box(&x), batch, &mut out_hidden)
                .map_err(|e| e.to_string())?;
            checksum += black_box(out_hidden[1]);
            Ok(())
        })?;

        let sparse_us = time_iters_us(ITERS, || {
            sparse_w1
                .matmul_zero_skip(black_box(&x), batch, &mut out_hidden)
                .map_err(|e| e.to_string())?;
            checksum += black_box(out_hidden[2]);
            Ok(())
        })?;

        let lowrank_us = time_iters_us(ITERS, || {
            lowrank_w1
                .matmul_factorized(
                    black_box(&x),
                    batch,
                    &mut lowrank_scratch,
                    &mut out_hidden,
                )
                .map_err(|e| e.to_string())?;
            checksum += black_box(out_hidden[3]);
            Ok(())
        })?;

        let fused_ffn_us = time_iters_us(ITERS, || {
            fused_kernel
                .forward(black_box(&x), batch, &mut fused_scratch, &mut out_dim)
                .map_err(|e| e.to_string())?;
            checksum += black_box(out_dim[0]);
            Ok(())
        })?;

        let dense_bytes = w1_dense.memory_bytes();
        let bitmat_bytes = bitmat_w1.memory_bytes();
        let bitmat_ram_ratio = if bitmat_bytes == 0 {
            0.0
        } else {
            dense_bytes as f64 / bitmat_bytes as f64
        };

        self.bench_metrics = Some(AiBenchMetrics {
            batch,
            dim,
            hidden,
            tile_size,
            dense_bytes,
            bitmat_bytes,
            sparse_bytes: sparse_w1.memory_bytes(),
            lowrank_bytes: lowrank_w1.memory_bytes(),
            fused_ffn_bytes: bitmat_w1.memory_bytes() + bitmat_w2.memory_bytes(),
            dense_us,
            bitmat_us,
            sparse_us,
            lowrank_us,
            fused_ffn_us,
            bitmat_ram_ratio,
            sparse_sparsity: sparse_w1.sparsity_ratio(),
            checksum,
        });

        Ok(self
            .bench_metrics
            .as_ref()
            .expect("bench_metrics just initialized"))
    }

    /// Compiles and executes the currently verified [`AiKernel`] via `clang -O3 -march=native`.
    pub fn compile_and_run_native(&mut self) -> Result<&BareMetalRunReport, String> {
        if let Some(err) = &self.error_msg {
            let msg = format!("Cannot compile invalid kernel: {err}");
            self.bare_metal_error = Some(msg.clone());
            return Err(msg);
        }
        if self.shape_proof.is_none() {
            let msg = "Symbolic shape proof is required before native compilation".to_string();
            self.bare_metal_error = Some(msg.clone());
            return Err(msg);
        }
        let kernel = self
            .parsed_kernel
            .as_ref()
            .ok_or_else(|| "No parsed AI kernel available".to_string())?;

        let seq = BARE_METAL_SEQ.fetch_add(1, Ordering::Relaxed);
        let out_path = std::env::temp_dir().join(format!(
            "ahsare_studio_bare_metal_{}_{}",
            std::process::id(),
            seq
        ));

        match compile_and_run_bare_metal(kernel, BENCH_BATCH, BENCH_DIM, BENCH_HIDDEN, &out_path) {
            Ok(report) => {
                if let Some(prev) = self.bare_metal_report.take() {
                    let _ = std::fs::remove_file(&prev.output_path);
                }
                self.bare_metal_error = None;
                self.bare_metal_report = Some(report);
                Ok(self
                    .bare_metal_report
                    .as_ref()
                    .expect("bare_metal_report just stored"))
            }
            Err(err) => {
                let msg = err.to_string();
                self.bare_metal_error = Some(msg.clone());
                Err(msg)
            }
        }
    }
}

fn time_iters_us<F>(iters: usize, mut f: F) -> Result<f64, String>
where
    F: FnMut() -> Result<(), String>,
{
    let start = Instant::now();
    for _ in 0..iters {
        f()?;
    }
    let elapsed_us = start.elapsed().as_secs_f64() * 1_000_000.0;
    Ok(elapsed_us / iters.max(1) as f64)
}

#[derive(Copy, Clone)]
struct AiPalette {
    card_bg: Color32,
    sub_card_bg: Color32,
    card_border: Color32,
    text_primary: Color32,
    text_muted: Color32,
    accent_blue: Color32,
    accent_emerald: Color32,
    accent_red: Color32,
    accent_amber: Color32,
    accent_violet: Color32,
    guide_bg: Color32,
    guide_border: Color32,
    ok_bg: Color32,
    err_bg: Color32,
    track_bg: Color32,
}

impl AiPalette {
    fn from_dark(dark_mode: bool) -> Self {
        if dark_mode {
            Self {
                card_bg: Color32::from_rgb(20, 27, 40),
                sub_card_bg: Color32::from_rgb(15, 21, 32),
                card_border: Color32::from_rgb(42, 56, 80),
                text_primary: Color32::from_rgb(241, 245, 249),
                text_muted: Color32::from_rgb(148, 163, 184),
                accent_blue: Color32::from_rgb(56, 189, 248),
                accent_emerald: Color32::from_rgb(52, 211, 153),
                accent_red: Color32::from_rgb(248, 113, 113),
                accent_amber: Color32::from_rgb(251, 191, 36),
                accent_violet: Color32::from_rgb(167, 139, 250),
                guide_bg: Color32::from_rgb(22, 34, 54),
                guide_border: Color32::from_rgb(56, 189, 248),
                ok_bg: Color32::from_rgb(12, 45, 36),
                err_bg: Color32::from_rgb(55, 20, 26),
                track_bg: Color32::from_rgb(30, 41, 59),
            }
        } else {
            Self {
                card_bg: Color32::WHITE,
                sub_card_bg: Color32::from_rgb(248, 250, 252),
                card_border: Color32::from_rgb(203, 213, 225),
                text_primary: Color32::from_rgb(15, 23, 42),
                text_muted: Color32::from_rgb(71, 85, 105),
                accent_blue: Color32::from_rgb(37, 99, 235),
                accent_emerald: Color32::from_rgb(5, 150, 105),
                accent_red: Color32::from_rgb(220, 38, 38),
                accent_amber: Color32::from_rgb(217, 119, 6),
                accent_violet: Color32::from_rgb(124, 58, 237),
                guide_bg: Color32::from_rgb(239, 246, 255),
                guide_border: Color32::from_rgb(147, 197, 253),
                ok_bg: Color32::from_rgb(236, 253, 245),
                err_bg: Color32::from_rgb(254, 242, 242),
                track_bg: Color32::from_rgb(226, 232, 240),
            }
        }
    }

    fn card_frame(&self) -> egui::Frame {
        egui::Frame::none()
            .fill(self.card_bg)
            .stroke(Stroke::new(1.0_f32, self.card_border))
            .rounding(10.0)
            .inner_margin(egui::Margin::same(14.0))
    }

    fn accent_color(&self, accent: BenchAccent) -> Color32 {
        match accent {
            BenchAccent::Baseline => self.accent_amber,
            BenchAccent::Ternary => self.accent_emerald,
            BenchAccent::Sparse => self.accent_blue,
            BenchAccent::LowRank => self.accent_violet,
            BenchAccent::Fused => Color32::from_rgb(16, 185, 129),
        }
    }
}

/// Renders the clean, bright 2-pane `⚡ AI Bare-Metal` Matrix IDE workspace.
pub fn draw_ai_bare_metal(
    ui: &mut egui::Ui,
    state: &mut AiBareMetalState,
    lang: Lang,
    dark_mode: bool,
) {
    let is_tr = lang == Lang::Tr;
    let pal = AiPalette::from_dark(dark_mode);

    egui::ScrollArea::vertical()
        .id_salt("ai_bare_metal_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            draw_guide_banner(ui, pal, is_tr);
            ui.add_space(10.0);

            ui.columns(2, |cols| {
                draw_left_pane(&mut cols[0], state, pal, is_tr);
                draw_right_pane(&mut cols[1], state, pal, is_tr);
            });
        });
}

fn draw_guide_banner(ui: &mut egui::Ui, pal: AiPalette, is_tr: bool) {
    egui::Frame::none()
        .fill(pal.guide_bg)
        .stroke(Stroke::new(1.0_f32, pal.guide_border))
        .rounding(10.0)
        .inner_margin(egui::Margin::same(12.0))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(if is_tr {
                        "⚡ Ahsare v2.0 — AI-First Bare-Metal Matrix IDE"
                    } else {
                        "⚡ Ahsare v2.0 — AI-First Bare-Metal Matrix IDE"
                    })
                    .strong()
                    .size(14.5)
                    .color(pal.accent_blue),
                );
            });
            ui.add_space(3.0);
            ui.label(
                RichText::new(if is_tr {
                    "Yapay zekâ ve donanım için sıfır katmanlı dil: Soldaki 3 satırlık çekirdeği düzenle (ör. `w2:t158[H,D]` yerine `D,D` yaz -> anında şekil hatası yakalanır), sağda token tasarrufunu, 16x RAM düşüşünü ve `-O3 -march=native` hızını canlı ölç!"
                } else {
                    "Zero-layer language for AI & hardware: edit the 3-line kernel on the left (e.g. replace `w2:t158[H,D]` with `D,D` -> instant shape mismatch caught), and measure token savings, 16x RAM reduction, and `-O3 -march=native` speed live on the right!"
                })
                .size(12.5)
                .color(pal.text_primary),
            );
        });
}

fn draw_left_pane(
    ui: &mut egui::Ui,
    state: &mut AiBareMetalState,
    pal: AiPalette,
    is_tr: bool,
) {
    // 1. Preset chips + Live Monospace AI-DSL Editor
    pal.card_frame().show(ui, |ui| {
        ui.label(
            RichText::new(if is_tr {
                "✍️ Sıfır Katmanlı AI-DSL Çekirdek Editörü"
            } else {
                "✍️ Zero-Layer AI-DSL Kernel Editor"
            })
            .strong()
            .size(14.5)
            .color(pal.text_primary),
        );
        ui.add_space(6.0);

        ui.horizontal_wrapped(|ui| {
            let presets = [
                (
                    if is_tr {
                        "⚡ Fused Ternary FFN (t158)"
                    } else {
                        "⚡ Fused Ternary FFN (t158)"
                    },
                    PRESET_FUSED_TERNARY_FFN,
                    false,
                ),
                (
                    if is_tr {
                        "❌ Hatalı Boyut Testi ([D,D])"
                    } else {
                        "❌ Bad Shape Test ([D,D])"
                    },
                    PRESET_BAD_SHAPE_TEST,
                    true,
                ),
                (
                    if is_tr {
                        "🔗 Seyrek (sp24)"
                    } else {
                        "🔗 Sparse (sp24)"
                    },
                    PRESET_SPARSE_2_4,
                    false,
                ),
            ];

            for (label, src, is_error_preset) in presets {
                let active = state.kernel_source.trim() == src.trim();
                let btn = if active {
                    egui::Button::new(RichText::new(label).small().strong().color(Color32::WHITE))
                        .fill(if is_error_preset {
                            pal.accent_red
                        } else {
                            pal.accent_blue
                        })
                } else {
                    egui::Button::new(RichText::new(label).small().color(if is_error_preset {
                        pal.accent_red
                    } else {
                        pal.text_primary
                    }))
                };
                if ui.add(btn).clicked() {
                    state.apply_source(src);
                }
            }
        });

        ui.add_space(8.0);

        let editor = egui::TextEdit::multiline(&mut state.kernel_source)
            .code_editor()
            .font(egui::TextStyle::Monospace)
            .desired_width(f32::INFINITY)
            .desired_rows(5);
        if ui.add(editor).changed() {
            state.reparse_and_verify();
        }
    });

    ui.add_space(10.0);

    // 2. Live Symbolic Shape Proof Card
    draw_shape_proof_card(ui, state, pal, is_tr);

    ui.add_space(10.0);

    // 3. Live Token Savings Bar
    draw_token_savings_card(ui, state, pal, is_tr);

    ui.add_space(10.0);

    // 4. Collapsible Bare-Metal C99/SIMD Preview
    pal.card_frame().show(ui, |ui| {
        let header_title = if is_tr {
            "🦴 Üretilen Bare-Metal C99/SIMD Kodu"
        } else {
            "🦴 Generated Bare-Metal C99/SIMD Code"
        };
        egui::CollapsingHeader::new(RichText::new(header_title).strong().color(pal.text_primary))
            .default_open(false)
            .show(ui, |ui| {
                if state.c99_preview.is_empty() {
                    ui.label(
                        RichText::new(if is_tr {
                            "C99 üretimi için geçerli sözdizimi gerekli."
                        } else {
                            "Valid syntax is required to generate C99 code."
                        })
                        .small()
                        .color(pal.text_muted),
                    );
                } else {
                    ui.label(
                        RichText::new(format!(
                            "restrict · 0 malloc/free · {} bytes",
                            state.c99_preview.len()
                        ))
                        .monospace()
                        .small()
                        .color(pal.accent_emerald),
                    );
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical()
                        .id_salt("c99_preview_scroll")
                        .max_height(220.0)
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut state.c99_preview.as_str())
                                    .font(egui::TextStyle::Monospace)
                                    .desired_width(f32::INFINITY),
                            );
                        });
                }
            });
    });
}

fn draw_shape_proof_card(
    ui: &mut egui::Ui,
    state: &AiBareMetalState,
    pal: AiPalette,
    is_tr: bool,
) {
    let (bg, border) = if state.shape_proof.is_some() {
        (pal.ok_bg, pal.accent_emerald)
    } else {
        (pal.err_bg, pal.accent_red)
    };

    egui::Frame::none()
        .fill(bg)
        .stroke(Stroke::new(1.2_f32, border))
        .rounding(10.0)
        .inner_margin(egui::Margin::same(14.0))
        .show(ui, |ui| {
            if let Some(proof) = &state.shape_proof {
                let flow = format_shape_flow(state.parsed_kernel.as_ref(), proof);
                ui.label(
                    RichText::new(if is_tr {
                        format!("✓ Şekil Kanıtlandı: {flow}")
                    } else {
                        format!("✓ Shape Proven: {flow}")
                    })
                    .strong()
                    .size(14.0)
                    .color(pal.accent_emerald),
                );
                ui.add_space(4.0);
                for step in &proof.steps {
                    ui.label(
                        RichText::new(format!("  • {step}"))
                            .monospace()
                            .small()
                            .color(pal.text_primary),
                    );
                }
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!(
                        "BLAKE3 Proof: {:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
                        proof.proof_hash[0],
                        proof.proof_hash[1],
                        proof.proof_hash[2],
                        proof.proof_hash[3],
                        proof.proof_hash[4],
                        proof.proof_hash[5]
                    ))
                    .monospace()
                    .small()
                    .color(pal.text_muted),
                );
            } else {
                let err = state
                    .error_msg
                    .as_deref()
                    .unwrap_or("Unknown shape/parse error");
                ui.label(
                    RichText::new(if is_tr {
                        "✗ Derleme Zamanı Şekil / Sözdizimi Hatası (ShapeMismatch)"
                    } else {
                        "✗ Compile-Time Shape / Syntax Error (ShapeMismatch)"
                    })
                    .strong()
                    .size(14.0)
                    .color(pal.accent_red),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(err)
                        .monospace()
                        .small()
                        .color(pal.text_primary),
                );
            }
        });
}

fn format_shape_flow(kernel: Option<&AiKernel>, proof: &ShapeProof) -> String {
    let mut chain = Vec::new();
    for step in &proof.steps {
        if let Some((_, rest)) = step.split_once(": ") {
            if let Some((lhs, rhs)) = rest.split_once(" -> ") {
                let lhs = lhs.trim();
                let rhs = rhs.split_whitespace().next().unwrap_or("").trim();
                if chain.is_empty() && !lhs.is_empty() {
                    chain.push(lhs.to_string());
                }
                if !rhs.is_empty() && chain.last().map(String::as_str) != Some(rhs) {
                    chain.push(rhs.to_string());
                }
            }
        }
    }
    if !chain.is_empty() {
        return chain.join(" -> ");
    }
    kernel
        .map(|k| k.return_shape.to_string())
        .unwrap_or_else(|| "[B,D]".to_string())
}

fn draw_token_savings_card(
    ui: &mut egui::Ui,
    state: &AiBareMetalState,
    pal: AiPalette,
    is_tr: bool,
) {
    let report = &state.token_report;
    pal.card_frame().show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(if is_tr {
                    "📉 Token Tasarrufu Barı"
                } else {
                    "📉 Token Savings Bar"
                })
                .strong()
                .size(14.0)
                .color(pal.text_primary),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!(
                        "PyTorch: {} token  vs  Ahsare: {} token (%{:.1} {})",
                        report.pytorch_tokens,
                        report.ahsare_tokens,
                        report.savings_percent,
                        if is_tr { "Tasarruf!" } else { "Saved!" }
                    ))
                    .strong()
                    .small()
                    .color(pal.accent_emerald),
                );
            });
        });

        ui.add_space(6.0);
        let max_tok = report.pytorch_tokens.max(report.ahsare_tokens).max(1) as f32;
        draw_metric_bar(
            ui,
            pal,
            "PyTorch + Triton",
            report.pytorch_tokens as f32 / max_tok,
            format!("{} token", report.pytorch_tokens),
            pal.accent_amber,
        );
        ui.add_space(4.0);
        draw_metric_bar(
            ui,
            pal,
            "Ahsare AI-DSL v2",
            report.ahsare_tokens as f32 / max_tok,
            format!(
                "{} token (-%{:.1})",
                report.ahsare_tokens, report.savings_percent
            ),
            pal.accent_emerald,
        );
    });
}

fn draw_right_pane(
    ui: &mut egui::Ui,
    state: &mut AiBareMetalState,
    pal: AiPalette,
    is_tr: bool,
) {
    // 1. Live Matrix & Fused FFN CPU Benchmark Card
    pal.card_frame().show(ui, |ui| {
        ui.label(
            RichText::new(if is_tr {
                "📊 Canlı CPU Matris & Fused FFN Karşılaştırması"
            } else {
                "📊 Live CPU Matrix & Fused FFN Comparison"
            })
            .strong()
            .size(14.5)
            .color(pal.text_primary),
        );
        ui.add_space(6.0);

        let bench_btn = egui::Button::new(
            RichText::new(if is_tr {
                "🚀 Canlı Donanım Benchmark Çalıştır (8x256x512)"
            } else {
                "🚀 Run Live Hardware Benchmark (8x256x512)"
            })
            .strong()
            .color(Color32::WHITE),
        )
        .fill(pal.accent_blue);
        if ui.add(bench_btn).clicked() {
            let _ = state.run_live_benchmark();
        }

        ui.add_space(8.0);

        if let Some(m) = &state.bench_metrics {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!(
                        "BitMat158: {:.1}x RAM {} ({:.1} KB vs {:.1} KB)",
                        m.bitmat_ram_ratio,
                        if is_tr { "Düşüşü" } else { "Reduction" },
                        m.bitmat_bytes as f64 / 1024.0,
                        m.dense_bytes as f64 / 1024.0
                    ))
                    .strong()
                    .small()
                    .color(pal.accent_emerald),
                );
                ui.separator();
                ui.label(
                    RichText::new(format!(
                        "sp24: %{:.0} {}",
                        m.sparse_sparsity * 100.0,
                        if is_tr { "Seyreklik" } else { "Sparsity" }
                    ))
                    .small()
                    .color(pal.accent_blue),
                );
            });

            ui.add_space(8.0);
            let entries = m.entries();

            // Visual RAM Bars
            ui.label(
                RichText::new(if is_tr {
                    "💾 Bellek Ayak İzi (RAM)"
                } else {
                    "💾 Memory Footprint (RAM)"
                })
                .strong()
                .small()
                .color(pal.text_muted),
            );
            ui.add_space(4.0);
            let max_bytes = entries
                .iter()
                .map(|e| e.memory_bytes)
                .max()
                .unwrap_or(1)
                .max(1) as f32;
            for entry in &entries {
                let ratio = entry.memory_bytes as f32 / max_bytes;
                let value_label = format!(
                    "{:.1} KB ({})",
                    entry.memory_bytes as f64 / 1024.0,
                    if is_tr {
                        entry.detail_tr
                    } else {
                        entry.detail_en
                    }
                );
                draw_metric_bar(
                    ui,
                    pal,
                    entry.label,
                    ratio,
                    value_label,
                    pal.accent_color(entry.accent),
                );
                ui.add_space(3.0);
            }

            ui.add_space(8.0);

            // Visual CPU Latency Bars
            ui.label(
                RichText::new(if is_tr {
                    "⏱️ CPU Gecikmesi (mikrosaniye / geçiş)"
                } else {
                    "⏱️ CPU Latency (µs / pass)"
                })
                .strong()
                .small()
                .color(pal.text_muted),
            );
            ui.add_space(4.0);
            let max_us = entries
                .iter()
                .map(|e| e.latency_us)
                .fold(0.0_f64, f64::max)
                .max(1.0) as f32;
            for entry in &entries {
                let ratio = (entry.latency_us as f32) / max_us;
                let value_label = format!("{:.1} µs", entry.latency_us);
                draw_metric_bar(
                    ui,
                    pal,
                    entry.label,
                    ratio,
                    value_label,
                    pal.accent_color(entry.accent),
                );
                ui.add_space(3.0);
            }
        } else {
            ui.label(
                RichText::new(if is_tr {
                    "DenseMatF32, 1.58-bit BitMat158 (16x RAM tasarrufu), 2:4 SparseZeroSkipMat, LowRankMat ve L1-tiled FusedFfnKernel çekirdeklerini CPU'nda ölçmek için yukarıdaki düğmeye tıkla."
                } else {
                    "Click the button above to benchmark DenseMatF32, 1.58-bit BitMat158 (16x RAM reduction), 2:4 SparseZeroSkipMat, LowRankMat, and L1-tiled FusedFfnKernel live on your CPU."
                })
                .small()
                .color(pal.text_muted),
            );
        }
    });

    ui.add_space(10.0);

    // 2. Native -O3 -march=native Bare-Metal Compile & Run Card
    pal.card_frame().show(ui, |ui| {
        ui.label(
            RichText::new(if is_tr {
                "⚙️ Gerçek Bare-Metal Derleme & Çalıştırma"
            } else {
                "⚙️ Real Bare-Metal Native Compile & Run"
            })
            .strong()
            .size(14.5)
            .color(pal.text_primary),
        );
        ui.add_space(6.0);

        let can_compile = state.shape_proof.is_some() && state.error_msg.is_none();
        let compile_btn = egui::Button::new(
            RichText::new(if is_tr {
                "⚡ -O3 -march=native Bare-Metal Derle & Çalıştır"
            } else {
                "⚡ Compile & Run -O3 -march=native Bare-Metal"
            })
            .strong()
            .color(Color32::WHITE),
        )
        .fill(if can_compile {
            pal.accent_emerald
        } else {
            pal.text_muted
        });

        if ui.add_enabled(can_compile, compile_btn).clicked() {
            let _ = state.compile_and_run_native();
        }

        if !can_compile {
            ui.add_space(4.0);
            ui.label(
                RichText::new(if is_tr {
                    "Derleme için soldaki çekirdeğin Şekil Kanıtı (✓) geçmelidir."
                } else {
                    "Kernel on the left must pass Symbolic Shape Proof (✓) before compiling."
                })
                .small()
                .color(pal.accent_red),
            );
        }

        if let Some(err) = &state.bare_metal_error {
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!("clang error: {err}"))
                    .monospace()
                    .small()
                    .color(pal.accent_red),
            );
        }

        if let Some(rep) = &state.bare_metal_report {
            ui.add_space(8.0);
            egui::Frame::none()
                .fill(pal.sub_card_bg)
                .stroke(Stroke::new(1.0_f32, pal.accent_emerald))
                .rounding(8.0)
                .inner_margin(egui::Margin::same(10.0))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(if is_tr {
                            "✓ Native ELF/EXE Başarıyla Derlendi ve Çalıştırıldı"
                        } else {
                            "✓ Native ELF/EXE Compiled & Executed"
                        })
                        .strong()
                        .color(pal.accent_emerald),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!(
                            "Binary: {} bytes  |  C99: {} bytes  |  {} {} µs",
                            rep.binary_size_bytes,
                            rep.c_bytes,
                            if is_tr { "Süre:" } else { "Elapsed:" },
                            rep.elapsed_us
                        ))
                        .monospace()
                        .small()
                        .color(pal.text_primary),
                    );
                    ui.label(
                        RichText::new(format!(
                            "Checksum: {:.6}  |  {}",
                            rep.checksum,
                            rep.output_path.display()
                        ))
                        .monospace()
                        .small()
                        .color(pal.text_muted),
                    );
                });
        }
    });
}

fn draw_metric_bar(
    ui: &mut egui::Ui,
    pal: AiPalette,
    label: &str,
    ratio: f32,
    value_text: String,
    fill_color: Color32,
) {
    let clamped = ratio.clamp(0.02, 1.0);
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(165.0, 18.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.label(
                    RichText::new(label)
                        .monospace()
                        .small()
                        .color(pal.text_primary),
                );
            },
        );

        let avail = (ui.available_width() - 4.0).max(80.0);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(avail, 18.0), egui::Sense::hover());
        let painter = ui.painter();
        painter.rect_filled(rect, 4.0, pal.track_bg);

        let fill_rect =
            egui::Rect::from_min_size(rect.min, egui::vec2(rect.width() * clamped, rect.height()));
        painter.rect_filled(fill_rect, 4.0, fill_color.linear_multiply(0.85));

        painter.text(
            egui::pos2(rect.left() + 6.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            value_text,
            egui::FontId::monospace(11.0),
            if clamped > 0.45 {
                Color32::WHITE
            } else {
                pal.text_primary
            },
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_state_verifies_shapes_and_token_savings() {
        let state = AiBareMetalState::new();
        assert!(state.parsed_kernel.is_some());
        let proof = state
            .shape_proof
            .as_ref()
            .expect("default AHSARE_FFN_V2 should pass shape proof");
        assert!(proof.verified);
        assert!(state.error_msg.is_none());
        assert!(
            state.token_report.savings_percent >= 75.0,
            "expected >= 75% token savings, got {:.2}%",
            state.token_report.savings_percent
        );
        assert!(!state.c99_preview.is_empty());
    }

    #[test]
    fn shape_mismatch_is_caught_for_bad_w2_dims_and_sp24_passes() {
        let mut state = AiBareMetalState::new();
        state.apply_source(PRESET_BAD_SHAPE_TEST);
        assert!(state.parsed_kernel.is_some());
        assert!(state.shape_proof.is_none());
        let err = state
            .error_msg
            .as_deref()
            .expect("bad [D,D] shape must populate error_msg");
        assert!(err.contains("shape mismatch"), "unexpected err: {err}");
        assert!(err.contains("[D,D]"), "unexpected err: {err}");

        state.apply_source(PRESET_SPARSE_2_4);
        assert!(state.error_msg.is_none());
        assert!(state.shape_proof.as_ref().is_some_and(|p| p.verified));
    }

    #[test]
    fn live_benchmark_measures_all_five_engines_and_16x_ram() {
        let mut state = AiBareMetalState::new();
        let metrics = state
            .run_live_benchmark()
            .expect("live benchmark should succeed")
            .clone();
        assert_eq!(metrics.batch, BENCH_BATCH);
        assert_eq!(metrics.dim, BENCH_DIM);
        assert_eq!(metrics.hidden, BENCH_HIDDEN);
        assert!(
            metrics.bitmat_ram_ratio > 15.9 && metrics.bitmat_ram_ratio < 16.1,
            "expected ~16x RAM reduction, got {:.3}",
            metrics.bitmat_ram_ratio
        );
        assert!(metrics.sparse_sparsity >= 0.5);
        assert!(metrics.checksum.is_finite());
        assert_eq!(metrics.entries().len(), 5);
    }

    #[test]
    fn bare_metal_compile_and_run_succeeds_and_blocks_invalid_shapes() {
        let mut state = AiBareMetalState::new();
        state.apply_source(PRESET_BAD_SHAPE_TEST);
        assert!(state.compile_and_run_native().is_err());

        state.apply_source(PRESET_FUSED_TERNARY_FFN);
        let report = state
            .compile_and_run_native()
            .expect("native clang -O3 -march=native compile & run should succeed")
            .clone();
        assert!(report.binary_size_bytes > 0);
        assert!(report.c_bytes > 0);
        assert!(report.checksum.is_finite());
        assert!(report.elapsed_us < 2_000_000);
        assert!(report.output_path.exists());
    }
}
