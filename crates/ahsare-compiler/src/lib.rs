//! Ahsare end-to-end compilation targets: binary WebAssembly 1.0,
//! standalone HTML+Wasm web app packaging, and native executable compilation.

mod error;
mod native;
mod wasm;
mod web;

pub use error::{BuildReport, CompilerError};
pub use native::compile_fn_to_native;
pub use wasm::emit_wasm_binary;
pub use web::package_wasm_web_app;

#[cfg(test)]
mod tests;
