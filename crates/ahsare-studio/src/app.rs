//! GPU-accelerated (`eframe` + `wgpu`) desktop UI for Ahsare Studio.

use crate::ai_studio;
use crate::canvas;
use crate::engine::{
    DesignerBlock, ExportTarget, FreeformTemplate, LiveAstOp, StudioEngine, StudioScenario,
    ViewMode, LIVE_KERNEL_SLOT,
};
use crate::living_world;
use ahsare_ast::CapabilityMask;
use ahsare_codegen::OptimizeProfile;
use ahsare_lang::UiNode;
use ahsare_llvm::{CrossTarget, LlvmOptLevel};
use ahsare_mesh::HttpMethod;
use ahsare_polyglot::PolyglotSandbox;
use ahsare_projection::Lang;
use ahsare_smt::ProofOutcome;
use eframe::egui::{self, Color32, RichText, Stroke};
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

#[derive(Copy, Clone)]
struct ThemePalette {
    panel_bg: Color32,
    card_bg: Color32,
    card_border: Color32,
    sub_card_bg: Color32,
    text_primary: Color32,
    text_muted: Color32,
    accent_blue: Color32,
    accent_emerald: Color32,
    accent_red: Color32,
    accent_amber: Color32,
    guide_bg: Color32,
    guide_border: Color32,
}

impl ThemePalette {
    fn from_dark(dark_mode: bool) -> Self {
        if dark_mode {
            Self {
                panel_bg: Color32::from_rgb(13, 17, 26),
                card_bg: Color32::from_rgb(20, 27, 40),
                card_border: Color32::from_rgb(42, 56, 80),
                sub_card_bg: Color32::from_rgb(15, 21, 32),
                text_primary: Color32::from_rgb(241, 245, 249),
                text_muted: Color32::from_rgb(148, 163, 184),
                accent_blue: Color32::from_rgb(56, 189, 248),
                accent_emerald: Color32::from_rgb(52, 211, 153),
                accent_red: Color32::from_rgb(248, 113, 113),
                accent_amber: Color32::from_rgb(251, 191, 36),
                guide_bg: Color32::from_rgb(22, 34, 54),
                guide_border: Color32::from_rgb(56, 189, 248),
            }
        } else {
            Self {
                panel_bg: Color32::from_rgb(248, 250, 252),
                card_bg: Color32::WHITE,
                card_border: Color32::from_rgb(203, 213, 225),
                sub_card_bg: Color32::from_rgb(241, 245, 249),
                text_primary: Color32::from_rgb(15, 23, 42),
                text_muted: Color32::from_rgb(71, 85, 105),
                accent_blue: Color32::from_rgb(37, 99, 235),
                accent_emerald: Color32::from_rgb(5, 150, 105),
                accent_red: Color32::from_rgb(220, 38, 38),
                accent_amber: Color32::from_rgb(217, 119, 6),
                guide_bg: Color32::from_rgb(239, 246, 255),
                guide_border: Color32::from_rgb(147, 197, 253),
            }
        }
    }

    fn card_frame(&self) -> egui::Frame {
        egui::Frame::none()
            .fill(self.card_bg)
            .stroke(Stroke::new(1.0_f32, self.card_border))
            .rounding(8.0)
            .inner_margin(egui::Margin::same(12.0))
    }

    fn sub_card_frame(&self) -> egui::Frame {
        egui::Frame::none()
            .fill(self.sub_card_bg)
            .stroke(Stroke::new(1.0_f32, self.card_border))
            .rounding(8.0)
            .inner_margin(egui::Margin::same(10.0))
    }

    fn guide_frame(&self) -> egui::Frame {
        egui::Frame::none()
            .fill(self.guide_bg)
            .stroke(Stroke::new(1.0_f32, self.guide_border))
            .rounding(8.0)
            .inner_margin(egui::Margin::same(12.0))
    }
}

/// Top-level workspace mode selectable from the minimal Studio top bar.
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Default)]
pub enum StudioViewMode {
    /// Default startup view: AI-First Bare-Metal Matrix IDE (`ahsare-ai-dsl` + `ahsare-matrix`).
    #[default]
    AiBareMetal,
    /// Interactive 2D Living-World canvas with draggable cards & X-Ray PBE.
    LivingWorld,
    /// Clean 2-pane bilingual Code Editor -> Live App workspace.
    CodeEditor,
    /// Deep-tech 6-tab engineering labs (JIT, CEGIS/Tensor, Sandbox, Quantum/Mesh, Designer/SMT/LLVM).
    AdvancedLabs,
}

/// Top-level `eframe::App` wrapping [`StudioEngine`] and guided scenario views.
pub struct AhsareStudioApp {
    engine: StudioEngine,
    /// Active top-level Studio view mode (defaults to [`StudioViewMode::AiBareMetal`]).
    pub view_mode: StudioViewMode,
    /// Whether the optional slide-in `🦴 Kod Röntgeni` AST & BLAKE3 drawer is open.
    pub show_xray_drawer: bool,
    dark_mode: bool,
    auto_tick: bool,
    rename_fn_buf: String,
    rename_p0_buf: String,
    rename_p1_buf: String,
    rewind_tick_slider: u64,
    ahsr_path_buf: String,
}

impl AhsareStudioApp {
    /// Creates a new [`AhsareStudioApp`], applies the default Aydınlık (Light) theme,
    /// and initializes [`StudioEngine`].
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let dark_mode = false;
        apply_theme(&cc.egui_ctx, dark_mode);

        let engine = StudioEngine::new().expect("failed to initialize StudioEngine");
        let rename_fn_buf = engine.live_fn.name.clone();
        let rename_p0_buf = engine.live_fn.params[0].name.clone();
        let rename_p1_buf = engine.live_fn.params[1].name.clone();
        let rewind_tick_slider = engine.tick;

