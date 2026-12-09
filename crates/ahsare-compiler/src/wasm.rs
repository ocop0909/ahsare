//! Binary WebAssembly 1.0 encoder for Ahsare functions.

use crate::CompilerError;
use ahsare_ast::{BinOp, Expr, FnDef, TypeExpr};

const WASM_MAGIC_AND_VERSION: [u8; 8] = [0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];

const SECTION_TYPE: u8 = 1;
const SECTION_FUNCTION: u8 = 3;
const SECTION_EXPORT: u8 = 7;
const SECTION_CODE: u8 = 10;

const VALTYPE_I64: u8 = 0x7e;
const FUNCTYPE_TAG: u8 = 0x60;
const EXPORT_KIND_FUNC: u8 = 0x00;

const OP_BLOCK: u8 = 0x02;
const OP_IF: u8 = 0x04;
const OP_ELSE: u8 = 0x05;
const OP_END: u8 = 0x0b;
const OP_RETURN: u8 = 0x0f;
const OP_DROP: u8 = 0x1a;
const OP_LOCAL_GET: u8 = 0x20;
const OP_LOCAL_SET: u8 = 0x21;
const OP_I64_CONST: u8 = 0x42;
const OP_I64_EQ: u8 = 0x51;
const OP_I64_LT_S: u8 = 0x53;
const OP_I64_GT_S: u8 = 0x55;
const OP_I64_ADD: u8 = 0x7c;
const OP_I64_SUB: u8 = 0x7d;
const OP_I64_MUL: u8 = 0x7e;
const OP_I64_DIV_S: u8 = 0x7f;
const OP_I64_AND: u8 = 0x83;
const OP_I64_OR: u8 = 0x84;
const OP_I32_WRAP_I64: u8 = 0xa7;
const OP_I64_EXTEND_I32_U: u8 = 0xad;

/// Encodes an Ahsare [`FnDef`] into a standalone WebAssembly 1.0 binary module.
///
/// Supports `Int64`, `Bool`, and `Qty(Int64, _)` parameters and return types
/// lowered uniformly to Wasm `i64` values.
pub fn emit_wasm_binary(func: &FnDef) -> Result<Vec<u8>, CompilerError> {
    for param in &func.params {
        validate_wasm_type(&param.ty)?;
    }
    validate_wasm_type(&func.return_type)?;

    let mut module = Vec::new();
    module.extend_from_slice(&WASM_MAGIC_AND_VERSION);

    // Section 1: Type — [(param i64 ...) -> (result i64)]
    let mut type_sec = Vec::new();
    encode_uleb128(1, &mut type_sec);
    type_sec.push(FUNCTYPE_TAG);
    encode_uleb128(func.params.len() as u32, &mut type_sec);
    for _ in &func.params {
        type_sec.push(VALTYPE_I64);
    }
    encode_uleb128(1, &mut type_sec);
    type_sec.push(VALTYPE_I64);
    emit_section(SECTION_TYPE, &type_sec, &mut module);

    // Section 3: Function — 1 function of type index 0
    let func_sec = [0x01, 0x00];
    emit_section(SECTION_FUNCTION, &func_sec, &mut module);

    // Section 7: Export — export `func.name` as function index 0
    let mut export_sec = Vec::new();
    encode_uleb128(1, &mut export_sec);
    encode_uleb128(func.name.len() as u32, &mut export_sec);
    export_sec.extend_from_slice(func.name.as_bytes());
    export_sec.push(EXPORT_KIND_FUNC);
    encode_uleb128(0, &mut export_sec);
    emit_section(SECTION_EXPORT, &export_sec, &mut module);

    // Section 10: Code — compile body first to determine number of `let` locals
    let mut compiler = WasmCompiler::new(func.params.len());
    compiler.emit_expr(&func.body, true)?;

    let mut func_body = Vec::new();
    if compiler.num_let_locals == 0 {
        encode_uleb128(0, &mut func_body);
    } else {
        encode_uleb128(1, &mut func_body);
        encode_uleb128(compiler.num_let_locals, &mut func_body);
        func_body.push(VALTYPE_I64);
    }
    func_body.extend_from_slice(&compiler.code);
    func_body.push(OP_END);

    let mut code_sec = Vec::new();
    encode_uleb128(1, &mut code_sec);
    encode_uleb128(func_body.len() as u32, &mut code_sec);
    code_sec.extend_from_slice(&func_body);
    emit_section(SECTION_CODE, &code_sec, &mut module);

    Ok(module)
}

