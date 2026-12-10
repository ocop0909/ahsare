//! Ahsare Studio v2.0 — AI-First Bare-Metal Matrix IDE.

mod ai_studio;
mod app;
mod canvas;
mod engine;
mod living_world;

use app::AhsareStudioApp;
use eframe::egui;
use engine::StudioEngine;

fn main() {
    if std::env::args().any(|arg| arg == "--headless-check") {
        match StudioEngine::headless_self_test() {
            Ok(summary) => {
                println!("{summary}");
                std::process::exit(0);
            }
            Err(err) => {
                eprintln!("FAIL | {err}");
                std::process::exit(1);
            }
        }
    }

    let native_options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default().with_inner_size([1440.0, 900.0]),
        ..Default::default()
    };

    if let Err(err) = eframe::run_native(
        "Ahsare Studio v2.0 — AI-First Bare-Metal Matrix IDE",
        native_options,
        Box::new(|cc| Ok(Box::new(AhsareStudioApp::new(cc)))),
    ) {
        eprintln!("Failed to launch Ahsare Studio: {err}");
        std::process::exit(1);
    }
}