        Self {
            engine,
            view_mode: StudioViewMode::AiBareMetal,
            show_xray_drawer: false,
            dark_mode,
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

    fn palette(&self) -> ThemePalette {
        ThemePalette::from_dark(self.dark_mode)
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

    fn render_top_bar(&mut self, ctx: &egui::Context, pal: ThemePalette) {
        let is_tr = self.tr();
        egui::TopBottomPanel::top("top_bar")
            .frame(
                egui::Frame::none()
                    .fill(pal.card_bg)
                    .stroke(Stroke::new(1.0_f32, pal.card_border))
                    .inner_margin(egui::Margin::symmetric(16.0, 10.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("☕ Ahsare Studio")
                            .strong()
                            .size(18.0)
                            .color(pal.accent_blue),
                    );
                    ui.separator();

                    for (mode, label_tr, label_en) in [
                        (StudioViewMode::AiBareMetal, "⚡ AI Bare-Metal", "⚡ AI Bare-Metal"),
                        (StudioViewMode::LivingWorld, "✨ Canlı Dünya", "✨ Living World"),
                        (StudioViewMode::CodeEditor, "✍️ Kod Editörü", "✍️ Code Editor"),
                        (StudioViewMode::AdvancedLabs, "🔧 Gelişmiş Lab", "🔧 Advanced Labs"),
                    ] {
                        let active = self.view_mode == mode;
                        let label = if is_tr { label_tr } else { label_en };
                        let btn = if active {
                            egui::Button::new(RichText::new(label).strong().color(Color32::WHITE))
                                .fill(pal.accent_blue)
                        } else {
                            egui::Button::new(RichText::new(label).color(pal.text_primary))
                        };
                        if ui.add(btn).clicked() {
                            self.view_mode = mode;
                            if mode == StudioViewMode::CodeEditor {
                                self.engine.active_scenario = StudioScenario::FreeformLiveIde;
                            }
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let theme_label = if self.dark_mode {
                            if is_tr { "☀️ Aydınlık" } else { "☀️ Light" }
                        } else if is_tr {
                            "🌙 Karanlık"
                        } else {
                            "🌙 Dark"
                        };
                        if ui.button(theme_label).clicked() {
                            self.dark_mode = !self.dark_mode;
                            apply_theme(ctx, self.dark_mode);
                        }

                        let lang_label = if is_tr {
                            "🇹🇷 TR / 🇬🇧 EN"
                        } else {
                            "🇬🇧 EN / 🇹🇷 TR"
                        };
                        if ui.button(lang_label).clicked() {
                            let next = if is_tr { Lang::En } else { Lang::Tr };
                            self.engine.set_language(next);
                        }

                        if self.view_mode == StudioViewMode::LivingWorld {
                            let xray_label = if is_tr {
                                "🦴 Kod Röntgeni"
                            } else {
                                "🦴 Code X-Ray"
                            };
                            let xray_btn = if self.show_xray_drawer {
                                egui::Button::new(
                                    RichText::new(xray_label).strong().color(Color32::WHITE),
                                )
                                .fill(pal.accent_blue)
                            } else {
                                egui::Button::new(xray_label)
                            };
                            if ui.add(xray_btn).clicked() {
                                self.show_xray_drawer = !self.show_xray_drawer;
                            }
                        }
                    });
                });

                if self.view_mode == StudioViewMode::AdvancedLabs {
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!("JIT {:.2} ms", self.engine.last_compile_ms))
                                .monospace()
                                .size(11.5)
                                .color(pal.accent_emerald),
                        );
                        ui.separator();

                        for scenario in StudioScenario::ALL {
                            let label = scenario.tab_label(self.engine.lang);
                            let active = self.engine.active_scenario == scenario;
                            let text = if active {
                                RichText::new(label).strong().color(pal.accent_blue)
                            } else {
                                RichText::new(label).color(pal.text_primary)
                            };
                            if ui.selectable_label(active, text).clicked() {
                                self.engine.active_scenario = scenario;
                            }
                        }
                    });
                }
            });
    }

    fn render_guide_banner(&self, ui: &mut egui::Ui, pal: ThemePalette) {
        let (title, body) = scenario_guide(self.engine.active_scenario, self.engine.lang);
        pal.guide_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).strong().size(14.5).color(pal.accent_blue));
            ui.add_space(2.0);
            ui.label(RichText::new(body).size(13.0).color(pal.text_primary));
        });
    }

    fn render_scenario_freeform(&mut self, ui: &mut egui::Ui, pal: ThemePalette) {
        let is_tr = self.tr();
        ui.columns(2, |columns| {
            // Left Pane: Spacious Code Editor + Live Status Pill / Error Banner
            pal.card_frame().show(&mut columns[0], |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(if is_tr {
                            "✍️ Ahsare Kodu"
                        } else {
                            "✍️ Ahsare Code"
                        })
                        .strong()
                        .size(16.0)
                        .color(pal.text_primary),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let reset_lbl = if is_tr { "🔄 Sıfırla" } else { "🔄 Reset" };
                        if ui.small_button(reset_lbl).clicked() {
                            self.engine.reload_freeform_template();
                        }
                    });
                });

                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    for tpl in FreeformTemplate::ALL {
                        let active = self.engine.freeform.active_template == tpl;
                        let label = tpl.label(self.engine.lang);
                        let btn = if active {
                            egui::Button::new(
                                RichText::new(label).strong().color(Color32::WHITE),
                            )
                            .fill(pal.accent_blue)
                        } else {
                            egui::Button::new(label)
                        };
                        if ui.add(btn).clicked() {
                            self.engine.load_freeform_template(tpl);
                        }
                    }
                });

                ui.add_space(8.0);
                let mut source_buf = self.engine.freeform.source.clone();
                let resp = ui.add(
                    egui::TextEdit::multiline(&mut source_buf)
                        .font(egui::FontId::monospace(15.0))
                        .code_editor()
                        .desired_rows(18)
                        .desired_width(f32::INFINITY),
                );
                if resp.changed() {
                    self.engine.apply_freeform_source(&source_buf);
                }

                ui.add_space(10.0);
                if let Some(err) = &self.engine.freeform.last_error {
                    egui::Frame::none()
                        .fill(pal.sub_card_bg)
                        .stroke(Stroke::new(1.5_f32, pal.accent_red))
                        .rounding(8.0)
                        .inner_margin(egui::Margin::same(10.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new(if is_tr {
                                    "⚠ Kod Hatası (Önceki canlı uygulama korunuyor):"
                                } else {
                                    "⚠ Code Error (Previous live app preserved):"
                                })
                                .strong()
                                .size(12.5)
                                .color(pal.accent_red),
                            );
                            ui.label(
                                RichText::new(err)
                                    .monospace()
                                    .size(12.5)
                                    .color(pal.accent_red),
                            );
                        });
                } else {
                    ui.horizontal(|ui| {
                        egui::Frame::none()
                            .fill(pal.sub_card_bg)
                            .stroke(Stroke::new(1.0_f32, pal.accent_emerald))
                            .rounding(14.0)
                            .inner_margin(egui::Margin::symmetric(12.0, 5.0))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(if is_tr {
                                        "✓ Canlı — Durum Korundu"
                                    } else {
                                        "✓ Live — State Preserved"
                                    })
                                    .strong()
                                    .size(12.5)
                                    .color(pal.accent_emerald),
                                );
                            });
                    });
                }
            });

            // Right Pane: Spacious Live App Card + 2 Neat Action Buttons + Collapsed Dev Tools
            pal.card_frame().show(&mut columns[1], |ui| {
                ui.label(
                    RichText::new(if is_tr {
                        "🚀 Canlı Uygulama"
                    } else {
                        "🚀 Live App"
                    })
                    .strong()
                    .size(16.0)
                    .color(pal.text_primary),
                );
                ui.add_space(8.0);

                pal.sub_card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    match self.engine.render_freeform_ui() {
                        Ok(nodes) if nodes.is_empty() => {
                            ui.label(
                                RichText::new(if is_tr {
                                    "Henüz bir `sayfa` veya `ekran` bloğu yok — soldaki koda ekleyin."
                                } else {
                                    "No `page` or `view` block yet — add one in the editor on the left."
                                })
                                .color(pal.text_muted),
                            );
                        }
                        Ok(nodes) => {
                            self.render_freeform_ui_nodes(ui, &nodes, pal);
                        }
                        Err(err) => {
                            ui.label(
                                RichText::new(format!("UI Hatası: {err}"))
                                    .monospace()
                                    .color(pal.accent_red),
                            );
                        }
                    }
                });

                ui.add_space(12.0);

                // 2 neat primary action buttons
                let running = self.engine.freeform.http_server.is_some();
                ui.horizontal_wrapped(|ui| {
                    let http_label = if running {
                        if is_tr {
                            "⏹ HTTP Sunucuyu Durdur"
                        } else {
                            "⏹ Stop HTTP Server"
                        }
                    } else if is_tr {
                        "🌐 Tarayıcıda Aç (HTTP)"
                    } else {
                        "🌐 Open in Browser (HTTP)"
                    };
                    let http_btn = egui::Button::new(
                        RichText::new(http_label).strong().color(Color32::WHITE),
                    )
                    .fill(if running {
                        pal.accent_red
                    } else {
                        pal.accent_blue
                    });
                    if ui.add(http_btn).clicked() {
                        if let Err(err) = self.engine.toggle_http_server() {
                            self.engine.freeform.last_export_status = err;
                        }
                    }

                    let web_label = if is_tr {
                        "📦 Web Uygulaması İndir (index.html)"
                    } else {
                        "📦 Download Web App (index.html)"
                    };
                    let web_btn = egui::Button::new(
                        RichText::new(web_label).strong().color(Color32::WHITE),
                    )
                    .fill(pal.accent_emerald);
                    if ui.add(web_btn).clicked() {
                        if let Err(err) =
                            self.engine.export_freeform_web_html(Path::new("./index.html"))
                        {
                            self.engine.freeform.last_export_status = err;
                        }
                    }
                });

                if let Some(url) = self.engine.freeform.http_url.clone() {
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(if is_tr { "Canlı Adres:" } else { "Live URL:" })
                                .small()
                                .color(pal.text_muted),
                        );
                        ui.hyperlink_to(
                            RichText::new(&url).monospace().strong().color(pal.accent_blue),
                            &url,
                        );
                    });
                }

                if !self.engine.freeform.last_export_status.is_empty() {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(&self.engine.freeform.last_export_status)
                            .small()
                            .color(pal.text_muted),
                    );
                }

                ui.add_space(10.0);
                let dev_title = if is_tr {
                    "Geliştirici Araçları & Ağ Günlüğü"
                } else {
                    "Developer Tools & Network Log"
                };
                egui::CollapsingHeader::new(
                    RichText::new(dev_title).size(13.0).color(pal.text_muted),
                )
                .default_open(false)
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("📦 .ahsr Kaydet").clicked() {
                            if let Err(err) = self
                                .engine
                                .export_freeform_ahsr(Path::new("./freeform_app.ahsr"))
                            {
                                self.engine.freeform.last_export_status = err;
                            }
                        }

                        if ui.button("⚡ Gerçek .wasm Derle").clicked() {
                            let _ = self
                                .engine
                                .export_wasm_binary(Path::new("./ahsare_kernel.wasm"));
                        }

                        if ui.button("🌐 HTML+Wasm Paketle").clicked() {
                            let _ = self
                                .engine
                                .export_wasm_web_app(Path::new("./ahsare_wasm_app.html"));
                        }
                    });

                    if let Some(srv) = &self.engine.freeform.http_server {
                        ui.add_space(6.0);
                        let addr = srv.local_addr();
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("⚡ GET /api/ciro").clicked() {
                                let _ = send_quick_local_http(addr, "GET", "/api/ciro");
                            }
                            if ui.button("⚡ GET /api/durum").clicked() {
                                let _ = send_quick_local_http(addr, "GET", "/api/durum");
                            }
                            if ui.button("⚡ POST /api/artir").clicked() {
                                let _ = send_quick_local_http(addr, "POST", "/api/artir");
                            }
                        });
                    }

                    ui.add_space(6.0);
                    let logs = self.engine.freeform_http_logs();
                    if logs.is_empty() {
                        ui.label(
                            RichText::new(if is_tr {
                                "Henüz HTTP isteği yok."
                            } else {
                                "No HTTP requests yet."
                            })
                            .small()
                            .color(pal.text_muted),
                        );
                    } else {
                        let start = logs.len().saturating_sub(8);
                        for entry in &logs[start..] {
                            let color = if entry.status < 400 {
                                pal.accent_emerald
                            } else {
                                pal.accent_red
                            };
                            ui.label(
                                RichText::new(format!(
                                    "{} {} -> {} ({} µs)",
                                    entry.method, entry.path, entry.status, entry.latency_us
                                ))
                                .monospace()
                                .small()
                                .color(color),
                            );
                        }
                    }
                });
            });
        });
    }

    fn render_freeform_ui_nodes(&self, ui: &mut egui::Ui, nodes: &[UiNode], pal: ThemePalette) {
        for node in nodes {
            match node {
                UiNode::Title(text) => {
                    ui.heading(RichText::new(text).strong().color(pal.text_primary));
                }
                UiNode::Text(text) => {
                    ui.label(RichText::new(text).size(13.5).color(pal.text_primary));
                }
                UiNode::Badge(text) => {
                    egui::Frame::none()
                        .fill(pal.guide_bg)
                        .stroke(Stroke::new(1.0_f32, pal.guide_border))
                        .rounding(12.0)
                        .inner_margin(egui::Margin::symmetric(10.0, 4.0))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(text)
                                    .small()
                                    .strong()
                                    .color(pal.accent_blue),
                            );
                        });
                }
                UiNode::Button { id, label } => {
                    let btn = egui::Button::new(
                        RichText::new(label).strong().color(Color32::WHITE),
                    )
                    .fill(pal.accent_blue);
                    if ui.add(btn).clicked() {
                        self.engine.dispatch_freeform_action(*id);
                    }
                }
                UiNode::Slider {
                    var_name,
                    label,
                    current,
                    min,
                    max,
                } => {
                    let mut val = *current;
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("{label}:")).strong());
                        if ui.add(egui::Slider::new(&mut val, *min..=*max)).changed() {
                            self.engine.set_freeform_var_i64(var_name, val);
                        }
                    });
                }
                UiNode::Progress { label, value, max } => {
                    let frac = if *max > 0.0 {
                        (*value / *max).clamp(0.0, 1.0) as f32
                    } else {
                        0.0
                    };
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("{label}:")).small().color(pal.text_muted));
                        ui.add(
                            egui::ProgressBar::new(frac)
                                .text(format!("{value:.0} / {max:.0}")),
                        );
                    });
                }
                UiNode::Container { kind, children } => {
                    if kind == "Card" {
                        pal.card_frame().show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            self.render_freeform_ui_nodes(ui, children, pal);
                        });
                    } else if kind == "HStack" {
                        ui.horizontal_wrapped(|ui| {
                            self.render_freeform_ui_nodes(ui, children, pal);
                        });
                    } else {
                        ui.vertical(|ui| {
                            self.render_freeform_ui_nodes(ui, children, pal);
                        });
                    }
                }
            }
        }
    }

    fn render_scenario_1(&mut self, ui: &mut egui::Ui, pal: ThemePalette) {
        let is_tr = self.tr();
        ui.columns(2, |columns| {
            // Left card: Binary AST editor & projection
            pal.card_frame().show(&mut columns[0], |ui| {
                ui.label(
                    RichText::new(if is_tr {
                        "İkili AST Editörü & Projeksiyon"
                    } else {
                        "Binary AST Editor & Projection"
                    })
                    .strong()
                    .size(16.0)
                    .color(pal.text_primary),
                );
                ui.add_space(4.0);

                ui.label(
                    RichText::new(if is_tr {
                        "1-Tıkla İşlemi Değiştir (Anında Sıcak Yama):"
                    } else {
                        "1-Click Operation Switch (Instant Hot-Patch):"
                    })
                    .strong()
                    .size(12.5)
                    .color(pal.text_muted),
                );
                ui.horizontal_wrapped(|ui| {
                    for op in LiveAstOp::ALL {
                        let selected = self.engine.current_op == op;
                        let btn = if selected {
                            egui::Button::new(
                                RichText::new(op.button_label(self.engine.lang))
                                    .strong()
                                    .color(Color32::WHITE),
                            )
                            .fill(pal.accent_blue)
                        } else {
                            egui::Button::new(op.button_label(self.engine.lang))
                        };
                        if ui.add(btn).clicked() {
                            if let Err(err) = self.engine.set_ast_operation(op) {
                                self.engine.status_banner = err;
                            } else {
                                self.rewind_tick_slider = self.engine.tick;
                            }
                        }
                    }
                });

                ui.add_space(6.0);
                pal.sub_card_frame().show(ui, |ui| {
                    ui.label(
                        RichText::new(if is_tr {
                            "İsim Değiştir (BLAKE3 Anlam Özeti Sabit Kalır!)"
                        } else {
                            "Rename Symbols (BLAKE3 Semantic Hash Stays Identical!)"
                        })
                        .strong()
                        .size(12.5),
                    );
                    ui.horizontal_wrapped(|ui| {
                        ui.label(if is_tr { "Fonksiyon:" } else { "Fn:" });
                        ui.add(
                            egui::TextEdit::singleline(&mut self.rename_fn_buf)
                                .desired_width(130.0),
                        );
                        ui.label("p0:");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.rename_p0_buf).desired_width(50.0),
                        );
                        ui.label("p1:");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.rename_p1_buf).desired_width(50.0),
                        );
                        if ui
                            .button(if is_tr {
                                "İsim Değiştir"
                            } else {
                                "Rename"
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
                        RichText::new(format!("NodeHash (BLAKE3): {hash_hex}"))
                            .monospace()
                            .size(11.5)
                            .color(pal.accent_emerald),
                    );
                });

                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(if is_tr { "Görünüm:" } else { "View:" });
                    for (mode, label) in [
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
                    ] {
                        if ui
                            .selectable_label(self.engine.view_mode == mode, label)
                            .clicked()
                        {
                            self.engine.view_mode = mode;
                        }
                    }
                });

                let mut projection_text = match self.engine.view_mode {
                    ViewMode::CleanCode => self.engine.projected_clean_code(),
                    ViewMode::NodeGraph => self.engine.projected_mermaid_graph(),
                    ViewMode::SemanticDiff => format!(
                        "SemanticDiff: {}\n\nBaşlangıç Hash: {}\nGüncel   Hash: {}",
                        self.engine.current_semantic_diff(),
                        self.engine.baseline_fn.semantic_hash().to_hex(),
                        self.engine.live_fn.semantic_hash().to_hex(),
                    ),
                };
                ui.add(
                    egui::TextEdit::multiline(&mut projection_text)
                        .font(egui::TextStyle::Monospace)
                        .desired_rows(7)
                        .desired_width(f32::INFINITY)
                        .interactive(false),
                );

                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(".ahsr:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.ahsr_path_buf)
                            .desired_width(170.0),
                    );
                    if ui
                        .button(if is_tr { "Kaydet" } else { "Save" })
                        .clicked()
                    {
                        let path = Path::new(&self.ahsr_path_buf);
                        match self.engine.save_ahsr_file(path) {
                            Ok(()) => {
                                self.engine.status_banner =
                                    format!(".ahsr kaydedildi -> {}", self.ahsr_path_buf);
                            }
                            Err(err) => self.engine.status_banner = err,
                        }
                    }
                    if ui
                        .button(if is_tr { "Yükle" } else { "Load" })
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
                        RichText::new(&self.engine.type_status)
                            .monospace()
                            .small()
                            .color(pal.accent_blue),
                    );
                    ui.separator();
                    ui.label(
                        RichText::new(&self.engine.contract_status)
                            .monospace()
                            .small()
                            .color(pal.accent_emerald),
                    );
                    ui.separator();
                    ui.label(
                        RichText::new(&self.engine.wcet_status)
                            .monospace()
                            .small()
                            .color(pal.text_muted),
                    );
                });
            });

            // Right card: Live running app + preserved counter + waveform
            pal.card_frame().show(&mut columns[1], |ui| {
                ui.label(
                    RichText::new(if is_tr {
                        "Canlı Uygulama (Stateful Live-Canvas)"
                    } else {
                        "Live Application (Stateful Live-Canvas)"
                    })
                    .strong()
                    .size(16.0)
                    .color(pal.text_primary),
                );
                ui.add_space(4.0);

                pal.sub_card_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(if is_tr { "Canlı Sonuç" } else { "Live Result" })
                                    .size(12.0)
                                    .color(pal.text_muted),
                            );
                            ui.label(
                                RichText::new(format!("{}", self.engine.live_state.last_output))
                                    .strong()
                                    .size(36.0)
                                    .color(pal.accent_blue),
                            );
                        });
                        ui.add_space(20.0);
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(if is_tr {
                                    "Sayacın sıfırlanmadı!"
                                } else {
                                    "Counter preserved across patches!"
                                })
                                .strong()
                                .size(13.0)
                                .color(pal.accent_emerald),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "{}: {}",
                                    if is_tr {
                                        "Korunan Çalıştırma"
                                    } else {
                                        "Preserved Executions"
                                    },
                                    self.engine.live_state.preserved_executions
                                ))
                                .monospace()
                                .size(15.0)
                                .color(pal.text_primary),
                            );
                        });
                    });
                });

                ui.add_space(4.0);
                let p0_name = self
                    .engine
                    .live_fn
                    .params
                    .first()
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| "a".to_string());
                let p1_name = self
                    .engine
                    .live_fn
                    .params
                    .get(1)
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| "b".to_string());

                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("{p0_name}:"));
                    ui.add(egui::Slider::new(
                        &mut self.engine.live_state.input_a,
                        -100..=100,
                    ));
                    ui.label(format!("{p1_name}:"));
                    ui.add(egui::Slider::new(
                        &mut self.engine.live_state.input_b,
                        -100..=100,
                    ));
                });

                ui.horizontal_wrapped(|ui| {
                    let run_btn = egui::Button::new(
                        RichText::new(if is_tr {
                            "▶ Adım Çalıştır"
                        } else {
                            "▶ Run Step"
                        })
                        .strong()
                        .color(Color32::WHITE),
                    )
                    .fill(pal.accent_emerald);
                    if ui.add(run_btn).clicked() {
                        self.engine.execute_live_step();
                        self.rewind_tick_slider = self.engine.tick;
                    }
                    ui.checkbox(
                        &mut self.auto_tick,
                        if is_tr {
                            "Otomatik Akış (120 FPS)"
                        } else {
                            "Auto-Stream (120 FPS)"
                        },
                    );
                });

                ui.add_space(4.0);
                canvas::draw_live_waveform(
                    ui,
                    &self.engine.live_state.history,
                    self.engine.live_state.last_output,
                    self.engine.live_state.preserved_executions,
                    self.engine.live_state.quarantined
                        || self.engine.immune.is_quarantined(LIVE_KERNEL_SLOT),
                    self.engine.lang,
                    self.dark_mode,
                );

                ui.add_space(6.0);
                egui::CollapsingHeader::new(if is_tr {
                    "⏪ Time-Travel Zaman Yolculuğu"
                } else {
                    "⏪ Time-Travel Timeline"
                })
                .default_open(false)
                .show(ui, |ui| {
                    let entries = self.engine.time_travel.entries();
                    let min_tick = entries.first().map(|e| e.tick).unwrap_or(0);
                    let max_tick = entries.last().map(|e| e.tick).unwrap_or(0);
                    let count = entries.len();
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
                                "Branch Here"
                            })
                            .clicked()
                        {
                            let target = self.rewind_tick_slider;
                            if let Err(err) = self.engine.rewind_to_tick(target) {
                                self.engine.status_banner = err;
                            }
                        }
                        ui.label(RichText::new(format!("({count} kayıt)")).small());
                    });
                });

                egui::CollapsingHeader::new(if is_tr {
                    "🧬 Self-Healing Bağışıklık"
                } else {
                    "🧬 Self-Healing Immunity"
                })
                .default_open(false)
                .show(ui, |ui| {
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
                    let history = self.engine.immune.history();
                    if history.is_empty() {
                        ui.label(
                            RichText::new(if is_tr {
                                "Sistem sağlıklı — henüz müdahale yok"
                            } else {
                                "System healthy — no interventions yet"
                            })
                            .small()
                            .color(pal.accent_emerald),
                        );
                    } else {
                        let start = history.len().saturating_sub(4);
                        for ev in &history[start..] {
                            ui.label(
                                RichText::new(format!(
                                    "[t={}] {} | {:?} | {}",
                                    ev.tick, ev.actor_id, ev.fault, ev.action
                                ))
                                .monospace()
                                .small(),
                            );
                        }
                    }
                });
            });
        });
    }

    fn render_scenario_2(&mut self, ui: &mut egui::Ui, pal: ThemePalette) {
        let is_tr = self.tr();
        ui.columns(2, |columns| {
            // Left: Turkish AI Intent (CEGIS)
            pal.card_frame().show(&mut columns[0], |ui| {
                ui.label(
                    RichText::new(if is_tr {
                        "Türkçe AI Niyet Sentezleyici (CEGIS)"
                    } else {
                        "Natural-Language AI Intent (CEGIS)"
                    })
                    .strong()
                    .size(16.0),
                );
                ui.add_space(4.0);

                ui.label(
                    RichText::new(if is_tr {
                        "Niyetini Yaz:"
                    } else {
                        "Describe Intent:"
                    })
                    .size(12.5)
                    .color(pal.text_muted),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.engine.cegis.prompt)
                        .desired_width(f32::INFINITY),
                );

                ui.add_space(4.0);
                ui.label(
                    RichText::new(if is_tr {
                        "Hızlı Örnekler (Tıkla & Sentezle):"
                    } else {
                        "Quick Chips (Click & Synthesize):"
                    })
                    .size(12.0)
                    .color(pal.text_muted),
                );
                ui.horizontal_wrapped(|ui| {
                    for chip in [
                        "iki sayının mutlak farkını al",
                        "iki sayıyı topla",
                        "iki sayıdan büyüğünü seç",
                        "iki sayıyı çarp",
                    ] {
                        if ui.button(chip).clicked() {
                            if self.engine.synthesize_and_hot_patch(chip).is_ok() {
                                self.sync_rename_buffers_from_engine();
                                self.rewind_tick_slider = self.engine.tick;
                            }
                        }
                    }
                });

                ui.add_space(6.0);
                let synth_btn = egui::Button::new(
                    RichText::new(if is_tr {
                        "✨ Sentezle, Kanıtla & Canlıya Al"
                    } else {
                        "✨ Synthesize, Prove & Hot-Patch"
                    })
                    .strong()
                    .color(Color32::WHITE),
                )
                .fill(pal.accent_blue);
                if ui.add(synth_btn).clicked() {
                    let prompt = self.engine.cegis.prompt.clone();
                    if self.engine.synthesize_and_hot_patch(&prompt).is_ok() {
                        self.sync_rename_buffers_from_engine();
                        self.rewind_tick_slider = self.engine.tick;
                    }
                }

                ui.add_space(8.0);
                if let Some(err) = &self.engine.cegis.last_error {
                    pal.sub_card_frame().show(ui, |ui| {
                        ui.label(
                            RichText::new(format!("Hata: {err}"))
                                .color(pal.accent_red)
                                .monospace(),
                        );
                    });
                } else if let Some(res) = &self.engine.cegis.last_result {
                    pal.sub_card_frame().show(ui, |ui| {
                        ui.label(
                            RichText::new(if is_tr {
                                "CEGIS Kanıt Raporu (Canlı JIT Güncellendi!)"
                            } else {
                                "CEGIS Proof Report (Live JIT Patched!)"
                            })
                            .strong()
                            .color(pal.accent_emerald),
                        );
                        ui.label(
                            RichText::new(format!(
                                "Deneme (iterations): {}   |   Elenen Hatalı Aday (counterexamples_pruned): {}",
                                res.iterations, res.counterexamples_pruned
                            ))
                            .monospace(),
                        );
                        ui.label(
                            RichText::new(format!("proof_hash: {}", res.proof_hash.to_hex()))
                                .monospace()
                                .small()
                                .color(pal.accent_blue),
                        );
                        ui.label(
                            RichText::new(format!(
                                "Canlı Çıktı (a={}, b={}) -> {}",
                                self.engine.live_state.input_a,
                                self.engine.live_state.input_b,
                                self.engine.live_state.last_output
                            ))
                            .strong()
                            .color(pal.accent_emerald),
                        );
                        let mut code = self.engine.projected_clean_code();
                        ui.add(
                            egui::TextEdit::multiline(&mut code)
                                .font(egui::TextStyle::Monospace)
                                .desired_rows(5)
                                .desired_width(f32::INFINITY)
                                .interactive(false),
                        );
                    });
                } else {
                    pal.sub_card_frame().show(ui, |ui| {
                        ui.label(
                            RichText::new(if is_tr {
                                "Yukarıdaki örneklerden birine tıkla veya Türkçe niyetini yazıp düğmeye bas."
                            } else {
                                "Click one of the quick chips above or type your intent."
                            })
                            .color(pal.text_muted),
                        );
                    });
                }
            });

            // Right: Reverse-Mode Tensor Autodiff
            pal.card_frame().show(&mut columns[1], |ui| {
                ui.label(
                    RichText::new(if is_tr {
                        "Canlı Tensör Otomatik Türev (ahsare-mlir Autodiff)"
                    } else {
                        "Live Tensor Reverse-Mode Autodiff (ahsare-mlir)"
                    })
                    .strong()
                    .size(16.0),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Model: pred = relu(X @ W),  Loss = MSE(pred, Y),  lr = 0.08")
                        .monospace()
                        .small()
                        .color(pal.text_muted),
                );
                ui.add_space(6.0);

                ui.horizontal_wrapped(|ui| {
                    let sgd_btn = egui::Button::new(
                        RichText::new(if is_tr {
                            "📉 1 Eğitim Adımı (SGD) Çalıştır"
                        } else {
                            "📉 Run 1 SGD Training Step"
                        })
                        .strong()
                        .color(Color32::WHITE),
                    )
                    .fill(pal.accent_emerald);
                    if ui.add(sgd_btn).clicked() {
                        if let Err(err) = self.engine.step_autodiff_sgd() {
                            self.engine.status_banner = err;
                        }
                    }
                    if ui
                        .button(if is_tr { "Sıfırla" } else { "Reset" })
                        .clicked()
                    {
                        let _ = self.engine.reset_autodiff();
                    }
                });

                ui.add_space(8.0);
                pal.sub_card_frame().show(ui, |ui| {
                    let ad = &self.engine.autodiff;
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new("MSE Loss").small().color(pal.text_muted));
                            ui.label(
                                RichText::new(format!("{:.6}", ad.last_result.loss))
                                    .strong()
                                    .size(28.0)
                                    .color(pal.accent_blue),
                            );
                        });
                        ui.add_space(24.0);
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(if is_tr { "Adım" } else { "Step" })
                                    .small()
                                    .color(pal.text_muted),
                            );
                            ui.label(
                                RichText::new(format!("#{}", ad.step_count))
                                    .strong()
                                    .size(24.0)
                                    .color(pal.accent_emerald),
                            );
                        });
                    });

                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!(
                            "Ağırlık Matrisi W ({}x{}): [{:.4}, {:.4}]  (Hedef: [1.0, 2.0])",
                            ad.weights.rows,
                            ad.weights.cols,
                            ad.weights.data.first().copied().unwrap_or(0.0),
                            ad.weights.data.get(1).copied().unwrap_or(0.0),
                        ))
                        .monospace(),
                    );
                    ui.label(
                        RichText::new(format!(
                            "Analitik Gradyan dL/dW ({}x{}): [{:.5}, {:.5}]",
                            ad.last_result.grad_weights.rows,
                            ad.last_result.grad_weights.cols,
                            ad.last_result.grad_weights.data.first().copied().unwrap_or(0.0),
                            ad.last_result.grad_weights.data.get(1).copied().unwrap_or(0.0),
                        ))
                        .monospace()
                        .color(pal.accent_blue),
                    );
                });

                ui.add_space(6.0);
                pal.sub_card_frame().show(ui, |ui| {
                    ui.label(
                        RichText::new(if is_tr {
                            "MSE Kayıp Geçmişi (Her Adımda Düşüş):"
                        } else {
                            "MSE Loss History:"
                        })
                        .strong()
                        .size(12.5),
                    );
                    let recent: Vec<String> = self
                        .engine
                        .autodiff
                        .loss_history
                        .iter()
                        .enumerate()
                        .rev()
                        .take(8)
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev()
                        .map(|(idx, val)| format!("adım {idx}: {val:.6}"))
                        .collect();
                    ui.label(RichText::new(recent.join("  ->  ")).monospace().small());
                });
            });
        });
    }

    fn render_scenario_3(&mut self, ui: &mut egui::Ui, pal: ThemePalette) {
        let is_tr = self.tr();
        ui.columns(2, |columns| {
            // Left: Polyglot Sandbox + secret<T> IFC + uses capabilities
            pal.card_frame().show(&mut columns[0], |ui| {
                ui.label(
                    RichText::new(if is_tr {
                        "Dış Kütüphane Kafesi (Polyglot Sandbox) & secret<T>"
                    } else {
                        "Polyglot Sandbox & secret<T> IFC"
                    })
                    .strong()
                    .size(16.0),
                );
                ui.add_space(6.0);

                // Python scikit-learn card
                pal.sub_card_frame().show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("🐍 python \"scikit-learn\" as sklearn")
                                .strong()
                                .monospace(),
                        );
                        ui.label(
                            RichText::new("İzin: PURE")
                                .monospace()
                                .small()
                                .color(pal.accent_emerald),
                        );
                    });
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("✓ Güvenli Çağrı (PURE)").clicked() {
                            let _ = self.engine.invoke_polyglot_guarded(
                                "sklearn",
                                "predict",
                                CapabilityMask::PURE,
                            );
                        }
                        if ui.button("🚫 Ağ İsteği Dene (NET)").clicked() {
                            let _ = self.engine.invoke_polyglot_guarded(
                                "sklearn",
                                "exfiltrate",
                                CapabilityMask::NET,
                            );
                        }
                    });
                    if let Some(res) = &self.engine.polyglot.sklearn_status {
                        match res {
                            Ok(msg) => ui.label(
                                RichText::new(format!("İZİN VERİLDİ: {msg}"))
                                    .monospace()
                                    .small()
                                    .color(pal.accent_emerald),
                            ),
                            Err(err) => ui.label(
                                RichText::new(err)
                                    .monospace()
                                    .small()
                                    .strong()
                                    .color(pal.accent_red),
                            ),
                        };
                    }
                });

                ui.add_space(6.0);

                // npm three card
                pal.sub_card_frame().show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("📦 npm \"three\" as threejs")
                                .strong()
                                .monospace(),
                        );
                        ui.label(
                            RichText::new("İzin: PURE")
                                .monospace()
                                .small()
                                .color(pal.accent_emerald),
                        );
                    });
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("✓ Güvenli Çağrı (PURE)").clicked() {
                            let _ = self.engine.invoke_polyglot_guarded(
                                "threejs",
                                "render_mesh",
                                CapabilityMask::PURE,
                            );
                        }
                        if ui.button("🚫 Ağ İsteği Dene (NET)").clicked() {
                            let _ = self.engine.invoke_polyglot_guarded(
                                "threejs",
                                "fetch_remote",
                                CapabilityMask::NET,
                            );
                        }
                    });
                    if let Some(res) = &self.engine.polyglot.threejs_status {
                        match res {
                            Ok(msg) => ui.label(
                                RichText::new(format!("İZİN VERİLDİ: {msg}"))
                                    .monospace()
                                    .small()
                                    .color(pal.accent_emerald),
                            ),
                            Err(err) => ui.label(
                                RichText::new(err)
                                    .monospace()
                                    .small()
                                    .strong()
                                    .color(pal.accent_red),
                            ),
                        };
                    }
                });

                ui.add_space(6.0);
                egui::CollapsingHeader::new("ABI Kafes Köprüsü (Bridge Stub)")
                    .default_open(false)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.selectable_label(
                                self.engine.polyglot.selected_stub_alias == "sklearn",
                                "sklearn",
                            )
                            .clicked()
                            .then(|| self.engine.polyglot.selected_stub_alias = "sklearn".into());
                            ui.selectable_label(
                                self.engine.polyglot.selected_stub_alias == "threejs",
                                "threejs",
                            )
                            .clicked()
                            .then(|| self.engine.polyglot.selected_stub_alias = "threejs".into());
                        });
                        if let Some(imp) = self
                            .engine
                            .polyglot
                            .sandbox
                            .imports()
                            .iter()
                            .find(|i| i.alias == self.engine.polyglot.selected_stub_alias)
                        {
                            let mut stub = PolyglotSandbox::generate_bridge_stub(imp);
                            ui.add(
                                egui::TextEdit::multiline(&mut stub)
                                    .font(egui::TextStyle::Monospace)
                                    .desired_rows(5)
                                    .desired_width(f32::INFINITY)
                                    .interactive(false),
                            );
                        }
                    });

                ui.add_space(6.0);
                pal.sub_card_frame().show(ui, |ui| {
                    ui.label(RichText::new("secret<T> Bilgi Akışı (IFC) & uses Yetkileri").strong());
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("🔒 secret<T> Sızıntı Testi").clicked() {
                            self.engine.trigger_ifc_probe();
                        }
                        let color = if self
                            .engine
                            .polyglot
                            .ifc_probe_status
                            .contains("ENGELLEDİ")
                        {
                            pal.accent_red
                        } else {
                            pal.text_muted
                        };
                        ui.label(
                            RichText::new(&self.engine.polyglot.ifc_probe_status)
                                .monospace()
                                .small()
                                .color(color),
                        );
                    });

                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label("uses:");
                        if ui
                            .selectable_label(self.engine.extra_cap.is_pure(), "PURE")
                            .clicked()
                        {
                            let _ = self.engine.toggle_capability(CapabilityMask::PURE);
                        }
                        for (cap, name) in [
                            (CapabilityMask::NET, "NET"),
                            (CapabilityMask::DB, "DB"),
                            (CapabilityMask::QUANTUM, "QUANTUM"),
                        ] {
                            if ui
                                .selectable_label(self.engine.extra_cap.contains(cap), name)
                                .clicked()
                            {
                                let _ = self.engine.toggle_capability(cap);
                            }
                        }
                    });
                    ui.label(
                        RichText::new(&self.engine.wcet_status)
                            .monospace()
                            .small()
                            .color(if self.engine.wcet_status.contains("ERR") {
                                pal.accent_red
                            } else {
                                pal.accent_emerald
                            }),
                    );
                });
            });

            // Right: Built-in LINQ QueryEngine + RouteTable
            pal.card_frame().show(&mut columns[1], |ui| {
                ui.label(
                    RichText::new(if is_tr {
                        "Yerleşik LINQ Sorgusu & Yetkili Rota Tablosu"
                    } else {
                        "Built-in LINQ QueryEngine & RouteTable"
                    })
                    .strong()
                    .size(16.0),
                );
                ui.add_space(4.0);

                ui.horizontal_wrapped(|ui| {
                    ui.label(if is_tr {
                        "Min Tutar (sent):"
                    } else {
                        "Min Cents:"
                    });
                    ui.add(egui::Slider::new(
                        &mut self.engine.mesh_linq.min_cents,
                        0..=5000,
                    ));
                    ui.checkbox(
                        &mut self.engine.mesh_linq.only_active,
                        if is_tr { "Sadece Aktif" } else { "Only Active" },
                    );
                });

                let filtered = self.engine.linq_filtered_records();
                let sum = self.engine.linq_filtered_sum_cents();
                ui.label(
                    RichText::new(format!(
                        "Sonuç: {} kayıt   |   Toplam Tutar: {sum} sent",
                        filtered.len()
                    ))
                    .strong()
                    .monospace()
                    .color(pal.accent_blue),
                );
                ui.add_space(4.0);

                pal.sub_card_frame().show(ui, |ui| {
                    egui::Grid::new("linq_table")
                        .striped(true)
                        .num_columns(4)
                        .spacing([14.0, 6.0])
                        .show(ui, |ui| {
                            ui.label(RichText::new("ID").strong());
                            ui.label(RichText::new("Kayıt").strong());
                            ui.label(RichText::new("Tutar (sent)").strong());
                            ui.label(RichText::new("Durum").strong());
                            ui.end_row();

                            for rec in &filtered {
                                ui.label(RichText::new(format!("#{}", rec.id)).monospace());
                                ui.label(&rec.label);
                                ui.label(
                                    RichText::new(format!("{}", rec.amount_cents)).monospace(),
                                );
                                ui.label(
                                    RichText::new(if rec.active { "Aktif" } else { "Pasif" })
                                        .color(if rec.active {
                                            pal.accent_emerald
                                        } else {
                                            pal.text_muted
                                        }),
                                );
                                ui.end_row();
                            }
                        });
                });

                ui.add_space(8.0);
                pal.sub_card_frame().show(ui, |ui| {
                    ui.label(
                        RichText::new("Yerleşik RouteTable (Framework'süz Yetki Kontrolü)").strong(),
                    );
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("GET /health (PURE)").clicked() {
                            let _ = self.engine.test_route_dispatch(
                                HttpMethod::Get,
                                "/health",
                                CapabilityMask::PURE,
                            );
                        }
                        if ui.button("POST /execute (Yalnız NET -> Red)").clicked() {
                            let _ = self.engine.test_route_dispatch(
                                HttpMethod::Post,
                                "/execute",
                                CapabilityMask::NET,
                            );
                        }
                        if ui.button("POST /execute (NET|ENCLAVE -> İzin)").clicked() {
                            let _ = self.engine.test_route_dispatch(
                                HttpMethod::Post,
                                "/execute",
                                CapabilityMask::NET | CapabilityMask::ENCLAVE,
                            );
                        }
                    });
                    let route_color = if self
                        .engine
                        .mesh_linq
                        .last_route_status
                        .contains("ENGELLEDİ")
                    {
                        pal.accent_red
                    } else if self
                        .engine
                        .mesh_linq
                        .last_route_status
                        .contains("İZİN VERİLDİ")
                    {
                        pal.accent_emerald
                    } else {
                        pal.text_muted
                    };
                    ui.label(
                        RichText::new(&self.engine.mesh_linq.last_route_status)
                            .monospace()
                            .small()
                            .color(route_color),
                    );
                });
            });
        });
    }

    fn render_scenario_4(&mut self, ui: &mut egui::Ui, pal: ThemePalette) {
        let is_tr = self.tr();
        ui.columns(2, |columns| {
            // Left: Quantum Bell Simulator + Planetary P2P Mesh
            pal.card_frame().show(&mut columns[0], |ui| {
                ui.label(
                    RichText::new(if is_tr {
                        "Kuantum Bell Devresi & P2P Mesh Ağ"
                    } else {
                        "Quantum Bell Circuit & P2P Mesh"
                    })
                    .strong()
                    .size(16.0),
                );
                ui.add_space(4.0);

                pal.sub_card_frame().show(ui, |ui| {
                    ui.label(RichText::new("⚛️ Kuantum Bell Devresi (H(0) -> CNOT(0, 1))").strong());
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Bell Durumunu Kur").clicked() {
                            self.engine.reset_bell_circuit();
                        }
                        if ui.button("🎲 Ölçüm Yap (measure_all)").clicked() {
                            self.engine.measure_bell_state();
                        }
                        if let Some(bits) = &self.engine.quantum_build.last_measurement {
                            ui.label(
                                RichText::new(format!("Sonuç: |{}{}>", bits[0], bits[1]))
                                    .strong()
                                    .monospace()
                                    .color(pal.accent_blue),
                            );
                        }
                    });
                    let probs = self.engine.quantum.probabilities();
                    for (idx, label) in ["|00>", "|01>", "|10>", "|11>"].iter().enumerate() {
                        let p = probs.get(idx).copied().unwrap_or(0.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(*label).monospace());
                            ui.add(
                                egui::ProgressBar::new(p as f32)
                                    .text(format!("{:.1}%", p * 100.0)),
                            );
                        });
                    }
                });

                ui.add_space(8.0);

                pal.sub_card_frame().show(ui, |ui| {
                    ui.label(RichText::new("🌐 Gezegensel P2P Mesh (Bizans Karantinası)").strong());
                    ui.horizontal_wrapped(|ui| {
                        let mesh_btn = egui::Button::new(
                            RichText::new("3 Düğümde Dağıtık Çalıştır — 1 Bizans Düğümü Dahil")
                                .strong()
                                .color(Color32::WHITE),
                        )
                        .fill(pal.accent_blue);
                        if ui.add(mesh_btn).clicked() {
                            let _ = self.engine.run_planetary_mesh_demo();
                        }
                        if ui.button("Ağı Sıfırla").clicked() {
                            self.engine.reset_planetary_mesh();
                        }
                    });

                    ui.add_space(4.0);
                    for node in self.engine.mesh_linq.mesh.nodes() {
                        let status_text = if node.quarantined {
                            "KARANTİNADA (Bizans!)"
                        } else if node.honest {
                            "Dürüst & Hazır"
                        } else {
                            "Hain (Sapkın Aday)"
                        };
                        let status_color = if node.quarantined {
                            pal.accent_red
                        } else if node.honest {
                            pal.accent_emerald
                        } else {
                            pal.accent_amber
                        };
                        ui.label(
                            RichText::new(format!(
                                "• {} ({}W) -> {}",
                                node.id, node.max_watts, status_text
                            ))
                            .monospace()
                            .small()
                            .color(status_color),
                        );
                    }

                    if let Some(report) = &self.engine.mesh_linq.last_mesh_report {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!(
                                "Quorum Çıktısı: {}  |  Karantina: {:?}  |  {}W",
                                report.verified_output,
                                report.quarantined_byzantine_nodes,
                                report.total_watts
                            ))
                            .monospace()
                            .color(pal.accent_emerald),
                        );
                        ui.label(
                            RichText::new(format!(
                                "Kanıt Özeti: {}",
                                &report.proof_hash.to_hex()[..16]
                            ))
                            .monospace()
                            .small()
                            .color(pal.accent_blue),
                        );
                    } else if let Some(err) = &self.engine.mesh_linq.last_mesh_error {
                        ui.label(
                            RichText::new(format!("Mesh Hata: {err}"))
                                .monospace()
                                .color(pal.accent_red),
                        );
                    }
                });
            });

            // Right: Export selector tabs + Energy + clang -O2 native executable
            pal.card_frame().show(&mut columns[1], |ui| {
                ui.label(
                    RichText::new(if is_tr {
                        "Evrensel Derleme & Yerel İkili (clang -O2)"
                    } else {
                        "Universal Compilation & Native Binary"
                    })
                    .strong()
                    .size(16.0),
                );
                ui.add_space(4.0);

                ui.horizontal_wrapped(|ui| {
                    for target in ExportTarget::ALL {
                        let active = self.engine.quantum_build.export_target == target;
                        if ui.selectable_label(active, target.label()).clicked() {
                            self.engine.quantum_build.export_target = target;
                        }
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

                let targets = self.engine.universal_targets_report();
                ui.label(
                    RichText::new(format!(
                        "Enerji Raporu: {:.2} pJ  (ALU={}, MEM={})",
                        targets.energy.estimated_pj,
                        targets.energy.alu_ops,
                        targets.energy.mem_ops
                    ))
                    .monospace()
                    .color(pal.accent_emerald),
                );

                let mut code_out = match self.engine.quantum_build.export_target {
                    ExportTarget::Mlir => targets.mlir,
                    ExportTarget::LlvmIr => targets.llvm_ir,
                    ExportTarget::Wat => targets.wat,
                    ExportTarget::C89 => targets.c89,
                    ExportTarget::OpenQasm => targets.qasm,
                };
                ui.add(
                    egui::TextEdit::multiline(&mut code_out)
                        .font(egui::TextStyle::Monospace)
                        .desired_rows(12)
                        .desired_width(f32::INFINITY)
                        .interactive(false),
                );

                ui.add_space(6.0);
                pal.sub_card_frame().show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let build_btn = egui::Button::new(
                            RichText::new("🚀 Yerel İkili Derle (clang -O2)")
                                .strong()
                                .color(Color32::WHITE),
                        )
                        .fill(pal.accent_emerald);
                        if ui.add(build_btn).clicked() {
                            let _ = self
                                .engine
                                .compile_native_binary(Path::new("/tmp/ahsare_native_out"));
                        }

                        let wasm_btn = egui::Button::new(
                            RichText::new("⚡ Gerçek .wasm Derle")
                                .strong()
                                .color(Color32::WHITE),
                        )
                        .fill(pal.accent_blue);
                        if ui.add(wasm_btn).clicked() {
                            let _ = self
                                .engine
                                .export_wasm_binary(Path::new("/tmp/ahsare_out.wasm"));
                        }

                        let html_wasm_btn = egui::Button::new(
                            RichText::new("🌐 HTML+Wasm Paketle")
                                .strong()
                                .color(Color32::WHITE),
                        )
                        .fill(Color32::from_rgb(109, 40, 217));
                        if ui.add(html_wasm_btn).clicked() {
                            let _ = self
                                .engine
                                .export_wasm_web_app(Path::new("/tmp/ahsare_wasm_app.html"));
                        }
                    });

                    if let Some(build) = &self.engine.quantum_build.native_build {
                        ui.label(
                            RichText::new(format!(
                                "Derlendi: {} | Boyut: {} bayt | Çıktı: {}",
                                build.output_path.display(),
                                build.binary_size_bytes,
                                build.stdout_output.trim()
                            ))
                            .monospace()
                            .color(pal.accent_emerald),
                        );
                    } else if let Some(err) = &self.engine.quantum_build.native_build_error {
                        ui.label(
                            RichText::new(format!("Derleme Hatası: {err}"))
                                .monospace()
                                .color(pal.accent_red),
                        );
                    }

                    if let Some(wasm_report) = &self.engine.quantum_build.wasm_build {
                        ui.label(
                            RichText::new(format!(
                                "Wasm ({}): {}",
                                wasm_report.target, wasm_report.summary
                            ))
                            .monospace()
                            .color(pal.accent_blue),
                        );
                    } else if let Some(err) = &self.engine.quantum_build.wasm_build_error {
                        ui.label(
                            RichText::new(format!("Wasm Hatası: {err}"))
                                .monospace()
                                .color(pal.accent_red),
                        );
                    }
                });
            });
        });
    }

    fn render_scenario_6(&mut self, ui: &mut egui::Ui, pal: ThemePalette) {
        let is_tr = self.tr();
        ui.columns(2, |columns| {
            // Left column: Bidirectional Visual Designer + Encrypted P2P Gossip
            pal.card_frame().show(&mut columns[0], |ui| {
                ui.label(
                    RichText::new(if is_tr {
                        "🎨 Çift Yönlü Görsel UI Tasarımcısı"
                    } else {
                        "🎨 Bidirectional Visual UI Designer"
                    })
                    .strong()
                    .size(16.0),
                );
                ui.add_space(4.0);

                ui.horizontal(|ui| {
                    ui.label(if is_tr { "Uygulama:" } else { "App Title:" });
                    ui.add(
                        egui::TextEdit::singleline(&mut self.engine.designer.app_title)
                            .desired_width(180.0),
                    );
                    ui.label(if is_tr { "Değişken:" } else { "Counter Var:" });
                    ui.add(
                        egui::TextEdit::singleline(&mut self.engine.designer.counter_var)
                            .desired_width(90.0),
                    );
                });

                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.button("+ Title").clicked() {
                        let v = self.engine.designer.counter_var.clone();
                        self.engine
                            .designer
                            .add_block(DesignerBlock::Title(format!("Başlık: {{{v}}}")));
                    }
                    if ui.button("+ Text").clicked() {
                        let v = self.engine.designer.counter_var.clone();
                        self.engine
                            .designer
                            .add_block(DesignerBlock::Text(format!("Değer: {{{v}}}")));
                    }
                    if ui.button("+ Badge").clicked() {
                        self.engine
                            .designer
                            .add_block(DesignerBlock::Badge("v1.0 Canlı".to_string()));
                    }
                    if ui.button("+ Button (+1)").clicked() {
                        self.engine.designer.add_block(DesignerBlock::ButtonInc {
                            label: if is_tr { "Artır (+1)" } else { "Inc (+1)" }.to_string(),
                            delta: 1,
                        });
                    }
                    if ui.button("+ Slider").clicked() {
                        self.engine.designer.add_block(DesignerBlock::Slider {
                            label: if is_tr { "Hedef" } else { "Target" }.to_string(),
                            min: 1,
                            max: 100,
                        });
                    }
                    if ui.button("+ Progress").clicked() {
                        self.engine.designer.add_block(DesignerBlock::Progress {
                            label: if is_tr { "İlerleme" } else { "Progress" }.to_string(),
                            max: 50,
                        });
                    }
                });

                ui.add_space(4.0);
                let mut remove_idx: Option<usize> = None;
                let mut move_up_idx: Option<usize> = None;
                let mut move_down_idx: Option<usize> = None;
                let block_count = self.engine.designer.blocks.len();

                pal.sub_card_frame().show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("designer_blocks_scroll")
                        .max_height(210.0)
                        .show(ui, |ui| {
                            if block_count == 0 {
                                ui.label(
                                    RichText::new(if is_tr {
                                        "Blok listesi boş — yukarıdan bileşen ekleyin."
                                    } else {
                                        "No blocks yet — add widgets above."
                                    })
                                    .color(pal.text_muted),
                                );
                            }
                            for idx in 0..block_count {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!("#{idx}"))
                                            .monospace()
                                            .small()
                                            .color(pal.text_muted),
                                    );
                                    match &mut self.engine.designer.blocks[idx] {
                                        DesignerBlock::Title(txt) => {
                                            ui.label(RichText::new("Title").strong());
                                            ui.add(
                                                egui::TextEdit::singleline(txt)
                                                    .desired_width(180.0),
                                            );
                                        }
                                        DesignerBlock::Text(txt) => {
                                            ui.label(RichText::new("Text").strong());
                                            ui.add(
                                                egui::TextEdit::singleline(txt)
                                                    .desired_width(180.0),
                                            );
                                        }
                                        DesignerBlock::Badge(txt) => {
                                            ui.label(RichText::new("Badge").strong());
                                            ui.add(
                                                egui::TextEdit::singleline(txt)
                                                    .desired_width(180.0),
                                            );
                                        }
                                        DesignerBlock::ButtonInc { label, delta } => {
                                            ui.label(RichText::new("Button").strong());
                                            ui.add(
                                                egui::TextEdit::singleline(label)
                                                    .desired_width(120.0),
                                            );
                                            ui.add(
                                                egui::DragValue::new(delta)
                                                    .range(-100..=100)
                                                    .prefix("Δ="),
                                            );
                                        }
                                        DesignerBlock::Slider { label, min, max } => {
                                            ui.label(RichText::new("Slider").strong());
                                            ui.add(
                                                egui::TextEdit::singleline(label)
                                                    .desired_width(95.0),
                                            );
                                            ui.add(egui::DragValue::new(min).prefix("min="));
                                            ui.add(egui::DragValue::new(max).prefix("max="));
                                        }
                                        DesignerBlock::Progress { label, max } => {
                                            ui.label(RichText::new("Progress").strong());
                                            ui.add(
                                                egui::TextEdit::singleline(label)
                                                    .desired_width(120.0),
                                            );
                                            ui.add(
                                                egui::DragValue::new(max)
                                                    .range(1..=10_000)
                                                    .prefix("max="),
                                            );
                                        }
                                    }

                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui.small_button("✕").clicked() {
                                                remove_idx = Some(idx);
                                            }
                                            if idx + 1 < block_count
                                                && ui.small_button("▼").clicked()
                                            {
                                                move_down_idx = Some(idx);
                                            }
                                            if idx > 0 && ui.small_button("▲").clicked() {
                                                move_up_idx = Some(idx);
                                            }
                                        },
                                    );
                                });
                            }
                        });
                });

                if let Some(i) = move_up_idx {
                    self.engine.designer.move_up(i);
                } else if let Some(i) = move_down_idx {
                    self.engine.designer.move_down(i);
                } else if let Some(i) = remove_idx {
                    self.engine.designer.remove_block(i);
                }

                ui.add_space(4.0);
                let mut generated_code = self.engine.designer.generate_ahsare_source(self.engine.lang);
                ui.add(
                    egui::TextEdit::multiline(&mut generated_code)
                        .font(egui::TextStyle::Monospace)
                        .desired_rows(9)
                        .desired_width(f32::INFINITY)
                        .interactive(false),
                );

                ui.add_space(4.0);
                let transfer_btn = egui::Button::new(
                    RichText::new("✍️ Serbest Editöre Aktar (Tab 1)")
                        .strong()
                        .color(Color32::WHITE),
                )
                .fill(pal.accent_blue);
                if ui.add(transfer_btn).clicked() {
                    self.engine.transfer_designer_to_freeform();
                }

                ui.add_space(8.0);
                pal.sub_card_frame().show(ui, |ui| {
                    ui.label(
                        RichText::new(if is_tr {
                            "🔐 Şifreli P2P 3-Eşli TCP Gossip (ahsare-p2p)"
                        } else {
                            "🔐 Encrypted P2P 3-Peer TCP Gossip (ahsare-p2p)"
                        })
                        .strong(),
                    );
                    let gossip_btn = egui::Button::new(
                        RichText::new("🔐 3 Eşli Şifreli TCP Gossip Başlat")
                            .strong()
                            .color(Color32::WHITE),
                    )
                    .fill(pal.accent_emerald);
                    if ui.add(gossip_btn).clicked() {
                        let _ = self.engine.run_p2p_encrypted_gossip_demo();
                    }
                    if !self.engine.p2p_demo.peer_addrs.is_empty() {
                        ui.label(
                            RichText::new(format!(
                                "Eşler: {} | Merged: {}",
                                self.engine.p2p_demo.peer_addrs.join(", "),
                                self.engine.p2p_demo.merged_entries
                            ))
                            .monospace()
                            .small()
                            .color(pal.accent_blue),
                        );
                        ui.label(
                            RichText::new(format!(
                                "Yakınsayan CRDT: {:?} | AuthenticationFailed={}",
                                self.engine.p2p_demo.converged_entries,
                                self.engine.p2p_demo.auth_rejection_verified
                            ))
                            .monospace()
                            .small()
                            .color(pal.accent_emerald),
                        );
                    } else if let Some(err) = &self.engine.p2p_demo.error {
                        ui.label(RichText::new(err).monospace().color(pal.accent_red));
                    } else {
                        ui.label(
                            RichText::new(&self.engine.p2p_demo.status)
                                .small()
                                .color(pal.text_muted),
                        );
                    }
                });
            });

            // Right column: Interactive SMT Verifier + 1-Click Cross-Target Exporter + Workspace Check
            pal.card_frame().show(&mut columns[1], |ui| {
                ui.label(
                    RichText::new(if is_tr {
                        "🧮 Etkileşimli SMT Kanıtlayıcı (ahsare-smt)"
                    } else {
                        "🧮 Interactive SMT Proof Verifier (ahsare-smt)"
                    })
                    .strong()
                    .size(16.0),
                );
                ui.add_space(4.0);

                pal.sub_card_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(if is_tr { "Üst Sınır:" } else { "Max Bound:" });
                        ui.add(
                            egui::DragValue::new(&mut self.engine.smt_demo.max_bound)
                                .range(10..=1_000_000),
                        );
                        ui.label("Timeout (ms):");
                        ui.add(
                            egui::DragValue::new(&mut self.engine.smt_demo.timeout_ms)
                                .range(10..=5000),
                        );
                    });

                    ui.horizontal_wrapped(|ui| {
                        let prove_btn = egui::Button::new(
                            RichText::new("✅ Para Korunumunu Kanıtla ((a-amt)+(b+amt)==a+b)")
                                .strong()
                                .color(Color32::WHITE),
                        )
                        .fill(pal.accent_emerald);
                        if ui.add(prove_btn).clicked() {
                            self.engine.run_smt_money_conservation();
                        }

                        let cex_btn = egui::Button::new(
                            RichText::new("❌ Eksik Koşulla Karşı Örnek Bul (a - amt >= 0)")
                                .strong()
                                .color(Color32::WHITE),
                        )
                        .fill(pal.accent_red);
                        if ui.add(cex_btn).clicked() {
                            self.engine.run_smt_missing_precondition();
                        }
                    });

                    ui.label(
                        RichText::new(&self.engine.smt_demo.last_query_label)
                            .small()
                            .color(pal.text_muted),
                    );
                    match &self.engine.smt_demo.last_outcome {
                        Some(ProofOutcome::Proven {
                            proof_hash,
                            elapsed_us,
                        }) => {
                            ui.label(
                                RichText::new(format!(
                                    "Proven {{ proof_hash: {}, elapsed_us: {} }}",
                                    &proof_hash.to_hex()[..16],
                                    elapsed_us
                                ))
                                .monospace()
                                .color(pal.accent_emerald),
                            );
                        }
                        Some(ProofOutcome::Counterexample(model)) => {
                            let a_val = model.get("a").copied().unwrap_or(0);
                            let amt_val = model.get("amt").copied().unwrap_or(0);
                            ui.label(
                                RichText::new(format!(
                                    "Counterexample {{ a: {a_val}, amt: {amt_val} }} -> a - amt = {}",
                                    a_val - amt_val
                                ))
                                .monospace()
                                .color(pal.accent_red),
                            );
                        }
                        Some(ProofOutcome::Timeout) => {
                            ui.label(
                                RichText::new("Timeout")
                                    .monospace()
                                    .color(pal.accent_amber),
                            );
                        }
                        None => {
                            ui.label(
                                RichText::new(&self.engine.smt_demo.status)
                                    .small()
                                    .color(pal.text_muted),
                            );
                        }
                    }
                });

                ui.add_space(8.0);
                ui.label(
                    RichText::new(if is_tr {
                        "🚀 Tek Tıkla Evrensel Hedef Dışa Aktarımı (ahsare-llvm)"
                    } else {
                        "🚀 1-Click Universal Target Exporter (ahsare-llvm)"
                    })
                    .strong()
                    .size(16.0),
                );
                ui.add_space(4.0);

                pal.sub_card_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("LLVM Opt:");
                        ui.selectable_value(
                            &mut self.engine.llvm_export.opt_level,
                            LlvmOptLevel::LatencyO3,
                            "-O3 (Latency)",
                        );
                        ui.selectable_value(
                            &mut self.engine.llvm_export.opt_level,
                            LlvmOptLevel::EnergyOz,
                            "-Oz (Energy/Size)",
                        );
                    });

                    ui.horizontal_wrapped(|ui| {
                        let base_export = std::env::temp_dir().join("ahsare_studio_v1_exports");
                        if ui.button("📱 Android (Gradle/Kotlin)").clicked() {
                            let _ = self.engine.export_llvm_cross_target(
                                CrossTarget::AndroidGradle,
                                &base_export.join("android-gradle"),
                            );
                        }
                        if ui.button("🍎 iOS (SwiftUI)").clicked() {
                            let _ = self.engine.export_llvm_cross_target(
                                CrossTarget::IosSwiftUi,
                                &base_export.join("ios-swiftui"),
                            );
                        }
                        if ui.button("🌐 WebGPU+Wasm").clicked() {
                            let _ = self.engine.export_llvm_cross_target(
                                CrossTarget::WebGpuWasm,
                                &base_export.join("webgpu-wasm"),
                            );
                        }
                        if ui.button("🔌 Cortex-M4 MCU").clicked() {
                            let _ = self.engine.export_llvm_cross_target(
                                CrossTarget::EmbeddedCortexM,
                                &base_export.join("embedded-cortex-m"),
                            );
                        }
                        let elf_btn = egui::Button::new(
                            RichText::new("⚡ LLVM .ll Native ELF (-O3/-Oz)")
                                .strong()
                                .color(Color32::WHITE),
                        )
                        .fill(pal.accent_blue);
                        if ui.add(elf_btn).clicked() {
                            let opt = self.engine.llvm_export.opt_level;
                            let out_path = base_export.join("ahsare_llvm_native_elf");
                            let _ = self.engine.compile_llvm_native_elf(opt, &out_path);
                        }
                    });

                    if let Some(cross) = &self.engine.llvm_export.last_cross_report {
                        ui.label(
                            RichText::new(format!(
                                "[{}] {} dosya | {} bayt -> {}",
                                cross.target.label(),
                                cross.generated_files.len(),
                                cross.total_bytes,
                                cross.output_dir.display()
                            ))
                            .monospace()
                            .small()
                            .color(pal.accent_emerald),
                        );
                        ui.label(
                            RichText::new(format!("Dosyalar: {}", cross.generated_files.join(", ")))
                                .monospace()
                                .small()
                                .color(pal.text_primary),
                        );
                    }
                    if let Some(native) = &self.engine.llvm_export.last_native_report {
                        ui.label(
                            RichText::new(format!(
                                "ELF: {} | {} bayt | LLVM IR: {} bayt | çıktı: {}",
                                native.output_path.display(),
                                native.binary_size_bytes,
                                native.llvm_ir_bytes,
                                native.stdout_output.trim()
                            ))
                            .monospace()
                            .small()
                            .color(pal.accent_blue),
                        );
                    }
                    if let Some(err) = &self.engine.llvm_export.last_error {
                        ui.label(RichText::new(err).monospace().color(pal.accent_red));
                    }
                });

                ui.add_space(8.0);
                pal.sub_card_frame().show(ui, |ui| {
                    ui.label(
                        RichText::new(if is_tr {
                            "📦 Çok Dosyalı Proje, Lockfile & Test Koşucu (ahsare-workspace)"
                        } else {
                            "📦 Multi-File Workspace, Lockfile & Tests (ahsare-workspace)"
                        })
                        .strong(),
                    );
                    if ui.button("📦 Çok Dosyalı Proje & Lockfile Doğrula").clicked() {
                        let ws_dir = std::env::temp_dir().join("ahsare_studio_v1_workspace");
                        let _ = self.engine.run_workspace_project_check(&ws_dir);
                    }
                    if !self.engine.workspace_check.project_name.is_empty() {
                        ui.label(
                            RichText::new(format!(
                                "Proje: {} | Modül: {} | {} | Merkle: {}...",
                                self.engine.workspace_check.project_name,
                                self.engine.workspace_check.module_count,
                                self.engine.workspace_check.test_summary,
                                self.engine
                                    .workspace_check
                                    .merkle_root
                                    .chars()
                                    .take(16)
                                    .collect::<String>()
                            ))
                            .monospace()
                            .small()
                            .color(pal.accent_emerald),
                        );
                    } else if let Some(err) = &self.engine.workspace_check.last_error {
                        ui.label(RichText::new(err).monospace().color(pal.accent_red));
                    }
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

        let pal = self.palette();
        let is_tr = self.tr();
        self.render_top_bar(ctx, pal);

        if self.view_mode == StudioViewMode::LivingWorld && self.show_xray_drawer {
            egui::SidePanel::right("xray_code_drawer")
                .resizable(true)
                .default_width(400.0)
                .frame(
                    egui::Frame::none()
                        .fill(pal.card_bg)
                        .stroke(Stroke::new(1.0_f32, pal.card_border))
                        .inner_margin(egui::Margin::same(14.0)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(if is_tr {
                                "🦴 Kod Röntgeni (Canlı AST)"
                            } else {
                                "🦴 Code X-Ray (Live AST)"
                            })
                            .strong()
                            .size(16.0)
                            .color(pal.accent_blue),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("✕").clicked() {
                                self.show_xray_drawer = false;
                            }
                        });
                    });
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!(
                            "BLAKE3: {}",
                            self.engine.living_world.rule_fn_hash.to_hex()
                        ))
                        .monospace()
                        .small()
                        .color(pal.accent_emerald),
                    );
                    ui.add_space(8.0);
                    let mut xray_code = self
                        .engine
                        .living_world
                        .synthesize_xray_ahsare_code(self.engine.lang);
                    egui::ScrollArea::vertical()
                        .id_salt("xray_drawer_scroll")
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut xray_code)
                                    .font(egui::FontId::monospace(13.0))
                                    .desired_width(f32::INFINITY)
                                    .desired_rows(26)
                                    .interactive(false),
                            );
                        });
                });
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(pal.panel_bg)
                    .inner_margin(egui::Margin::same(if self.view_mode == StudioViewMode::LivingWorld {
                        12.0
                    } else {
                        16.0
                    })),
            )
            .show(ctx, |ui| match self.view_mode {
                StudioViewMode::AiBareMetal => {
                    ai_studio::draw_ai_bare_metal(
                        ui,
                        &mut self.engine.ai_bare_metal,
                        self.engine.lang,
                        self.dark_mode,
                    );
                }
                StudioViewMode::LivingWorld => {
                    living_world::draw_living_world(
                        ui,
                        &mut self.engine.living_world,
                        self.engine.lang,
                        self.dark_mode,
                    );
                }
                StudioViewMode::CodeEditor => {
                    egui::ScrollArea::vertical()
                        .id_salt("main_studio_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(if is_tr {
                                    "Solda sade Türkçe/İngilizce kodunu düzenle — sağda anında canlı çalışsın."
                                } else {
                                    "Edit simple Turkish or English code on the left — see it run live on the right."
                                })
                                .size(13.5)
                                .color(pal.text_muted),
                            );
                            ui.add_space(8.0);
                            self.render_scenario_freeform(ui, pal);
                        });
                }
                StudioViewMode::AdvancedLabs => {
                    egui::ScrollArea::vertical()
                        .id_salt("main_studio_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            self.render_guide_banner(ui, pal);
                            ui.add_space(8.0);

                            match self.engine.active_scenario {
                                StudioScenario::FreeformLiveIde => {
                                    self.render_scenario_freeform(ui, pal)
                                }
                                StudioScenario::LiveHotPatch => self.render_scenario_1(ui, pal),
                                StudioScenario::AiCegisAndTensor => self.render_scenario_2(ui, pal),
                                StudioScenario::SecurityAndPolyglot => {
                                    self.render_scenario_3(ui, pal)
                                }
                                StudioScenario::QuantumMeshAndBuild => {
                                    self.render_scenario_4(ui, pal)
                                }
                                StudioScenario::VisualDesignerAndTargets => {
                                    self.render_scenario_6(ui, pal)
                                }
                            }

                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(format!("Durum: {}", self.engine.status_banner))
                                    .monospace()
                                    .small()
                                    .color(pal.text_muted),
                            );
                        });
                }
            });
    }
}

