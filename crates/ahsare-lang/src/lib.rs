//! Bilingual (Turkish & English) lexer, indentation/colon parser, static type/unit/secret
//! checker, live state-preserving interpreter, UI renderer, route dispatcher, and `.ahsr`
//! binary AST lowerer for the Ahsare programming language.

mod ast;
mod checker;
mod error;
mod interpreter;
mod lexer;
mod lower;
mod parser;
mod ui;
mod value;

pub use ahsare_ast::{AstModule, CapabilityMask, DimVec, NodeHash};
pub use error::LangError;
pub use interpreter::AhsareInterpreter;
pub use ui::UiNode;
pub use value::Value;

#[cfg(test)]
mod tests;
