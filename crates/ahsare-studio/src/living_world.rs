//! Interactive 2D Tangible Living-World Canvas & X-Ray PBE Rule Engine for Ahsare Studio.

use ahsare_ast::NodeHash;
use ahsare_pbe::{project_futures, ExamplePair, FutureBranch, InferredRule, PbeSynthesizer};
use ahsare_projection::{project_clean_code, Lang};
use eframe::egui::epaint::CubicBezierShape;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};

const ACTION_CARD_SIZE: Vec2 = Vec2::new(236.0, 124.0);
const VAULT_CARD_SIZE: Vec2 = Vec2::new(280.0, 224.0);
const RULE_CARD_WIDTH: f32 = 324.0;
const RULE_CARD_HEIGHT_FRONT: f32 = 224.0;
const RULE_CARD_HEIGHT_BACK: f32 = 292.0;

/// Interactive draggable action card on the Living-World canvas.
#[derive(Clone, Debug, PartialEq)]
pub struct ActionCard {
    /// Stable unique identifier used for `egui::Id`.
    pub id: usize,
    /// Display title shown in the card header.
    pub title: String,
    /// Signed USD delta applied to the vault when triggered.
    pub delta_usd: i64,
    /// Top-left position relative to the canvas origin.
    pub pos: egui::Pos2,
    /// Number of times this card successfully pulsed into the vault.
    pub pulse_count: u64,
}

/// Animated energy pulse traveling along a Bezier cable from an action card to the vault.
#[derive(Clone, Debug, PartialEq)]
pub struct CablePulse {
    /// Index into [`LivingWorldState::action_cards`] where the pulse originates.
    pub from_card_idx: usize,
    /// Normalized curve progress in `0.0..=1.0`.
    pub progress: f32,
    /// Pulse orb and tag accent color.
    pub color: egui::Color32,
    /// Floating delta label displayed next to the traveling orb (e.g., `"+12 USD"`).
    pub label: String,
}

/// Immutable point-in-time snapshot recorded on the Living-World timeline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimelineSnapshot {
    /// Zero-based step index.
    pub step: usize,
    /// Short label describing the action that produced this state.
    pub label: String,
    /// Recorded gross vault balance in USD.
    pub gross_usd: i64,
    /// Recorded cumulative order count.
    pub order_count: usize,
}

/// Self-contained headless-testable state for the Tangible Living-World canvas.
#[derive(Clone, Debug)]
pub struct LivingWorldState {
    /// Interactive action cards placed on the canvas.
    pub action_cards: Vec<ActionCard>,
    /// Draft title for the "+ Yeni Nesne Oluştur" card creator.
    pub new_card_title: String,
    /// Draft signed USD delta for the "+ Yeni Nesne Oluştur" card creator.
    pub new_card_delta: i64,
    /// Active animated pulses traveling along Bezier cables.
    pub pulses: Vec<CablePulse>,
    /// Current gross USD stored in the tangible vault.
    pub gross_usd: i64,
    /// Total accepted orders processed by the vault.
    pub order_count: usize,
    /// Daily target in net USD used for progress and future projections.
    pub goal_usd: i64,
    /// Top-left position of the Vault card relative to the canvas origin.
    pub vault_pos: egui::Pos2,
    /// Normalized red shield flash intensity (`0.0..=1.0`) when an invariant blocks a mutation.
    pub shield_flash: f32,
    /// Most recent invariant-shield warning message.
    pub last_shield_msg: String,
    /// Top-left position of the X-Ray Rule card relative to the canvas origin.
    pub rule_pos: egui::Pos2,
    /// Whether the X-Ray Rule card is flipped to show editable PBE examples.
    pub rule_flipped: bool,
    /// Observed `(input, output)` examples driving [`PbeSynthesizer`].
    pub examples: Vec<ExamplePair>,
    /// Latest successfully synthesized pricing/discount rule.
    pub inferred_rule: InferredRule,
    /// Diagnostic message if current examples admit no consistent rule.
    pub rule_error: Option<String>,
    /// BLAKE3 semantic hash of `inferred_rule.to_ahsare_fn("canli_kural")`.
    pub rule_fn_hash: NodeHash,
    /// Clickable history of past vault snapshots.
    pub timeline: Vec<TimelineSnapshot>,
    /// Currently selected timeline step index.
    pub active_step: usize,
    /// Monotonic counter used to assign unique `ActionCard::id` values.
    next_card_id: usize,
}

impl Default for LivingWorldState {
    fn default() -> Self {
        Self::new()
    }
}

impl LivingWorldState {
    /// Creates the default Living-World state with Coffee (+12 USD), Croissant (+5 USD),
    /// an initial 10% PBE discount rule (`100 -> 90`, `200 -> 180`), and step 0 snapshot.
    pub fn new() -> Self {
        let examples = vec![
            ExamplePair {
                input: 100,
                output: 90,
            },
            ExamplePair {
                input: 200,
                output: 180,
            },
        ];
        let inferred_rule = PbeSynthesizer::infer_rule(&examples)
            .expect("default 10% discount PBE examples must always synthesize");
        let rule_fn_hash = inferred_rule.to_ahsare_fn("canli_kural").semantic_hash();

        Self {
            action_cards: vec![
                ActionCard {
                    id: 0,
                    title: "☕ Kahve Ekle (+12 USD)".to_string(),
                    delta_usd: 12,
                    pos: egui::pos2(36.0, 44.0),
                    pulse_count: 0,
                },
                ActionCard {
                    id: 1,
                    title: "🥐 Kruvasan (+5 USD)".to_string(),
                    delta_usd: 5,
                    pos: egui::pos2(36.0, 206.0),
                    pulse_count: 0,
                },
            ],
            new_card_title: "🍰 Cheesecake (+8 USD)".to_string(),
            new_card_delta: 8,
            pulses: Vec::new(),
            gross_usd: 0,
            order_count: 0,
            goal_usd: 200,
            vault_pos: egui::pos2(370.0, 80.0),
            shield_flash: 0.0,
            last_shield_msg: String::new(),
            rule_pos: egui::pos2(730.0, 64.0),
            rule_flipped: false,
            examples,
            inferred_rule,
            rule_error: None,
            rule_fn_hash,
            timeline: vec![TimelineSnapshot {
                step: 0,
                label: "Başlangıç".to_string(),
                gross_usd: 0,
                order_count: 0,
            }],
            active_step: 0,
            next_card_id: 2,
        }
    }