fn apply_theme(ctx: &egui::Context, dark_mode: bool) {
    let pal = ThemePalette::from_dark(dark_mode);
    let mut visuals = if dark_mode {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };

    visuals.panel_fill = pal.panel_bg;
    visuals.window_fill = pal.card_bg;
    visuals.extreme_bg_color = pal.sub_card_bg;
    visuals.override_text_color = Some(pal.text_primary);
    visuals.selection.bg_fill = pal.accent_blue;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, pal.card_border);

    if dark_mode {
        visuals.widgets.inactive.bg_fill = Color32::from_rgb(30, 41, 59);
        visuals.widgets.hovered.bg_fill = Color32::from_rgb(51, 65, 85);
    } else {
        visuals.widgets.inactive.bg_fill = Color32::from_rgb(241, 245, 249);
        visuals.widgets.hovered.bg_fill = Color32::from_rgb(226, 232, 240);
    }

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(10.0, 8.0);
    style.spacing.button_padding = egui::vec2(10.0, 6.0);
    ctx.set_style(style);
}

fn send_quick_local_http(
    addr: std::net::SocketAddr,
    method: &str,
    path: &str,
) -> Result<String, std::io::Error> {
    let mut stream = std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(200))?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let req = format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    stream.write_all(req.as_bytes())?;
    stream.flush()?;
    let mut out = String::new();
    let _ = stream.read_to_string(&mut out);
    Ok(out)
}

