//! Multi-view projections and semantic diffing for Ahsare AST functions.
//!
//! Provides human-readable English and Turkish code projections, Mermaid
//! `flowchart TD` structural graphs, and alpha-equivalent semantic diffing.

mod clean;
mod diff;
mod math;
mod mermaid;

pub use clean::{project_clean_code, Lang};
pub use diff::{semantic_diff, SemanticDiff};
pub use math::project_math_formula;
pub use mermaid::project_mermaid_graph;

#[cfg(test)]
mod tests;