    /// Re-runs [`PbeSynthesizer::infer_rule`] over `self.examples`, updating `inferred_rule`
    /// and `rule_fn_hash` on success or recording `rule_error` on failure.
    pub fn infer_from_examples(&mut self) {
        match PbeSynthesizer::infer_rule(&self.examples) {
            Ok(rule) => {
                self.inferred_rule = rule;
                self.rule_fn_hash = rule.to_ahsare_fn("canli_kural").semantic_hash();
                self.rule_error = None;
            }
            Err(err) => {
                self.rule_error = Some(format!("{err}"));
            }
        }
    }

    /// Replaces the first two PBE examples and immediately re-infers the live rule.
    pub fn apply_example_preset(&mut self, first: ExamplePair, second: ExamplePair) {
        self.examples = vec![first, second];
        self.infer_from_examples();
    }

    /// Creates a new [`ActionCard`] on the canvas from `new_card_title` and `new_card_delta`.
    pub fn create_action_card(&mut self) {
        let delta = self.new_card_delta;
        let trimmed = self.new_card_title.trim();
        let title = if trimmed.is_empty() {
            format!("✨ Yeni Nesne ({delta:+} USD)")
        } else {
            trimmed.to_string()
        };

        let idx = self.action_cards.len();
        let col = (idx / 3) as f32;
        let row = (idx % 3) as f32;
        let id = self.next_card_id;
        self.next_card_id += 1;

        self.action_cards.push(ActionCard {
            id,
            title,
            delta_usd: delta,
            pos: egui::pos2(36.0 + col * 28.0, 44.0 + row * 154.0),
            pulse_count: 0,
        });
    }

    /// Triggers the action card at `card_idx`, enforcing the `Kasa >= 0 USD` invariant.
    ///
    /// If `gross_usd + delta < 0`, the mutation is blocked, `shield_flash` is set to `1.0`,
    /// and `last_shield_msg` explains the invariant violation. Otherwise `gross_usd` and
    /// `order_count` update, a [`CablePulse`] spawns, and a [`TimelineSnapshot`] is recorded.
    pub fn trigger_action(&mut self, card_idx: usize) {
        let Some(card) = self.action_cards.get(card_idx).cloned() else {
            return;
        };

        let next_gross = self.gross_usd.saturating_add(card.delta_usd);
        if next_gross < 0 {
            self.shield_flash = 1.0;
            self.last_shield_msg =
                "🛡️ Değişmez Kural Engelledi: Kasa 0 USD altına inemez!".to_string();
            return;
        }

        if self.active_step + 1 < self.timeline.len() {
            self.timeline.truncate(self.active_step + 1);
        }

        self.gross_usd = next_gross;
        self.order_count += 1;
        self.action_cards[card_idx].pulse_count += 1;
        self.last_shield_msg.clear();

        let color = if card.delta_usd >= 0 {
            Color32::from_rgb(16, 185, 129)
        } else {
            Color32::from_rgb(245, 158, 11)
        };
        self.pulses.push(CablePulse {
            from_card_idx: card_idx,
            progress: 0.0,
            color,
            label: format!("{:+} USD", card.delta_usd),
        });

        let step = self.timeline.len();
        self.timeline.push(TimelineSnapshot {
            step,
            label: compact_card_label(&card.title, card.delta_usd),
            gross_usd: self.gross_usd,
            order_count: self.order_count,
        });
        self.active_step = step;
    }

    /// Simulates an illegal `-500 USD` drain (or `-(gross_usd + 500)` if vault >= 500)
    /// and demonstrates physical blocking by the `Kasa >= 0 USD` invariant shield.
    pub fn test_illegal_drain(&mut self) {
        let drain = if self.gross_usd >= 500 {
            -(self.gross_usd + 500)
        } else {
            -500
        };
        if self.gross_usd.saturating_add(drain) < 0 {
            self.shield_flash = 1.0;
            self.last_shield_msg =
                "🛡️ Değişmez Kural Engelledi: Kasa 0 USD altına inemez!".to_string();
        }
    }

    /// Rewinds `gross_usd` and `order_count` immediately to `timeline[idx]`.
    pub fn rewind_to_step(&mut self, idx: usize) -> bool {
        let Some(snap) = self.timeline.get(idx).cloned() else {
            return false;
        };
        self.gross_usd = snap.gross_usd;
        self.order_count = snap.order_count;
        self.active_step = idx;
        self.shield_flash = 0.0;
        self.last_shield_msg.clear();
        true
    }

    /// Evaluates the live PBE rule on the current `gross_usd`.
    pub fn net_usd(&self) -> i64 {
        self.inferred_rule.apply(self.gross_usd)
    }

    /// Projects 3 candidate future coffee-sales branches via `ahsare_pbe::project_futures`.
    pub fn futures(&self) -> Vec<FutureBranch> {
        project_futures(
            self.gross_usd,
            &self.inferred_rule,
            self.goal_usd,
            &[("+3 Kahve", 36), ("+10 Kahve", 120), ("+20 Kahve", 240)],
        )
    }

    /// Advances active cable pulses and decays the invariant-shield red flash.
    pub fn advance_animations(&mut self, dt: f32) {
        let clamped_dt = dt.clamp(0.0, 0.1);
        for pulse in &mut self.pulses {
            pulse.progress += clamped_dt * 1.45;
        }
        self.pulses.retain(|p| p.progress < 1.0);
        if self.shield_flash > 0.0 {
            self.shield_flash = (self.shield_flash - clamped_dt * 0.85).max(0.0);
        }
    }