fn validate_wasm_type(ty: &TypeExpr) -> Result<(), CompilerError> {
    match ty {
        TypeExpr::Int64 | TypeExpr::Bool => Ok(()),
        TypeExpr::Qty(inner, _) => validate_wasm_type(inner),
        _ => Err(CompilerError::UnsupportedType(
            "Wasm 1.0 encoder only supports Int64, Bool, and Qty(Int64, _)",
        )),
    }
}

struct WasmCompiler {
    /// Lexical environment mapping De Bruijn stack slots to Wasm local indices.
    /// `params[0]` sits at the top of the initial stack (De Bruijn index 0).
    env: Vec<u32>,
    next_local: u32,
    num_let_locals: u32,
    code: Vec<u8>,
}

impl WasmCompiler {
    fn new(param_count: usize) -> Self {
        let mut env = Vec::with_capacity(param_count);
        for idx in (0..param_count).rev() {
            env.push(idx as u32);
        }
        Self {
            env,
            next_local: param_count as u32,
            num_let_locals: 0,
            code: Vec::new(),
        }
    }

    fn resolve_var(&self, debruijn_idx: u32) -> Result<u32, CompilerError> {
        let slot = self
            .env
            .len()
            .checked_sub(1 + debruijn_idx as usize)
            .ok_or(CompilerError::UnboundVariable(debruijn_idx))?;
        Ok(self.env[slot])
    }

    fn alloc_local(&mut self) -> u32 {
        let idx = self.next_local;
        self.next_local += 1;
        self.num_let_locals += 1;
        idx
    }

