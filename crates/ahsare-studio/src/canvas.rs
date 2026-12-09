//! Stateful Live-Canvas waveform and execution telemetry painter.

use ahsare_projection::Lang;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};

struct CanvasPalette {
    bg: Color32,
    border: Color32,
    grid: Color32,
    axis_text: Color32,
    zero_line: Color32,
    hint_text: Color32,
    wave_glow: Color32,
    wave_core: Color32,
    point_fill: Color32,
    tip_halo: Color32,
    tip_core: Color32,
    out_badge: Color32,
    exec_badge: Color32,
    quarantine_bg: Color32,
    quarantine_text: Color32,
}

impl CanvasPalette {
    fn from_mode(dark_mode: bool, quarantined: bool) -> Self {
        if dark_mode {
            Self {
                bg: Color32::from_rgb(10, 15, 24),
                border: if quarantined {
                    Color32::from_rgb(235, 64, 80)
                } else {
                    Color32::from_rgb(38, 62, 88)
                },
                grid: Color32::from_rgb(24, 34, 50),
                axis_text: Color32::from_rgb(130, 155, 185),
                zero_line: Color32::from_rgba_unmultiplied(120, 170, 210, 80),
                hint_text: Color32::from_rgb(140, 165, 195),
                wave_glow: Color32::from_rgba_unmultiplied(0, 225, 255, 42),
                wave_core: Color32::from_rgb(0, 238, 255),
                point_fill: Color32::from_rgb(90, 245, 255),
                tip_halo: Color32::from_rgba_unmultiplied(0, 245, 255, 70),
                tip_core: Color32::from_rgb(220, 255, 255),
                out_badge: Color32::from_rgb(0, 238, 255),
                exec_badge: Color32::from_rgb(130, 245, 175),
                quarantine_bg: Color32::from_rgba_unmultiplied(180, 20, 35, 190),
                quarantine_text: Color32::from_rgb(255, 235, 235),
            }
        } else {
            Self {
                bg: Color32::from_rgb(248, 250, 252),
                border: if quarantined {
                    Color32::from_rgb(220, 38, 38)
                } else {
                    Color32::from_rgb(203, 213, 225)
                },
                grid: Color32::from_rgb(226, 232, 240),
                axis_text: Color32::from_rgb(71, 85, 105),
                zero_line: Color32::from_rgba_unmultiplied(100, 116, 139, 95),
                hint_text: Color32::from_rgb(100, 116, 139),
                wave_glow: Color32::from_rgba_unmultiplied(37, 99, 235, 36),
                wave_core: Color32::from_rgb(37, 99, 235),
                point_fill: Color32::from_rgb(5, 150, 105),
                tip_halo: Color32::from_rgba_unmultiplied(37, 99, 235, 65),
                tip_core: Color32::from_rgb(15, 23, 42),
                out_badge: Color32::from_rgb(37, 99, 235),
                exec_badge: Color32::from_rgb(5, 150, 105),
                quarantine_bg: Color32::from_rgba_unmultiplied(220, 38, 38, 210),
                quarantine_text: Color32::WHITE,
            }
        }
    }
}