    /// Synthesizes a clean bilingual Ahsare representation of the live canvas,
    /// inferred PBE rule AST, invariant shield, and BLAKE3 semantic hash.
    pub fn synthesize_xray_ahsare_code(&self, lang: Lang) -> String {
        let rule_fn = self.inferred_rule.to_ahsare_fn("canli_kural");
        let projected_rule = project_clean_code(&rule_fn, lang);
        let hash_hex = self.rule_fn_hash.to_hex();
        let net = self.net_usd();

        match lang {
            Lang::Tr => {
                let mut actions_src = String::new();
                for card in &self.action_cards {
                    let sign = if card.delta_usd >= 0 { "+" } else { "-" };
                    let abs_val = card.delta_usd.unsigned_abs();
                    actions_src.push_str(&format!(
                        "    düğme \"{}\": kasa {}= {} USD; siparis += 1\n",
                        card.title, sign, abs_val
                    ));
                }
                format!(
                    "// 🦴 Canlı Dünya — Otomatik Sentezlenen Ahsare AST & BLAKE3\n\
// Öğrenilen Kural: {}\n\
// BLAKE3 NodeHash: {hash_hex}\n\n\
sayfa \"✨ Canlı Dünya Kasası\":\n\
    kasa = {} USD\n\
    siparis = {}\n\
    hedef = {} USD\n\
    değişmez kasa >= 0 USD\n\n\
    net = canli_kural(kasa) // -> {net} USD\n\
{actions_src}\n\
// Öğrenilen Saf PBE İşlevi (Cranelift JIT Uyumlu):\n\
{projected_rule}",
                    self.inferred_rule.describe_tr(),
                    self.gross_usd,
                    self.order_count,
                    self.goal_usd,
                )
            }
            Lang::En => {
                let mut actions_src = String::new();
                for card in &self.action_cards {
                    let sign = if card.delta_usd >= 0 { "+" } else { "-" };
                    let abs_val = card.delta_usd.unsigned_abs();
                    actions_src.push_str(&format!(
                        "    button \"{}\": vault {}= {} USD; orders += 1\n",
                        card.title, sign, abs_val
                    ));
                }
                format!(
                    "// 🦴 Living World — Auto-Synthesized Ahsare AST & BLAKE3\n\
// Inferred Rule: {}\n\
// BLAKE3 NodeHash: {hash_hex}\n\n\
page \"✨ Living World Vault\":\n\
    vault = {} USD\n\
    orders = {}\n\
    goal = {} USD\n\
    invariant vault >= 0 USD\n\n\
    net = canli_kural(vault) // -> {net} USD\n\
{actions_src}\n\
// Learned Pure PBE Function (Cranelift JIT Ready):\n\
{projected_rule}",
                    self.inferred_rule.describe_en(),
                    self.gross_usd,
                    self.order_count,
                    self.goal_usd,
                )
            }
        }
    }
}

