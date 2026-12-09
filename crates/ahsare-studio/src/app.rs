//! GPU-accelerated (`eframe` + `wgpu`) desktop UI for Ahsare Studio.

use crate::canvas;
use crate::engine::{LiveAstOp, StudioEngine, ViewMode, LIVE_KERNEL_SLOT};
use ahsare_ast::CapabilityMask;
use ahsare_codegen::OptimizeProfile;
use ahsare_projection::Lang;
use eframe::egui::{self, Color32, RichText};
use std::path::Path;

/// Top-level `eframe::App` wrapping [`StudioEngine`] and interactive UI buffers.
pub struct AhsareStudioApp {
    engine: StudioEngine,
    auto_tick: bool,
    rename_fn_buf: String,
    rename_p0_buf: String,
    rename_p1_buf: String,
    rewind_tick_slider: u64,
    ahsr_path_buf: String,
}

impl AhsareStudioApp {
    /// Creates a new [`AhsareStudioApp`], configures dark cybernetic visuals, and initializes the engine.
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = Color32::from_rgb(13, 17, 26);
        visuals.window_fill = Color32::from_rgb(16, 21, 32);
        visuals.extreme_bg_color = Color32::from_rgb(9, 12, 19);
        visuals.widgets.inactive.bg_fill = Color32::from_rgb(24, 32, 46);
        visuals.widgets.hovered.bg_fill = Color32::from_rgb(34, 48, 70);
        visuals.selection.bg_fill = Color32::from_rgb(0, 140, 185);
        cc.egui_ctx.set_visuals(visuals);

        let engine = StudioEngine::new().expect("failed to initialize StudioEngine");
        let rename_fn_buf = engine.live_fn.name.clone();
        let rename_p0_buf = engine.live_fn.params[0].name.clone();
        let rename_p1_buf = engine.live_fn.params[1].name.clone();
        let rewind_tick_slider = engine.tick;