fn scenario_guide(scenario: StudioScenario, lang: Lang) -> (&'static str, &'static str) {
    match (scenario, lang) {
        (StudioScenario::FreeformLiveIde, Lang::Tr) => (
            "Ne Yapıyor? -> Ne Dene?",
            "Sol kutuya doğrudan Türkçe veya İngilizce Ahsare kodu yaz! Değişikliklerin sağdaki canlı uygulamaya anında yansır, canlı sayacın sıfırlanmaz. İstersen tek tıkla gerçek HTTP sunucusu başlat veya tek dosya Web uygulaması (index.html) olarak dışa aktar.",
        ),
        (StudioScenario::FreeformLiveIde, Lang::En) => (
            "What It Does -> What To Try",
            "Write Turkish or English Ahsare code directly in the left box! Changes hot-reload into the live app on the right without resetting live state. Start a real HTTP server in one click or export as a standalone Web app (index.html).",
        ),
        (StudioScenario::LiveHotPatch, Lang::Tr) => (
            "Ne Yapıyor? -> Ne Dene?",
            "Burada kodun ikili AST olarak tutulur. Soldan işlemi değiştir (ör. Topla -> Çarp) veya fonksiyon adını değiştir: sağdaki canlı uygulama 1 milisaniyede güncellenir ama sayaç/geçmişin ASLA sıfırlanmaz!",
        ),
        (StudioScenario::LiveHotPatch, Lang::En) => (
            "What It Does -> What To Try",
            "Code lives as a binary AST here. Switch the op on the left (e.g. Add -> Multiply) or rename symbols: the live app hot-patches in <1 ms while your execution counter and history NEVER reset!",
        ),
        (StudioScenario::AiCegisAndTensor, Lang::Tr) => (
            "Ne Yapıyor? -> Ne Dene?",
            "Türkçe doğal dille ne hesaplamak istediğini yaz; Ahsare'nin CEGIS motoru adayları üretir, Z3/sözleşme ile kanıtlar, hatalı adayları eler ve canlı koda sıcak yama yapar. Sağda ise gerçek ters-mod otomatik türev (Tensor Autodiff) çalışır.",
        ),
        (StudioScenario::AiCegisAndTensor, Lang::En) => (
            "What It Does -> What To Try",
            "Describe what to compute in natural language; Ahsare's CEGIS engine generates candidates, proves contracts, prunes counterexamples, and hot-patches live JIT code. On the right, real reverse-mode Tensor Autodiff runs step-by-step.",
        ),
        (StudioScenario::SecurityAndPolyglot, Lang::Tr) => (
            "Ne Yapıyor? -> Ne Dene?",
            "Ahsare yetkisiz hiçbir kütüphaneye ağ/dosya izni vermez. Dış Python/npm paketlerini 'import foreign' kafesiyle test et, 'secret<T>' sızıntı engelini gör ve yerleşik LINQ sorgusunu dene.",
        ),
        (StudioScenario::SecurityAndPolyglot, Lang::En) => (
            "What It Does -> What To Try",
            "Ahsare denies unauthorized network/file access to foreign libraries. Test Python/npm imports inside the sandbox, verify secret<T> leak blocking, and try the built-in LINQ query engine & route matcher.",
        ),
        (StudioScenario::QuantumMeshAndBuild, Lang::Tr) => (
            "Ne Yapıyor? -> Ne Dene?",
            "Tek tıkla kuantum Bell durumu simüle et, küresel P2P ağında hain/hatalı düğümü yakala ve kodunu MLIR, LLVM IR, WebAssembly, C89, OpenQASM veya gerçek bir yerel ikili (.exe/ELF) olarak derle!",
        ),
        (StudioScenario::QuantumMeshAndBuild, Lang::En) => (
            "What It Does -> What To Try",
            "Simulate a quantum Bell state in one click, quarantine a Byzantine node in the planetary P2P mesh, and export to MLIR, LLVM IR, WebAssembly, C89, OpenQASM, or a real native executable!",
        ),
        (StudioScenario::VisualDesignerAndTargets, Lang::Tr) => (
            "Ne Yapıyor? -> Ne Dene?",
            "Görsel bloklarla uygulamanı tasarla ve tek tıkla Tab 1'e aktar; ahsare-smt ile para korunumunu kanıtla veya eksik koşulda karşı örnek bul; 3 eşli şifreli TCP P2P gossip çalıştır ve Android, iOS, WebGPU+Wasm, Cortex-M4 veya LLVM ELF üret!",
        ),
        (StudioScenario::VisualDesignerAndTargets, Lang::En) => (
            "What It Does -> What To Try",
            "Build your UI with visual blocks and transfer it to Tab 1 in one click; prove money conservation or find counterexamples with ahsare-smt; run 3-peer encrypted TCP gossip; and export to Android, iOS, WebGPU+Wasm, Cortex-M4, or native LLVM ELF!",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::StudioViewMode;

    #[test]
    fn default_startup_view_mode_is_ai_bare_metal() {
        assert_eq!(StudioViewMode::default(), StudioViewMode::AiBareMetal);
    }
}