/// Renders the interactive 2D Living-World dot-grid canvas, Bezier cables,
/// animated pulse orbs, draggable cards, and bottom Multi-Timeline & Futures strip.
pub fn draw_living_world(
    ui: &mut egui::Ui,
    state: &mut LivingWorldState,
    lang: Lang,
    dark_mode: bool,
) {
    let dt = ui.input(|i| i.stable_dt);
    state.advance_animations(dt);
    if !state.pulses.is_empty() || state.shield_flash > 0.0 {
        ui.ctx().request_repaint();
    }

    let is_tr = lang == Lang::Tr;
    let pal = LivingPalette::from_dark(dark_mode);

    // Top compact creator & shield-test bar
    egui::Frame::none()
        .fill(pal.bar_bg)
        .stroke(Stroke::new(1.0_f32, pal.card_border))
        .rounding(10.0)
        .inner_margin(egui::Margin::symmetric(12.0, 8.0))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(if is_tr { "Nesne:" } else { "Object:" })
                        .small()
                        .strong()
                        .color(pal.text_muted),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut state.new_card_title)
                        .desired_width(168.0)
                        .hint_text(if is_tr {
                            "Kart adı..."
                        } else {
                            "Card title..."
                        }),
                );
                ui.add(
                    egui::DragValue::new(&mut state.new_card_delta)
                        .speed(1)
                        .range(-500..=5000)
                        .suffix(" USD"),
                );
                let create_btn = egui::Button::new(
                    RichText::new(if is_tr {
                        "+ Yeni Nesne Oluştur"
                    } else {
                        "+ Create New Object"
                    })
                    .strong()
                    .color(Color32::WHITE),
                )
                .fill(pal.accent_blue);
                if ui.add(create_btn).clicked() {
                    state.create_action_card();
                }

                ui.separator();

                let drain_btn = egui::Button::new(
                    RichText::new(if is_tr {
                        "🛡️ Yasadışı Çekim Testi (-500 USD)"
                    } else {
                        "🛡️ Test Illegal Drain (-500 USD)"
                    })
                    .strong()
                    .color(pal.accent_red),
                );
                if ui.add(drain_btn).clicked() {
                    state.test_illegal_drain();
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!(
                            "{}: {} USD",
                            if is_tr { "Hedef" } else { "Goal" },
                            state.goal_usd
                        ))
                        .small()
                        .strong()
                        .color(pal.accent_emerald),
                    );
                });
            });
        });

    ui.add_space(8.0);

    // Reserve bottom strip height so canvas fills all remaining middle space cleanly
    let strip_height = 148.0;
    let avail = ui.available_size();
    let canvas_height = (avail.y - strip_height - 10.0).max(340.0);
    let (canvas_rect, _canvas_resp) = ui.allocate_exact_size(
        Vec2::new(avail.x.max(480.0), canvas_height),
        Sense::hover(),
    );

    // Paint dot-grid canvas background + Bezier cables + animated pulses
    paint_canvas_backdrop_and_cables(ui, canvas_rect, state, &pal);

    // Draggable Action Cards
    let mut trigger_idx: Option<usize> = None;
    let mut remove_idx: Option<usize> = None;
    let card_count = state.action_cards.len();
    for idx in 0..card_count {
        clamp_pos_in_canvas(&mut state.action_cards[idx].pos, canvas_rect, ACTION_CARD_SIZE);
        let card = state.action_cards[idx].clone();
        let screen_pos = canvas_rect.min + card.pos.to_vec2();
        let mut drag_delta = Vec2::ZERO;

        egui::Area::new(egui::Id::new(("living_world_action_card", card.id)))
            .fixed_pos(screen_pos)
            .order(egui::Order::Middle)
            .constrain_to(canvas_rect)
            .show(ui.ctx(), |ui| {
                egui::Frame::none()
                    .fill(pal.card_bg)
                    .stroke(Stroke::new(1.2_f32, pal.card_border))
                    .rounding(12.0)
                    .inner_margin(egui::Margin::same(10.0))
                    .shadow(card_shadow(dark_mode))
                    .show(ui, |ui| {
                        ui.set_width(ACTION_CARD_SIZE.x - 20.0);
                        drag_delta = render_drag_header(
                            ui,
                            egui::Id::new(("lw_action_drag", card.id)),
                            &card.title,
                            &format!("⚡ {}", card.pulse_count),
                            pal.accent_blue,
                            &pal,
                        );
                        ui.add_space(6.0);

                        ui.horizontal(|ui| {
                            let delta_color = if card.delta_usd >= 0 {
                                pal.accent_emerald
                            } else {
                                pal.accent_amber
                            };
                            egui::Frame::none()
                                .fill(pal.sub_card_bg)
                                .stroke(Stroke::new(1.0_f32, delta_color))
                                .rounding(8.0)
                                .inner_margin(egui::Margin::symmetric(8.0, 3.0))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(format!("{:+} USD", card.delta_usd))
                                            .strong()
                                            .monospace()
                                            .size(12.5)
                                            .color(delta_color),
                                    );
                                });

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if card_count > 1 && ui.small_button("✕").clicked() {
                                        remove_idx = Some(idx);
                                    }
                                },
                            );
                        });

                        ui.add_space(6.0);
                        let trigger_btn = egui::Button::new(
                            RichText::new(if is_tr {
                                "⚡ Tetikle -> Kasa"
                            } else {
                                "⚡ Trigger -> Vault"
                            })
                            .strong()
                            .color(Color32::WHITE),
                        )
                        .fill(if card.delta_usd >= 0 {
                            pal.accent_emerald
                        } else {
                            pal.accent_amber
                        })
                        .min_size(Vec2::new(ACTION_CARD_SIZE.x - 22.0, 28.0));
                        if ui.add(trigger_btn).clicked() {
                            trigger_idx = Some(idx);
                        }
                    });
            });

        if drag_delta != Vec2::ZERO {
            state.action_cards[idx].pos += drag_delta;
            clamp_pos_in_canvas(&mut state.action_cards[idx].pos, canvas_rect, ACTION_CARD_SIZE);
        }
    }

    if let Some(idx) = remove_idx {
        state.action_cards.remove(idx);
        state.pulses.clear();
    }
    if let Some(idx) = trigger_idx {
        state.trigger_action(idx);
    }

    // Draggable Vault Card
    clamp_pos_in_canvas(&mut state.vault_pos, canvas_rect, VAULT_CARD_SIZE);
    let vault_screen_pos = canvas_rect.min + state.vault_pos.to_vec2();
    let mut vault_drag = Vec2::ZERO;
    let vault_border_color = lerp_color(
        pal.accent_blue,
        pal.accent_red,
        state.shield_flash.clamp(0.0, 1.0),
    );
    let vault_border_width = 1.4 + state.shield_flash * 2.2;
    let net_usd = state.net_usd();

    egui::Area::new(egui::Id::new("living_world_vault_card"))
        .fixed_pos(vault_screen_pos)
        .order(egui::Order::Middle)
        .constrain_to(canvas_rect)
        .show(ui.ctx(), |ui| {
            egui::Frame::none()
                .fill(pal.card_bg)
                .stroke(Stroke::new(vault_border_width, vault_border_color))
                .rounding(14.0)
                .inner_margin(egui::Margin::same(12.0))
                .shadow(card_shadow(dark_mode))
                .show(ui, |ui| {
                    ui.set_width(VAULT_CARD_SIZE.x - 24.0);
                    vault_drag = render_drag_header(
                        ui,
                        egui::Id::new("lw_vault_drag"),
                        if is_tr {
                            "🏦 Canlı Kasa (Vault)"
                        } else {
                            "🏦 Live Vault"
                        },
                        if state.shield_flash > 0.05 {
                            "🛡️ BLOK!"
                        } else {
                            "🛡️ >= 0"
                        },
                        if state.shield_flash > 0.05 {
                            pal.accent_red
                        } else {
                            pal.accent_emerald
                        },
                        &pal,
                    );
                    ui.add_space(8.0);

                    ui.columns(2, |cols| {
                        cols[0].vertical(|ui| {
                            ui.label(
                                RichText::new(if is_tr { "Brüt Kasa" } else { "Gross" })
                                    .small()
                                    .color(pal.text_muted),
                            );
                            ui.label(
                                RichText::new(format!("{} USD", state.gross_usd))
                                    .strong()
                                    .size(20.0)
                                    .color(pal.text_primary),
                            );
                        });
                        cols[1].vertical(|ui| {
                            ui.label(
                                RichText::new(if is_tr { "Net (Kural)" } else { "Net (Rule)" })
                                    .small()
                                    .color(pal.text_muted),
                            );
                            ui.label(
                                RichText::new(format!("{net_usd} USD"))
                                    .strong()
                                    .size(20.0)
                                    .color(pal.accent_emerald),
                            );
                        });
                    });

                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(if is_tr {
                                format!("Sipariş: {}", state.order_count)
                            } else {
                                format!("Orders: {}", state.order_count)
                            })
                            .strong()
                            .size(12.5)
                            .color(pal.accent_blue),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(if is_tr {
                                    "Değişmez: Kasa >= 0 USD"
                                } else {
                                    "Invariant: Vault >= 0 USD"
                                })
                                .small()
                                .color(pal.text_muted),
                            );
                        });
                    });

                    ui.add_space(6.0);
                    let frac = if state.goal_usd > 0 {
                        (net_usd as f32 / state.goal_usd as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    ui.add(
                        egui::ProgressBar::new(frac)
                            .text(format!("{net_usd} / {} USD", state.goal_usd)),
                    );

                    if !state.last_shield_msg.is_empty() {
                        ui.add_space(6.0);
                        egui::Frame::none()
                            .fill(pal.shield_bg)
                            .stroke(Stroke::new(1.0_f32, pal.accent_red))
                            .rounding(8.0)
                            .inner_margin(egui::Margin::symmetric(8.0, 5.0))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(&state.last_shield_msg)
                                        .small()
                                        .strong()
                                        .color(pal.accent_red),
                                );
                            });
                    }
                });
        });

    if vault_drag != Vec2::ZERO {
        state.vault_pos += vault_drag;
        clamp_pos_in_canvas(&mut state.vault_pos, canvas_rect, VAULT_CARD_SIZE);
    }

    // Draggable X-Ray Flippable PBE Rule Card
    let rule_size = Vec2::new(
        RULE_CARD_WIDTH,
        if state.rule_flipped {
            RULE_CARD_HEIGHT_BACK
        } else {
            RULE_CARD_HEIGHT_FRONT
        },
    );
    clamp_pos_in_canvas(&mut state.rule_pos, canvas_rect, rule_size);
    let rule_screen_pos = canvas_rect.min + state.rule_pos.to_vec2();
    let mut rule_drag = Vec2::ZERO;

    egui::Area::new(egui::Id::new("living_world_rule_card"))
        .fixed_pos(rule_screen_pos)
        .order(egui::Order::Middle)
        .constrain_to(canvas_rect)
        .show(ui.ctx(), |ui| {
            let border = if state.rule_error.is_some() {
                pal.accent_red
            } else if state.rule_flipped {
                pal.accent_amber
            } else {
                pal.accent_emerald
            };
            egui::Frame::none()
                .fill(pal.card_bg)
                .stroke(Stroke::new(1.4_f32, border))
                .rounding(14.0)
                .inner_margin(egui::Margin::same(12.0))
                .shadow(card_shadow(dark_mode))
                .show(ui, |ui| {
                    ui.set_width(RULE_CARD_WIDTH - 24.0);
                    let header_title = if state.rule_flipped {
                        if is_tr {
                            "🔬 X-Ray: Örneklerden Kural Öğren"
                        } else {
                            "🔬 X-Ray: Learn Rule from Examples"
                        }
                    } else if is_tr {
                        "🧠 Canlı Kural (PBE)"
                    } else {
                        "🧠 Live Rule (PBE)"
                    };
                    rule_drag = render_drag_header(
                        ui,
                        egui::Id::new("lw_rule_drag"),
                        header_title,
                        if state.rule_flipped { "X-RAY" } else { "PBE" },
                        border,
                        &pal,
                    );
                    ui.add_space(8.0);

                    if !state.rule_flipped {
                        let rule_desc = if is_tr {
                            state.inferred_rule.describe_tr()
                        } else {
                            state.inferred_rule.describe_en()
                        };
                        egui::Frame::none()
                            .fill(pal.sub_card_bg)
                            .stroke(Stroke::new(1.0_f32, pal.card_border))
                            .rounding(8.0)
                            .inner_margin(egui::Margin::same(8.0))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(
                                    RichText::new(rule_desc)
                                        .strong()
                                        .size(13.5)
                                        .color(pal.accent_emerald),
                                );
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(format!(
                                        "Net({} USD) = {} USD",
                                        state.gross_usd, net_usd
                                    ))
                                    .monospace()
                                    .size(12.5)
                                    .color(pal.text_primary),
                                );
                            });

                        ui.add_space(6.0);
                        let short_hash = &state.rule_fn_hash.to_hex()[..12];
                        ui.label(
                            RichText::new(format!("AST BLAKE3: {short_hash}"))
                                .monospace()
                                .small()
                                .color(pal.text_muted),
                        );

                        ui.add_space(8.0);
                        let flip_btn = egui::Button::new(
                            RichText::new(if is_tr {
                                "🔍 Ters Çevir (X-Ray)"
                            } else {
                                "🔍 Flip (X-Ray)"
                            })
                            .strong()
                            .color(Color32::WHITE),
                        )
                        .fill(pal.accent_blue)
                        .min_size(Vec2::new(RULE_CARD_WIDTH - 26.0, 28.0));
                        if ui.add(flip_btn).clicked() {
                            state.rule_flipped = true;
                        }
                    } else {
                        // Back face: Editable Example 1 & Example 2 + quick preset chips
                        let mut changed = false;
                        if state.examples.len() < 2 {
                            state.examples.resize(
                                2,
                                ExamplePair {
                                    input: 100,
                                    output: 90,
                                },
                            );
                        }
                        for idx in 0..2 {
                            let label = if is_tr {
                                format!("Örnek {}:", idx + 1)
                            } else {
                                format!("Example {}:", idx + 1)
                            };
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(label).small().strong());
                                changed |= ui
                                    .add(
                                        egui::DragValue::new(&mut state.examples[idx].input)
                                            .speed(1)
                                            .prefix(if is_tr { "Girdi: " } else { "In: " }),
                                    )
                                    .changed();
                                ui.label("→");
                                changed |= ui
                                    .add(
                                        egui::DragValue::new(&mut state.examples[idx].output)
                                            .speed(1)
                                            .prefix(if is_tr { "Çıktı: " } else { "Out: " }),
                                    )
                                    .changed();
                            });
                        }
                        if changed {
                            state.infer_from_examples();
                        }

                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .small_button(if is_tr {
                                    "%10 İndirim"
                                } else {
                                    "10% Discount"
                                })
                                .clicked()
                            {
                                state.apply_example_preset(
                                    ExamplePair {
                                        input: 100,
                                        output: 90,
                                    },
                                    ExamplePair {
                                        input: 200,
                                        output: 180,
                                    },
                                );
                            }
                            if ui
                                .small_button(if is_tr {
                                    "50+ USD'ye 10 USD"
                                } else {
                                    "10 off 50+"
                                })
                                .clicked()
                            {
                                state.apply_example_preset(
                                    ExamplePair {
                                        input: 40,
                                        output: 40,
                                    },
                                    ExamplePair {
                                        input: 100,
                                        output: 90,
                                    },
                                );
                            }
                            if ui.small_button("+5 USD Bonus").clicked() {
                                state.apply_example_preset(
                                    ExamplePair {
                                        input: 10,
                                        output: 15,
                                    },
                                    ExamplePair {
                                        input: 20,
                                        output: 25,
                                    },
                                );
                            }
                        });

                        ui.add_space(4.0);
                        if let Some(err) = &state.rule_error {
                            ui.label(
                                RichText::new(format!("⚠ {err}"))
                                    .small()
                                    .color(pal.accent_red),
                            );
                        } else {
                            let desc = if is_tr {
                                state.inferred_rule.describe_tr()
                            } else {
                                state.inferred_rule.describe_en()
                            };
                            ui.label(
                                RichText::new(format!("✓ {desc}"))
                                    .small()
                                    .strong()
                                    .color(pal.accent_emerald),
                            );
                        }

                        ui.add_space(6.0);
                        let front_btn = egui::Button::new(
                            RichText::new(if is_tr {
                                "↩ Ön Yüz"
                            } else {
                                "↩ Front"
                            })
                            .strong()
                            .color(Color32::WHITE),
                        )
                        .fill(pal.accent_amber)
                        .min_size(Vec2::new(RULE_CARD_WIDTH - 26.0, 26.0));
                        if ui.add(front_btn).clicked() {
                            state.rule_flipped = false;
                        }
                    }
                });
        });

    if rule_drag != Vec2::ZERO {
        state.rule_pos += rule_drag;
        clamp_pos_in_canvas(&mut state.rule_pos, canvas_rect, rule_size);
    }

    ui.add_space(8.0);

    // Bottom Multi-Timeline & Futures Strip
    render_bottom_timeline_and_futures(ui, state, is_tr, &pal);
}