        Self {
            engine,
            auto_tick: false,
            rename_fn_buf,
            rename_p0_buf,
            rename_p1_buf,
            rewind_tick_slider,
            ahsr_path_buf: "./workspace.ahsr".to_string(),
        }
    }

    fn tr(&self) -> bool {
        self.engine.lang == Lang::Tr
    }

    fn sync_rename_buffers_from_engine(&mut self) {
        self.rename_fn_buf = self.engine.live_fn.name.clone();
        if let Some(p0) = self.engine.live_fn.params.first() {
            self.rename_p0_buf = p0.name.clone();
        }
        if let Some(p1) = self.engine.live_fn.params.get(1) {
            self.rename_p1_buf = p1.name.clone();
        }
    }

    fn render_top_panel(&mut self, ctx: &egui::Context) {
        let is_tr = self.tr();
        egui::TopBottomPanel::top("top_panel").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("AHSARE STUDIO • 120 FPS wgpu")
                        .strong()
                        .size(16.0)
                        .color(Color32::from_rgb(0, 232, 255)),
                );
                ui.separator();

                // Language toggle
                if ui
                    .selectable_label(self.engine.lang == Lang::Tr, "TR")
                    .clicked()
                {
                    self.engine.lang = Lang::Tr;
                }
                if ui
                    .selectable_label(self.engine.lang == Lang::En, "EN")
                    .clicked()
                {
                    self.engine.lang = Lang::En;
                }
                ui.separator();

                // 4 Projection Mode tabs
                let tabs = [
                    (
                        ViewMode::CleanCode,
                        if is_tr { "Temiz Kod" } else { "Clean Code" },
                    ),
                    (
                        ViewMode::NodeGraph,
                        if is_tr { "Düğüm Grafı" } else { "Node Graph" },
                    ),
                    (
                        ViewMode::SemanticDiff,
                        if is_tr { "Semantik Diff" } else { "Semantic Diff" },
                    ),
                    (
                        ViewMode::UniversalTargets,
                        if is_tr {
                            "Evrensel Çıktı"
                        } else {
                            "Universal Targets"
                        },
                    ),
                ];
                for (mode, label) in tabs {
                    if ui
                        .selectable_label(self.engine.view_mode == mode, label)
                        .clicked()
                    {
                        self.engine.view_mode = mode;
                    }
                }
                ui.separator();

                // .ahsr Save / Load
                ui.add(
                    egui::TextEdit::singleline(&mut self.ahsr_path_buf)
                        .desired_width(140.0)
                        .hint_text("./workspace.ahsr"),
                );
                if ui
                    .button(if is_tr { "Kaydet (.ahsr)" } else { "Save (.ahsr)" })
                    .clicked()
                {
                    let path = Path::new(&self.ahsr_path_buf);
                    if let Err(err) = self.engine.save_ahsr_file(path) {
                        self.engine.status_banner = err;
                    } else {
                        self.engine.status_banner =
                            format!("Saved .ahsr -> {}", self.ahsr_path_buf);
                    }
                }
                if ui
                    .button(if is_tr { "Yükle (.ahsr)" } else { "Load (.ahsr)" })
                    .clicked()
                {
                    let path = Path::new(&self.ahsr_path_buf);
                    match self.engine.load_ahsr_file(path) {
                        Ok(()) => {
                            self.sync_rename_buffers_from_engine();
                            self.rewind_tick_slider = self.engine.tick;
                        }
                        Err(err) => self.engine.status_banner = err,
                    }
                }
            });

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!("JIT: {:.2} ms", self.engine.last_compile_ms))
                        .monospace()
                        .strong()
                        .color(Color32::from_rgb(110, 245, 175)),
                );
                ui.separator();

                let type_color = if self.engine.type_status.contains("REJECTED")
                    || self.engine.type_status.contains("ERR")
                {
                    Color32::from_rgb(255, 115, 115)
                } else {
                    Color32::from_rgb(130, 225, 255)
                };
                ui.label(RichText::new(&self.engine.type_status).monospace().color(type_color));
                ui.separator();

                let contract_color = if self.engine.contract_status.contains("Proven") {
                    Color32::from_rgb(130, 245, 175)
                } else {
                    Color32::from_rgb(255, 195, 100)
                };
                ui.label(
                    RichText::new(&self.engine.contract_status)
                        .monospace()
                        .color(contract_color),
                );
                ui.separator();

                let wcet_color = if self.engine.wcet_status.contains("ERR") {
                    Color32::from_rgb(255, 120, 120)
                } else {
                    Color32::from_rgb(180, 220, 255)
                };
                ui.label(RichText::new(&self.engine.wcet_status).monospace().color(wcet_color));
                ui.separator();

                ui.label(
                    RichText::new(&self.engine.revocation_status)
                        .monospace()
                        .color(Color32::from_rgb(175, 200, 225)),
                );
            });
            ui.add_space(3.0);
        });
    }

    fn render_left_panel(&mut self, ctx: &egui::Context) {
        let is_tr = self.tr();
        egui::SidePanel::left("ast_editor_panel")
            .resizable(true)
            .default_width(600.0)
            .min_width(420.0)
            .show(ctx, |ui| {
                ui.add_space(4.0);
                ui.heading(if is_tr {
                    "Projeksiyonlu İkili AST Editörü"
                } else {
                    "Projectional Binary AST Editor"
                });
                ui.label(
                    RichText::new(if is_tr {
                        "sıfır düz metin dosyası — doğrudan BLAKE3 içerik-adresli ikili AST mutasyonu"
                    } else {
                        "zero plain-text files — direct BLAKE3 content-addressed binary AST mutation"
                    })
                    .small()
                    .color(Color32::from_rgb(150, 175, 200)),
                );
                ui.separator();

                // Structural AST Operation Selector
                ui.horizontal_wrapped(|ui| {
                    ui.label(if is_tr { "İkili AST İşlemi:" } else { "Binary AST Op:" });
                    for op in LiveAstOp::ALL {
                        let selected = self.engine.current_op == op;
                        if ui.selectable_label(selected, op.label()).clicked() {
                            if let Err(err) = self.engine.set_ast_operation(op) {
                                self.engine.status_banner = err;
                            } else {
                                self.rewind_tick_slider = self.engine.tick;
                            }
                        }
                    }
                });

                ui.add_space(4.0);

                // Alpha-equivalent Rename Controls + BLAKE3 NodeHash
                ui.group(|ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(if is_tr { "İşlev:" } else { "Fn:" });
                        ui.add(egui::TextEdit::singleline(&mut self.rename_fn_buf).desired_width(120.0));
                        ui.label("p0:");
                        ui.add(egui::TextEdit::singleline(&mut self.rename_p0_buf).desired_width(55.0));
                        ui.label("p1:");
                        ui.add(egui::TextEdit::singleline(&mut self.rename_p1_buf).desired_width(55.0));
                        if ui
                            .button(if is_tr {
                                "Sembolü Yeniden Adlandır"
                            } else {
                                "Rename Symbol"
                            })
                            .clicked()
                        {
                            self.engine.rename_symbol_live(
                                self.rename_fn_buf.clone(),
                                self.rename_p0_buf.clone(),
                                self.rename_p1_buf.clone(),
                            );
                        }
                    });
                    let hash_hex = self.engine.live_fn.semantic_hash().to_hex();
                    ui.label(
                        RichText::new(format!("BLAKE3 NodeHash (Değişmez / Invariant): {hash_hex}"))
                            .monospace()
                            .small()
                            .color(Color32::from_rgb(0, 225, 255)),
                    );
                });

                ui.add_space(4.0);

                // Capabilities + secret<T> IFC + OptimizeProfile
                ui.horizontal_wrapped(|ui| {
                    ui.label(if is_tr { "Yetkiler:" } else { "Caps:" });
                    let pure_active = self.engine.extra_cap.is_pure();
                    if ui.selectable_label(pure_active, "PURE").clicked() {
                        let _ = self.engine.toggle_capability(CapabilityMask::PURE);
                    }
                    for (cap, name) in [
                        (CapabilityMask::NET, "NET"),
                        (CapabilityMask::DB, "DB"),
                        (CapabilityMask::QUANTUM, "QUANTUM"),
                    ] {
                        let active = self.engine.extra_cap.contains(cap);
                        if ui.selectable_label(active, name).clicked() {
                            let _ = self.engine.toggle_capability(cap);
                        }
                    }

                    ui.separator();
                    if ui
                        .checkbox(
                            &mut self.engine.secret_leak_test,
                            if is_tr {
                                "secret<T> IFC Sızıntı Testi"
                            } else {
                                "secret<T> IFC Leak Test"
                            },
                        )
                        .changed()
                    {
                        let _ = self.engine.rebuild_and_hot_patch();
                    }
                });

                ui.horizontal_wrapped(|ui| {
                    ui.label(if is_tr { "Profil:" } else { "Profile:" });
                    for (prof, label) in [
                        (OptimizeProfile::Energy, "Energy"),
                        (OptimizeProfile::Latency, "Latency"),
                        (OptimizeProfile::RealtimeWcet, "RealtimeWcet"),
                    ] {
                        if ui
                            .selectable_label(self.engine.opt_profile == prof, label)
                            .clicked()
                        {
                            self.engine.opt_profile = prof;
                        }
                    }
                });

                ui.separator();

                // Active Projection Output
                egui::ScrollArea::vertical()
                    .id_salt("projection_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.engine.view_mode {
                        ViewMode::CleanCode => {
                            let code = self.engine.projected_clean_code();
                            ui.label(
                                RichText::new(if is_tr {
                                    "Temiz Kod Projeksiyonu:"
                                } else {
                                    "Clean Code Projection:"
                                })
                                .strong(),
                            );
                            ui.add(
                                egui::TextEdit::multiline(&mut code.clone())
                                    .font(egui::TextStyle::Monospace)
                                    .desired_width(f32::INFINITY)
                                    .interactive(false),
                            );
                        }
                        ViewMode::NodeGraph => {
                            let mermaid = self.engine.projected_mermaid_graph();
                            ui.label(
                                RichText::new(if is_tr {
                                    "Yapısal AST Düğüm Grafı (Mermaid flowchart TD):"
                                } else {
                                    "Structural AST Node Graph (Mermaid flowchart TD):"
                                })
                                .strong(),
                            );
                            ui.add(
                                egui::TextEdit::multiline(&mut mermaid.clone())
                                    .font(egui::TextStyle::Monospace)
                                    .desired_width(f32::INFINITY)
                                    .interactive(false),
                            );
                        }
                        ViewMode::SemanticDiff => {
                            let diff = self.engine.current_semantic_diff();
                            let base_hex = self.engine.baseline_fn.semantic_hash().to_hex();
                            let curr_hex = self.engine.live_fn.semantic_hash().to_hex();
                            let text = format!(
                                "SemanticDiff: {diff}\n\nBaseline BLAKE3: {base_hex}\nCurrent  BLAKE3: {curr_hex}\n\nBaseline Name: {}\nCurrent  Name: {}",
                                self.engine.baseline_fn.name, self.engine.live_fn.name
                            );
                            ui.label(
                                RichText::new(if is_tr {
                                    "Alfa-Eşdeğer Semantik Fark:"
                                } else {
                                    "Alpha-Equivalent Semantic Diff:"
                                })
                                .strong(),
                            );
                            ui.add(
                                egui::TextEdit::multiline(&mut text.clone())
                                    .font(egui::TextStyle::Monospace)
                                    .desired_width(f32::INFINITY)
                                    .interactive(false),
                            );
                        }
                        ViewMode::UniversalTargets => {
                            let targets = self.engine.universal_targets_report();
                            ui.label(
                                RichText::new(format!(
                                    "Energy ({:?}): alu_ops={}, mem_ops={}, estimated={:.2} pJ",
                                    self.engine.opt_profile,
                                    targets.energy.alu_ops,
                                    targets.energy.mem_ops,
                                    targets.energy.estimated_pj
                                ))
                                .monospace()
                                .color(Color32::from_rgb(130, 245, 175)),
                            );
                            ui.add_space(4.0);
                            ui.label(RichText::new("C89 / POSIX:").strong());
                            ui.add(
                                egui::TextEdit::multiline(&mut targets.c89.clone())
                                    .font(egui::TextStyle::Monospace)
                                    .desired_width(f32::INFINITY)
                                    .interactive(false),
                            );
                            ui.add_space(4.0);
                            ui.label(RichText::new("WebAssembly Text (WAT):").strong());
                            ui.add(
                                egui::TextEdit::multiline(&mut targets.wat.clone())
                                    .font(egui::TextStyle::Monospace)
                                    .desired_width(f32::INFINITY)
                                    .interactive(false),
                            );
                            ui.add_space(4.0);
                            ui.label(RichText::new("OpenQASM 3.0 (Bell Circuit):").strong());
                            ui.add(
                                egui::TextEdit::multiline(&mut targets.qasm.clone())
                                    .font(egui::TextStyle::Monospace)
                                    .desired_width(f32::INFINITY)
                                    .interactive(false),
                            );
                        }
                    });
            });
    }

    fn render_right_panel(&mut self, ctx: &egui::Context) {
        let is_tr = self.tr();
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("live_canvas_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.heading("Stateful Live-Canvas");
                    ui.label(
                        RichText::new(if is_tr {
                            "Hot-patch sırasında bellek ve yürütme durumu korunur (sıfırlanmaz)"
                        } else {
                            "Execution state & history are preserved across live JIT hot-patches"
                        })
                        .small()
                        .color(Color32::from_rgb(150, 210, 230)),
                    );
                    ui.separator();

                    // Live input sliders & execution triggers
                    ui.horizontal_wrapped(|ui| {
                        let p0_name = self
                            .engine
                            .live_fn
                            .params
                            .first()
                            .map(|p| p.name.as_str())
                            .unwrap_or("a");
                        let p1_name = self
                            .engine
                            .live_fn
                            .params
                            .get(1)
                            .map(|p| p.name.as_str())
                            .unwrap_or("b");

                        ui.label(format!("{p0_name}:"));
                        ui.add(egui::Slider::new(&mut self.engine.live_state.input_a, -100..=100));
                        ui.label(format!("{p1_name}:"));
                        ui.add(egui::Slider::new(&mut self.engine.live_state.input_b, -100..=100));
                    });

                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .button(if is_tr {
                                "Canlı Adım Çalıştır"
                            } else {
                                "Run Live Step"
                            })
                            .clicked()
                        {
                            self.engine.execute_live_step();
                            self.rewind_tick_slider = self.engine.tick;
                        }
                        ui.checkbox(&mut self.auto_tick, "Auto-Tick (120 FPS)");

                        ui.separator();
                        ui.label(
                            RichText::new(format!(
                                "{} {}  |  {} {}",
                                if is_tr { "Çıktı:" } else { "Output:" },
                                self.engine.live_state.last_output,
                                if is_tr {
                                    "Korunan Çalıştırma:"
                                } else {
                                    "Preserved Execs:"
                                },
                                self.engine.live_state.preserved_executions
                            ))
                            .monospace()
                            .strong()
                            .color(Color32::from_rgb(0, 238, 255)),
                        );
                    });

                    ui.add_space(6.0);

                    // Painter waveform canvas
                    canvas::draw_live_waveform(
                        ui,
                        &self.engine.live_state.history,
                        self.engine.live_state.last_output,
                        self.engine.live_state.preserved_executions,
                        self.engine.live_state.quarantined
                            || self.engine.immune.is_quarantined(LIVE_KERNEL_SLOT),
                        self.engine.lang,
                    );

                    ui.add_space(8.0);

                    // Time-Travel Scrubber
                    ui.group(|ui| {
                        ui.label(
                            RichText::new(if is_tr {
                                "Time-Travel Zaman Çizelgesi"
                            } else {
                                "Time-Travel Scrubber"
                            })
                            .strong(),
                        );
                        let entries = self.engine.time_travel.entries();
                        let min_tick = entries.first().map(|e| e.tick).unwrap_or(0);
                        let max_tick = entries.last().map(|e| e.tick).unwrap_or(0);
                        let entry_count = entries.len();
                        self.rewind_tick_slider =
                            self.rewind_tick_slider.clamp(min_tick, max_tick.max(min_tick));

                        ui.horizontal_wrapped(|ui| {
                            ui.add(
                                egui::Slider::new(
                                    &mut self.rewind_tick_slider,
                                    min_tick..=max_tick.max(min_tick),
                                )
                                .text("tick"),
                            );
                            if ui
                                .button(if is_tr {
                                    "Bu Noktadan Dallan"
                                } else {
                                    "Branch from Here"
                                })
                                .clicked()
                            {
                                let target = self.rewind_tick_slider;
                                if let Err(err) = self.engine.rewind_to_tick(target) {
                                    self.engine.status_banner = err;
                                }
                            }
                            ui.label(
                                RichText::new(format!("({entry_count} snapshots)"))
                                    .small()
                                    .monospace(),
                            );
                        });
                    });

                    ui.add_space(6.0);

                    // Self-Healing Immunity Supervisor
                    ui.group(|ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(if is_tr {
                                    "Self-Healing Bağışıklık"
                                } else {
                                    "Self-Healing Immunity"
                                })
                                .strong(),
                            );
                            if ui
                                .button(if is_tr {
                                    "Anomali Simüle Et & Otonom Onar"
                                } else {
                                    "Simulate Anomaly & Auto-Heal"
                                })
                                .clicked()
                            {
                                if let Err(err) = self.engine.simulate_anomaly_and_heal() {
                                    self.engine.status_banner = err;
                                } else {
                                    self.rewind_tick_slider = self.engine.tick;
                                }
                            }
                        });

                        let history = self.engine.immune.history();
                        if history.is_empty() {
                            ui.label(
                                RichText::new(if is_tr {
                                    "Henüz bağışıklık müdahalesi yok — sistem sağlıklı"
                                } else {
                                    "No immune interventions yet — kernel healthy"
                                })
                                .small()
                                .color(Color32::from_rgb(130, 225, 175)),
                            );
                        } else {
                            let start = history.len().saturating_sub(4);
                            for ev in &history[start..] {
                                ui.label(
                                    RichText::new(format!(
                                        "[t={}] {} | fault={:?} | {}",
                                        ev.tick, ev.actor_id, ev.fault, ev.action
                                    ))
                                    .monospace()
                                    .small()
                                    .color(Color32::from_rgb(200, 225, 245)),
                                );
                            }
                        }
                    });

                    ui.add_space(6.0);

                    // Quantum Bell State & Energy Telemetry Bar
                    ui.group(|ui| {
                        let probs = self.engine.quantum.probabilities();
                        let energy = ahsare_codegen::estimate_energy(
                            &self.engine.live_fn,
                            self.engine.opt_profile,
                        );
                        ui.label(
                            RichText::new(if is_tr {
                                "Kuantum Bell Durumu & Enerji Telemetrisi"
                            } else {
                                "Quantum Bell State & Energy Telemetry"
                            })
                            .strong(),
                        );
                        ui.label(
                            RichText::new(format!(
                                "|00>: {:.3}   |01>: {:.3}   |10>: {:.3}   |11>: {:.3}   |   Energy: {:.2} pJ (ALU={}, MEM={})",
                                probs.first().copied().unwrap_or(0.0),
                                probs.get(1).copied().unwrap_or(0.0),
                                probs.get(2).copied().unwrap_or(0.0),
                                probs.get(3).copied().unwrap_or(0.0),
                                energy.estimated_pj,
                                energy.alu_ops,
                                energy.mem_ops
                            ))
                            .monospace()
                            .color(Color32::from_rgb(175, 235, 255)),
                        );
                        ui.label(
                            RichText::new(&self.engine.status_banner)
                                .small()
                                .monospace()
                                .color(Color32::from_rgb(150, 180, 205)),
                        );
                    });
                });
        });
    }
}

impl eframe::App for AhsareStudioApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.auto_tick {
            self.engine.execute_live_step();
            self.rewind_tick_slider = self.engine.tick;
            ctx.request_repaint();
        }

        self.render_top_panel(ctx);
        self.render_left_panel(ctx);
        self.render_right_panel(ctx);
    }
}