/// Draws the Stateful Live-Canvas output waveform, grid, execution badge,
/// and optional quarantine warning overlay using [`egui::Painter`].
pub fn draw_live_waveform(
    ui: &mut egui::Ui,
    history: &[(u64, i64)],
    last_output: i64,
    preserved_executions: u64,
    quarantined: bool,
    lang: Lang,
    dark_mode: bool,
) {
    let desired_size = Vec2::new(ui.available_width().max(240.0), 210.0);
    let (rect, _response) = ui.allocate_exact_size(desired_size, Sense::hover());
    let painter = ui.painter_at(rect);
    let pal = CanvasPalette::from_mode(dark_mode, quarantined);

    painter.rect_filled(rect, 8.0, pal.bg);
    painter.rect_stroke(rect, 8.0, Stroke::new(1.0_f32, pal.border));

    let pad_left = 54.0;
    let pad_right = 16.0;
    let pad_top = 34.0;
    let pad_bottom = 24.0;
    let plot_rect = Rect::from_min_max(
        Pos2::new(rect.left() + pad_left, rect.top() + pad_top),
        Pos2::new(
            (rect.right() - pad_right).max(rect.left() + pad_left + 10.0),
            (rect.bottom() - pad_bottom).max(rect.top() + pad_top + 10.0),
        ),
    );

    let grid_stroke = Stroke::new(1.0_f32, pal.grid);
    for i in 0..=4 {
        let t = i as f32 / 4.0;
        let y = egui::lerp(plot_rect.top()..=plot_rect.bottom(), t);
        painter.line_segment(
            [Pos2::new(plot_rect.left(), y), Pos2::new(plot_rect.right(), y)],
            grid_stroke,
        );
    }
    for i in 0..=6 {
        let t = i as f32 / 6.0;
        let x = egui::lerp(plot_rect.left()..=plot_rect.right(), t);
        painter.line_segment(
            [Pos2::new(x, plot_rect.top()), Pos2::new(x, plot_rect.bottom())],
            grid_stroke,
        );
    }

    let (min_y, max_y) = if history.is_empty() {
        (last_output.saturating_sub(10), last_output.saturating_add(10))
    } else {
        let mut lo = i64::MAX;
        let mut hi = i64::MIN;
        for &(_, val) in history {
            lo = lo.min(val);
            hi = hi.max(val);
        }
        if lo == hi {
            (lo.saturating_sub(5), hi.saturating_add(5))
        } else {
            (lo, hi)
        }
    };

    let axis_font = FontId::monospace(10.5);
    painter.text(
        Pos2::new(rect.left() + 8.0, plot_rect.top()),
        Align2::LEFT_TOP,
        format!("{max_y}"),
        axis_font.clone(),
        pal.axis_text,
    );
    painter.text(
        Pos2::new(rect.left() + 8.0, plot_rect.bottom()),
        Align2::LEFT_BOTTOM,
        format!("{min_y}"),
        axis_font,
        pal.axis_text,
    );

    if min_y <= 0 && max_y >= 0 && max_y > min_y {
        let zero_norm = (0_f64 - min_y as f64) / (max_y - min_y) as f64;
        let zero_y = plot_rect.bottom() - (zero_norm as f32) * plot_rect.height();
        painter.line_segment(
            [
                Pos2::new(plot_rect.left(), zero_y),
                Pos2::new(plot_rect.right(), zero_y),
            ],
            Stroke::new(1.0_f32, pal.zero_line),
        );
    }

    if history.is_empty() {
        let hint = match lang {
            Lang::Tr => "Canlı adımı çalıştırın veya Otomatik Akış'ı açın",
            Lang::En => "Click Run Step or enable Auto-Stream",
        };
        painter.text(
            plot_rect.center(),
            Align2::CENTER_CENTER,
            hint,
            FontId::proportional(13.0),
            pal.hint_text,
        );
    } else {
        let span_y = (max_y - min_y).max(1) as f64;
        let count = history.len();
        let points: Vec<Pos2> = history
            .iter()
            .enumerate()
            .map(|(idx, &(_, val))| {
                let x = if count <= 1 {
                    plot_rect.center().x
                } else {
                    let frac = idx as f32 / (count - 1) as f32;
                    egui::lerp(plot_rect.left()..=plot_rect.right(), frac)
                };
                let norm_y = ((val - min_y) as f64 / span_y).clamp(0.0, 1.0) as f32;
                let y = plot_rect.bottom() - norm_y * plot_rect.height();
                Pos2::new(x, y)
            })
            .collect();

        if points.len() >= 2 {
            painter.add(egui::Shape::line(
                points.clone(),
                Stroke::new(6.0_f32, pal.wave_glow),
            ));
            painter.add(egui::Shape::line(
                points.clone(),
                Stroke::new(2.2_f32, pal.wave_core),
            ));
        }

        for &pt in &points {
            painter.circle_filled(pt, 2.5, pal.point_fill);
        }
        if let Some(&tip) = points.last() {
            painter.circle_filled(tip, 6.0, pal.tip_halo);
            painter.circle_filled(tip, 3.6, pal.tip_core);
        }
    }

    let exec_label = match lang {
        Lang::Tr => format!("Korunan Çalıştırma: {preserved_executions}"),
        Lang::En => format!("Preserved Executions: {preserved_executions}"),
    };
    let out_label = match lang {
        Lang::Tr => format!("Son Çıktı: {last_output}"),
        Lang::En => format!("Last Output: {last_output}"),
    };

    painter.text(
        Pos2::new(rect.left() + 12.0, rect.top() + 10.0),
        Align2::LEFT_TOP,
        out_label,
        FontId::monospace(12.0),
        pal.out_badge,
    );
    painter.text(
        Pos2::new(rect.right() - 12.0, rect.top() + 10.0),
        Align2::RIGHT_TOP,
        exec_label,
        FontId::monospace(12.0),
        pal.exec_badge,
    );

    if let (Some(first), Some(last)) = (history.first(), history.last()) {
        painter.text(
            Pos2::new(plot_rect.left(), rect.bottom() - 6.0),
            Align2::LEFT_BOTTOM,
            format!("t={}", first.0),
            FontId::monospace(10.0),
            pal.axis_text,
        );
        painter.text(
            Pos2::new(plot_rect.right(), rect.bottom() - 6.0),
            Align2::RIGHT_BOTTOM,
            format!("t={}", last.0),
            FontId::monospace(10.0),
            pal.axis_text,
        );
    }

    if quarantined {
        painter.rect_filled(rect.shrink(3.0), 6.0, pal.quarantine_bg);
        let warn_text = match lang {
            Lang::Tr => "KARANTİNA AKTİF — Otonom Geri Alma Bekleniyor",
            Lang::En => "QUARANTINE ACTIVE — Awaiting Autonomous Rollback",
        };
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            warn_text,
            FontId::proportional(15.0),
            pal.quarantine_text,
        );
    }
}