fn paint_canvas_backdrop_and_cables(
    ui: &egui::Ui,
    canvas_rect: Rect,
    state: &LivingWorldState,
    pal: &LivingPalette,
) {
    let painter = ui.painter_at(canvas_rect);
    painter.rect_filled(canvas_rect, 12.0, pal.canvas_bg);
    painter.rect_stroke(canvas_rect, 12.0, Stroke::new(1.0_f32, pal.card_border));

    // Crisp dot-grid pattern
    let spacing = 24.0;
    let mut y = canvas_rect.top() + 14.0;
    while y < canvas_rect.bottom() - 8.0 {
        let mut x = canvas_rect.left() + 14.0;
        while x < canvas_rect.right() - 8.0 {
            painter.circle_filled(Pos2::new(x, y), 1.25, pal.grid_dot);
            x += spacing;
        }
        y += spacing;
    }

    let vault_left = canvas_rect.min + state.vault_pos.to_vec2() + Vec2::new(0.0, VAULT_CARD_SIZE.y * 0.5);
    let vault_right = canvas_rect.min
        + state.vault_pos.to_vec2()
        + Vec2::new(VAULT_CARD_SIZE.x, VAULT_CARD_SIZE.y * 0.5);
    let rule_h = if state.rule_flipped {
        RULE_CARD_HEIGHT_BACK
    } else {
        RULE_CARD_HEIGHT_FRONT
    };
    let rule_left = canvas_rect.min + state.rule_pos.to_vec2() + Vec2::new(0.0, rule_h * 0.5);

    // Draw Action -> Vault Bezier cables
    let mut action_curves = Vec::with_capacity(state.action_cards.len());
    for (idx, card) in state.action_cards.iter().enumerate() {
        let start = canvas_rect.min
            + card.pos.to_vec2()
            + Vec2::new(ACTION_CARD_SIZE.x, ACTION_CARD_SIZE.y * 0.5);
        let pts = bezier_control_points(start, vault_left);
        let has_pulse = state.pulses.iter().any(|p| p.from_card_idx == idx);
        let cable_color = if has_pulse {
            pal.accent_emerald
        } else {
            pal.cable_idle
        };
        painter.add(CubicBezierShape::from_points_stroke(
            pts,
            false,
            Color32::TRANSPARENT,
            Stroke::new(5.5_f32, cable_color.linear_multiply(0.22)),
        ));
        painter.add(CubicBezierShape::from_points_stroke(
            pts,
            false,
            Color32::TRANSPARENT,
            Stroke::new(2.2_f32, cable_color),
        ));
        painter.circle_filled(start, 4.0, cable_color);
        painter.circle_filled(vault_left, 4.5, pal.accent_blue);
        action_curves.push(pts);
    }

    // Draw Vault -> Rule Bezier cable
    let vr_pts = bezier_control_points(vault_right, rule_left);
    let vr_color = if state.rule_error.is_some() {
        pal.accent_red
    } else {
        pal.accent_blue
    };
    painter.add(CubicBezierShape::from_points_stroke(
        vr_pts,
        false,
        Color32::TRANSPARENT,
        Stroke::new(5.5_f32, vr_color.linear_multiply(0.20)),
    ));
    painter.add(CubicBezierShape::from_points_stroke(
        vr_pts,
        false,
        Color32::TRANSPARENT,
        Stroke::new(2.2_f32, vr_color),
    ));
    painter.circle_filled(vault_right, 4.5, vr_color);
    painter.circle_filled(rule_left, 4.5, vr_color);

    // Draw glowing animated CablePulse orbs & floating tags
    for pulse in &state.pulses {
        let Some(pts) = action_curves.get(pulse.from_card_idx) else {
            continue;
        };
        let t = pulse.progress.clamp(0.0, 1.0);
        let pos = eval_cubic_bezier(*pts, t);
        painter.circle_filled(
            pos,
            11.0,
            Color32::from_rgba_unmultiplied(pulse.color.r(), pulse.color.g(), pulse.color.b(), 65),
        );
        painter.circle_filled(pos, 5.5, pulse.color);
        painter.circle_filled(pos, 2.2, Color32::WHITE);

        let tag_pos = pos + Vec2::new(0.0, -18.0);
        painter.text(
            tag_pos,
            Align2::CENTER_CENTER,
            &pulse.label,
            FontId::monospace(11.5),
            pulse.color,
        );

        // Echo pulse traveling from Vault -> Rule once primary pulse crosses halfway
        if t > 0.45 {
            let echo_t = ((t - 0.45) / 0.55).clamp(0.0, 1.0);
            let echo_pos = eval_cubic_bezier(vr_pts, echo_t);
            painter.circle_filled(
                echo_pos,
                8.5,
                Color32::from_rgba_unmultiplied(
                    pal.accent_blue.r(),
                    pal.accent_blue.g(),
                    pal.accent_blue.b(),
                    65,
                ),
            );
            painter.circle_filled(echo_pos, 4.2, pal.accent_blue);
        }
    }
}