    /// Emits Wasm stack instructions for `expr`.
    ///
    /// When `needs_value` is `true`, the emitted instructions leave an `i64`
    /// result on the stack (or terminate via `return`). When `false`, any
    /// produced value is dropped so the stack height remains unchanged.
    fn emit_expr(&mut self, expr: &Expr, needs_value: bool) -> Result<(), CompilerError> {
        match expr {
            Expr::IntLit(val) => {
                self.code.push(OP_I64_CONST);
                encode_sleb128(*val, &mut self.code);
                if !needs_value {
                    self.code.push(OP_DROP);
                }
                Ok(())
            }
            Expr::BoolLit(b) => {
                self.code.push(OP_I64_CONST);
                encode_sleb128(i64::from(*b), &mut self.code);
                if !needs_value {
                    self.code.push(OP_DROP);
                }
                Ok(())
            }
            Expr::LocalVar { debruijn_idx, .. } => {
                let local_idx = self.resolve_var(*debruijn_idx)?;
                self.code.push(OP_LOCAL_GET);
                encode_uleb128(local_idx, &mut self.code);
                if !needs_value {
                    self.code.push(OP_DROP);
                }
                Ok(())
            }
            Expr::Let { ty, value, .. } => {
                if let Some(annotated) = ty {
                    validate_wasm_type(annotated)?;
                }
                self.emit_expr(value, true)?;
                let local_idx = self.alloc_local();
                self.code.push(OP_LOCAL_SET);
                encode_uleb128(local_idx, &mut self.code);
                self.env.push(local_idx);
                if needs_value {
                    self.code.push(OP_LOCAL_GET);
                    encode_uleb128(local_idx, &mut self.code);
                }
                Ok(())
            }
            Expr::BinOp { op, left, right } => {
                self.emit_expr(left, true)?;
                self.emit_expr(right, true)?;
                match op {
                    BinOp::Add => self.code.push(OP_I64_ADD),
                    BinOp::Sub => self.code.push(OP_I64_SUB),
                    BinOp::Mul => self.code.push(OP_I64_MUL),
                    BinOp::Div => self.code.push(OP_I64_DIV_S),
                    BinOp::Eq => {
                        self.code.push(OP_I64_EQ);
                        self.code.push(OP_I64_EXTEND_I32_U);
                    }
                    BinOp::Lt => {
                        self.code.push(OP_I64_LT_S);
                        self.code.push(OP_I64_EXTEND_I32_U);
                    }
                    BinOp::Gt => {
                        self.code.push(OP_I64_GT_S);
                        self.code.push(OP_I64_EXTEND_I32_U);
                    }
                    BinOp::And => self.code.push(OP_I64_AND),
                    BinOp::Or => self.code.push(OP_I64_OR),
                }
                if !needs_value {
                    self.code.push(OP_DROP);
                }
                Ok(())
            }
            Expr::If {
                cond,
                then_branch,
                else_branch,
            } => {
                self.emit_expr(cond, true)?;
                self.code.push(OP_I32_WRAP_I64);
                self.code.push(OP_IF);
                self.code.push(VALTYPE_I64);

                let saved_then = self.env.len();
                self.emit_expr(then_branch, true)?;
                self.env.truncate(saved_then);

                self.code.push(OP_ELSE);

                let saved_else = self.env.len();
                self.emit_expr(else_branch, true)?;
                self.env.truncate(saved_else);

                self.code.push(OP_END);
                if !needs_value {
                    self.code.push(OP_DROP);
                }
                Ok(())
            }
            Expr::Return(inner) => {
                self.emit_expr(inner, true)?;
                self.code.push(OP_RETURN);
                Ok(())
            }
            Expr::Block(exprs) => {
                self.code.push(OP_BLOCK);
                self.code.push(VALTYPE_I64);

                let saved_len = self.env.len();
                if exprs.is_empty() {
                    self.code.push(OP_I64_CONST);
                    encode_sleb128(0, &mut self.code);
                } else {
                    let last = exprs.len() - 1;
                    for (idx, item) in exprs.iter().enumerate() {
                        self.emit_expr(item, idx == last)?;
                    }
                }
                self.env.truncate(saved_len);

                self.code.push(OP_END);
                if !needs_value {
                    self.code.push(OP_DROP);
                }
                Ok(())
            }
            Expr::FloatLit(_) => Err(CompilerError::UnsupportedExpr(
                "FloatLit is not supported by the i64 Wasm 1.0 encoder",
            )),
            Expr::Call { .. } => Err(CompilerError::UnsupportedExpr(
                "Call is not supported in single-function Wasm 1.0 emission",
            )),
            Expr::SecretWrap(_) => Err(CompilerError::UnsupportedExpr(
                "SecretWrap is not supported by the Wasm 1.0 encoder",
            )),
            Expr::CtEq(_, _) => Err(CompilerError::UnsupportedExpr(
                "CtEq is not supported by the Wasm 1.0 encoder",
            )),
            Expr::Log(_) => Err(CompilerError::UnsupportedExpr(
                "Log is not supported by the Wasm 1.0 encoder",
            )),
            Expr::QubitNew | Expr::QubitMeasure(_) => Err(CompilerError::UnsupportedExpr(
                "Quantum operations are not supported by the Wasm 1.0 encoder",
            )),
            Expr::SyncRead { .. } | Expr::SyncWrite { .. } => Err(CompilerError::UnsupportedExpr(
                "Mesh sync operations are not supported by the Wasm 1.0 encoder",
            )),
        }
    }
}

fn emit_section(id: u8, payload: &[u8], out: &mut Vec<u8>) {
    out.push(id);
    encode_uleb128(payload.len() as u32, out);
    out.extend_from_slice(payload);
}

fn encode_uleb128(mut value: u32, out: &mut Vec<u8>) {
    loop {
        let mut byte = (value & 0x7f) as u8;
        value >>= 7;
        if value != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if value == 0 {
            break;
        }
    }
}

fn encode_sleb128(mut value: i64, out: &mut Vec<u8>) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        let sign_bit = (byte & 0x40) != 0;
        let done = (value == 0 && !sign_bit) || (value == -1 && sign_bit);
        if done {
            out.push(byte);
            break;
        }
        out.push(byte | 0x80);
    }
}