fn render_bottom_timeline_and_futures(
    ui: &mut egui::Ui,
    state: &mut LivingWorldState,
    is_tr: bool,
    pal: &LivingPalette,
) {
    egui::Frame::none()
        .fill(pal.bar_bg)
        .stroke(Stroke::new(1.0_f32, pal.card_border))
        .rounding(12.0)
        .inner_margin(egui::Margin::same(10.0))
        .show(ui, |ui| {
            ui.columns(2, |cols| {
                // Left: Clickable Multi-Timeline pills
                cols[0].vertical(|ui| {
                    ui.label(
                        RichText::new(if is_tr {
                            "⏳ Zaman Çizelgesi (Geri Sarmak İçin Tıkla)"
                        } else {
                            "⏳ Multi-Timeline (Click to Rewind)"
                        })
                        .strong()
                        .size(12.5)
                        .color(pal.text_primary),
                    );
                    ui.add_space(6.0);
                    let mut rewind_target: Option<usize> = None;
                    egui::ScrollArea::horizontal()
                        .id_salt("living_world_timeline_scroll")
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                for snap in &state.timeline {
                                    let active = snap.step == state.active_step;
                                    let text = format!(
                                        "#{} {} ({} USD)",
                                        snap.step, snap.label, snap.gross_usd
                                    );
                                    let btn = if active {
                                        egui::Button::new(
                                            RichText::new(text).strong().color(Color32::WHITE),
                                        )
                                        .fill(pal.accent_blue)
                                    } else {
                                        egui::Button::new(RichText::new(text).color(pal.text_primary))
                                    };
                                    if ui.add(btn).clicked() {
                                        rewind_target = Some(snap.step);
                                    }
                                }
                            });
                        });
                    if let Some(step) = rewind_target {
                        state.rewind_to_step(step);
                    }
                });

                // Right: 3 Live FutureBranch cards
                cols[1].vertical(|ui| {
                    ui.label(
                        RichText::new(if is_tr {
                            "🔮 Gelecek Dalları (Canlı PBE Projeksiyonu)"
                        } else {
                            "🔮 Future Branches (Live PBE Projection)"
                        })
                        .strong()
                        .size(12.5)
                        .color(pal.text_primary),
                    );
                    ui.add_space(6.0);
                    let futures = state.futures();
                    ui.columns(futures.len().max(1), |fcols| {
                        for (idx, branch) in futures.iter().enumerate() {
                            let border = if branch.reaches_goal {
                                pal.accent_emerald
                            } else {
                                pal.card_border
                            };
                            egui::Frame::none()
                                .fill(pal.sub_card_bg)
                                .stroke(Stroke::new(1.0_f32, border))
                                .rounding(8.0)
                                .inner_margin(egui::Margin::symmetric(8.0, 6.0))
                                .show(&mut fcols[idx], |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(
                                        RichText::new(&branch.label)
                                            .strong()
                                            .size(12.5)
                                            .color(pal.accent_blue),
                                    );
                                    ui.label(
                                        RichText::new(format!(
                                            "{} -> {} USD",
                                            branch.projected_gross, branch.projected_net
                                        ))
                                        .monospace()
                                        .size(11.5)
                                        .color(pal.text_primary),
                                    );
                                    let status = if branch.reaches_goal {
                                        if is_tr {
                                            "🎯 Hedefe Ulaşır"
                                        } else {
                                            "🎯 Reaches Goal"
                                        }
                                    } else if is_tr {
                                        "⏳ Hedef Altı"
                                    } else {
                                        "⏳ Below Goal"
                                    };
                                    ui.label(
                                        RichText::new(status).small().color(if branch.reaches_goal {
                                            pal.accent_emerald
                                        } else {
                                            pal.text_muted
                                        }),
                                    );
                                });
                        }
                    });
                });
            });
        });
}

fn render_drag_header(
    ui: &mut egui::Ui,
    id: egui::Id,
    title: &str,
    badge: &str,
    badge_color: Color32,
    pal: &LivingPalette,
) -> Vec2 {
    let header_width = ui.available_width().max(120.0);
    let (header_rect, resp) = ui.allocate_exact_size(Vec2::new(header_width, 24.0), Sense::drag());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    if resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }

    let painter = ui.painter();
    painter.rect_filled(header_rect, 6.0, pal.sub_card_bg);
    painter.text(
        header_rect.left_center() + Vec2::new(8.0, 0.0),
        Align2::LEFT_CENTER,
        format!("⠿ {title}"),
        FontId::proportional(12.5),
        pal.text_primary,
    );
    painter.text(
        header_rect.right_center() + Vec2::new(-8.0, 0.0),
        Align2::RIGHT_CENTER,
        badge,
        FontId::monospace(11.0),
        badge_color,
    );

    let _ = id;
    if resp.dragged() {
        resp.drag_delta()
    } else {
        Vec2::ZERO
    }
}

fn clamp_pos_in_canvas(pos: &mut Pos2, canvas_rect: Rect, card_size: Vec2) {
    let max_x = (canvas_rect.width() - card_size.x - 12.0).max(12.0);
    let max_y = (canvas_rect.height() - card_size.y - 12.0).max(12.0);
    pos.x = pos.x.clamp(12.0, max_x);
    pos.y = pos.y.clamp(12.0, max_y);
}

fn bezier_control_points(start: Pos2, end: Pos2) -> [Pos2; 4] {
    let dx = (end.x - start.x).abs().max(90.0) * 0.48;
    [
        start,
        Pos2::new(start.x + dx, start.y),
        Pos2::new(end.x - dx, end.y),
        end,
    ]
}

fn eval_cubic_bezier(p: [Pos2; 4], t: f32) -> Pos2 {
    let u = 1.0 - t;
    let uu = u * u;
    let tt = t * t;
    let w0 = uu * u;
    let w1 = 3.0 * uu * t;
    let w2 = 3.0 * u * tt;
    let w3 = tt * t;
    Pos2::new(
        w0 * p[0].x + w1 * p[1].x + w2 * p[2].x + w3 * p[3].x,
        w0 * p[0].y + w1 * p[1].y + w2 * p[2].y + w3 * p[3].y,
    )
}

fn compact_card_label(title: &str, delta: i64) -> String {
    let first_word = title.split('(').next().unwrap_or(title).trim();
    if first_word.is_empty() {
        format!("{delta:+} USD")
    } else {
        first_word.to_string()
    }
}

fn card_shadow(dark_mode: bool) -> egui::epaint::Shadow {
    egui::epaint::Shadow {
        offset: Vec2::new(0.0, 4.0),
        blur: 14.0,
        spread: 0.0,
        color: if dark_mode {
            Color32::from_rgba_unmultiplied(0, 0, 0, 110)
        } else {
            Color32::from_rgba_unmultiplied(15, 23, 42, 24)
        },
    }
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    Color32::from_rgba_unmultiplied(
        (a.r() as f32 * inv + b.r() as f32 * t).round() as u8,
        (a.g() as f32 * inv + b.g() as f32 * t).round() as u8,
        (a.b() as f32 * inv + b.b() as f32 * t).round() as u8,
        255,
    )
}

#[derive(Copy, Clone)]
struct LivingPalette {
    canvas_bg: Color32,
    grid_dot: Color32,
    bar_bg: Color32,
    card_bg: Color32,
    sub_card_bg: Color32,
    card_border: Color32,
    text_primary: Color32,
    text_muted: Color32,
    accent_blue: Color32,
    accent_emerald: Color32,
    accent_red: Color32,
    accent_amber: Color32,
    cable_idle: Color32,
    shield_bg: Color32,
}

impl LivingPalette {
    fn from_dark(dark_mode: bool) -> Self {
        if dark_mode {
            Self {
                canvas_bg: Color32::from_rgb(15, 23, 42),      // #0F172A
                grid_dot: Color32::from_rgb(51, 65, 85),       // #334155
                bar_bg: Color32::from_rgb(20, 27, 40),
                card_bg: Color32::from_rgb(24, 33, 50),
                sub_card_bg: Color32::from_rgb(15, 23, 42),
                card_border: Color32::from_rgb(51, 65, 85),
                text_primary: Color32::from_rgb(241, 245, 249),
                text_muted: Color32::from_rgb(148, 163, 184),
                accent_blue: Color32::from_rgb(56, 189, 248),
                accent_emerald: Color32::from_rgb(52, 211, 153),
                accent_red: Color32::from_rgb(248, 113, 113),
                accent_amber: Color32::from_rgb(251, 191, 36),
                cable_idle: Color32::from_rgb(71, 85, 105),
                shield_bg: Color32::from_rgba_unmultiplied(127, 29, 29, 90),
            }
        } else {
            Self {
                canvas_bg: Color32::from_rgb(248, 250, 252),   // #F8FAFC
                grid_dot: Color32::from_rgb(203, 213, 225),    // #CBD5E1
                bar_bg: Color32::WHITE,
                card_bg: Color32::WHITE,
                sub_card_bg: Color32::from_rgb(241, 245, 249),
                card_border: Color32::from_rgb(203, 213, 225),
                text_primary: Color32::from_rgb(15, 23, 42),
                text_muted: Color32::from_rgb(71, 85, 105),
                accent_blue: Color32::from_rgb(37, 99, 235),
                accent_emerald: Color32::from_rgb(5, 150, 105),
                accent_red: Color32::from_rgb(220, 38, 38),
                accent_amber: Color32::from_rgb(217, 119, 6),
                cable_idle: Color32::from_rgb(148, 163, 184),
                shield_bg: Color32::from_rgb(254, 242, 242),
            }
        }
    }
}
