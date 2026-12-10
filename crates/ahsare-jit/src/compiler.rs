//! Cranelift JIT compiler lowering Ahsare AST functions to native machine code.

use crate::JitError;
use ahsare_ast::{BinOp, Expr, FnDef, TypeExpr};
use cranelift_codegen::ir::{self, condcodes::IntCC, types, AbiParam, InstBuilder};
use cranelift_codegen::settings::{self, Configurable, Flags};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{default_libcall_names, Linkage, Module};
use std::time::{Duration, Instant};

/// Incremental Cranelift JIT compiler for Ahsare functions.
///
/// Each compiled function is assigned a fresh unique symbol name inside the
/// underlying [`JITModule`] so updated versions of the same semantic function
/// can be compiled and hot-patched live without symbol collisions.
pub struct AhsareJit {
    builder_context: FunctionBuilderContext,
    ctx: cranelift_codegen::Context,
    module: JITModule,
    compile_counter: u64,
}

impl AhsareJit {
    /// Creates a new [`AhsareJit`] instance targeting the host CPU architecture.
    pub fn new() -> Result<Self, JitError> {
        let mut flag_builder = settings::builder();
        flag_builder
            .set("use_colocated_libcalls", "false")
            .map_err(|e| JitError::Init(e.to_string()))?;
        // Disable PIC so aarch64 targets do not attempt x86_64-only PLT emission in Cranelift 0.116.
        flag_builder
            .set("is_pic", "false")
            .map_err(|e| JitError::Init(e.to_string()))?;
        let isa_builder =
            cranelift_native::builder().map_err(|e| JitError::Init(e.to_string()))?;
        let isa = isa_builder
            .finish(Flags::new(flag_builder))
            .map_err(|e| JitError::Init(e.to_string()))?;
        let builder = JITBuilder::with_isa(isa, default_libcall_names());
        let module = JITModule::new(builder);
        let ctx = module.make_context();
        Ok(Self {
            builder_context: FunctionBuilderContext::new(),
            ctx,
            module,
            compile_counter: 0,
        })
    }

    /// Compiles a 2-argument `i64` Ahsare function into an executable `extern "C" fn(i64, i64) -> i64`
    /// and returns the function pointer along with the wall-clock compilation duration.
    pub fn compile_i64_fn(
        &mut self,
        func: &FnDef,
    ) -> Result<(extern "C" fn(i64, i64) -> i64, Duration), JitError> {
        if func.params.len() != 2 {
            return Err(JitError::InvalidArity {
                expected: 2,
                actual: func.params.len(),
            });
        }

        let (ptr, duration) = self.compile_fn_ptr(func)?;
        // SAFETY: `compile_fn_ptr` verified 2 i64-compatible parameters and an i64-compatible
        // return type using the host System V / default C ABI (`CallConv` from `module.make_signature()`).
        let fn_ptr: extern "C" fn(i64, i64) -> i64 = unsafe { std::mem::transmute(ptr) };
        Ok((fn_ptr, duration))
    }

    /// Compiles a 0-argument `i64` Ahsare function into an executable `extern "C" fn() -> i64`.
    pub fn compile_i64_nullary_fn(
        &mut self,
        func: &FnDef,
    ) -> Result<(extern "C" fn() -> i64, Duration), JitError> {
        if !func.params.is_empty() {
            return Err(JitError::InvalidArity {
                expected: 0,
                actual: func.params.len(),
            });
        }

        let (ptr, duration) = self.compile_fn_ptr(func)?;
        // SAFETY: `compile_fn_ptr` verified 0 parameters and an i64-compatible return type.
        let fn_ptr: extern "C" fn() -> i64 = unsafe { std::mem::transmute(ptr) };
        Ok((fn_ptr, duration))
    }

    /// Compiles an Ahsare [`FnDef`] whose parameters and return type are `i64`-compatible
    /// into executable machine code and returns its raw function pointer and compile duration.
    pub fn compile_fn_ptr(&mut self, func: &FnDef) -> Result<(*const u8, Duration), JitError> {
        let start = Instant::now();

        for param in &func.params {
            validate_i64_compatible(&param.ty)?;
        }
        validate_i64_compatible(&func.return_type)?;

        self.module.clear_context(&mut self.ctx);
        let mut sig = self.module.make_signature();
        for _ in &func.params {
            sig.params.push(AbiParam::new(types::I64));
        }
        sig.returns.push(AbiParam::new(types::I64));
        self.ctx.func.signature = sig;

        let symbol = format!(
            "fn_{}_{}",
            func.semantic_hash().to_hex(),
            self.compile_counter
        );
        self.compile_counter += 1;

        let func_id =
            self.module
                .declare_function(&symbol, Linkage::Export, &self.ctx.func.signature)?;

        {
            let mut fb = FunctionBuilder::new(&mut self.ctx.func, &mut self.builder_context);
            let entry_block = fb.create_block();
            fb.append_block_params_for_function_params(entry_block);
            fb.switch_to_block(entry_block);
            fb.seal_block(entry_block);

            // Push parameters in reverse order so param[0] sits at De Bruijn index 0,
            // param[1] at index 1, etc. Subsequent `Let` bindings push onto the top (index 0).
            let mut state = LoweringState {
                env: Vec::with_capacity(func.params.len() + 8),
                next_var: 0,
            };
            let entry_params: Vec<ir::Value> = fb.block_params(entry_block).to_vec();
            for &param_val in entry_params.iter().rev() {
                let var = state.fresh_var(&mut fb, types::I64);
                fb.def_var(var, param_val);
                state.env.push(var);
            }

            if let Some(ret_val) = compile_expr(&mut fb, &mut state, &func.body)? {
                fb.ins().return_(&[ret_val]);
            }

            fb.finalize();
        }

        self.module.define_function(func_id, &mut self.ctx)?;
        self.module.clear_context(&mut self.ctx);
        self.module.finalize_definitions()?;

        let ptr = self.module.get_finalized_function(func_id);
        Ok((ptr, start.elapsed()))
    }
}

struct LoweringState {
    env: Vec<Variable>,
    next_var: u32,
}

impl LoweringState {
    fn fresh_var(&mut self, fb: &mut FunctionBuilder<'_>, ty: ir::Type) -> Variable {
        let var = Variable::from_u32(self.next_var);
        self.next_var += 1;
        fb.declare_var(var, ty);
        var
    }
}

fn validate_i64_compatible(ty: &TypeExpr) -> Result<(), JitError> {
    match ty {
        TypeExpr::Int64 | TypeExpr::Bool | TypeExpr::Unit => Ok(()),
        TypeExpr::Qty(inner, _) | TypeExpr::Secret(inner) => validate_i64_compatible(inner),
        other => Err(JitError::UnsupportedType(format!("{other:?}"))),
    }
}

fn resolve_debruijn(env: &[Variable], name: &str, debruijn_idx: u32) -> Result<Variable, JitError> {
    let idx = debruijn_idx as usize;
    env.len()
        .checked_sub(1 + idx)
        .and_then(|pos| env.get(pos).copied())
        .ok_or_else(|| JitError::UnboundVariable {
            name: name.to_string(),
            debruijn_idx,
        })
}

/// Compiles `expr` into the current Cranelift block.
///
/// Returns `Ok(Some(value))` when control flow falls through normally with `value`,
/// or `Ok(None)` if the current block was already terminated (for example by `Expr::Return`).
fn compile_expr(
    fb: &mut FunctionBuilder<'_>,
    state: &mut LoweringState,
    expr: &Expr,
) -> Result<Option<ir::Value>, JitError> {
    match expr {
        Expr::IntLit(v) => Ok(Some(fb.ins().iconst(types::I64, *v))),
        Expr::BoolLit(b) => Ok(Some(fb.ins().iconst(types::I64, i64::from(*b)))),
        Expr::LocalVar { name, debruijn_idx } => {
            let var = resolve_debruijn(&state.env, name, *debruijn_idx)?;
            Ok(Some(fb.use_var(var)))
        }
        Expr::Let { value, .. } => {
            let Some(bound_val) = compile_expr(fb, state, value)? else {
                return Ok(None);
            };
            let var = state.fresh_var(fb, types::I64);
            fb.def_var(var, bound_val);
            state.env.push(var);
            Ok(Some(fb.ins().iconst(types::I64, 0)))
        }
        Expr::BinOp { op, left, right } => compile_bin_op(fb, state, *op, left, right),
        Expr::If {
            cond,
            then_branch,
            else_branch,
        } => compile_if(fb, state, cond, then_branch, else_branch),
        Expr::Return(inner) => {
            let Some(val) = compile_expr(fb, state, inner)? else {
                return Ok(None);
            };
            fb.ins().return_(&[val]);
            Ok(None)
        }
        Expr::Block(exprs) => {
            let saved_len = state.env.len();
            let mut last = fb.ins().iconst(types::I64, 0);
            for item in exprs {
                let Some(val) = compile_expr(fb, state, item)? else {
                    state.env.truncate(saved_len);
                    return Ok(None);
                };
                last = val;
            }
            state.env.truncate(saved_len);
            Ok(Some(last))
        }
        Expr::FloatLit(_) => Err(JitError::UnsupportedExpr("FloatLit")),
        Expr::Call { .. } => Err(JitError::UnsupportedExpr("Call")),
        Expr::SecretWrap(_) => Err(JitError::UnsupportedExpr("SecretWrap")),
        Expr::CtEq(_, _) => Err(JitError::UnsupportedExpr("CtEq")),
        Expr::Log(_) => Err(JitError::UnsupportedExpr("Log")),
        Expr::QubitNew => Err(JitError::UnsupportedExpr("QubitNew")),
        Expr::QubitMeasure(_) => Err(JitError::UnsupportedExpr("QubitMeasure")),
        Expr::SyncRead { .. } => Err(JitError::UnsupportedExpr("SyncRead")),
        Expr::SyncWrite { .. } => Err(JitError::UnsupportedExpr("SyncWrite")),
    }
}

fn compile_bin_op(
    fb: &mut FunctionBuilder<'_>,
    state: &mut LoweringState,
    op: BinOp,
    left: &Expr,
    right: &Expr,
) -> Result<Option<ir::Value>, JitError> {
    let Some(lhs) = compile_expr(fb, state, left)? else {
        return Ok(None);
    };
    let Some(rhs) = compile_expr(fb, state, right)? else {
        return Ok(None);
    };

    let result = match op {
        BinOp::Add => fb.ins().iadd(lhs, rhs),
        BinOp::Sub => fb.ins().isub(lhs, rhs),
        BinOp::Mul => fb.ins().imul(lhs, rhs),
        BinOp::Div => fb.ins().sdiv(lhs, rhs),
        BinOp::Eq => {
            let cmp = fb.ins().icmp(IntCC::Equal, lhs, rhs);
            fb.ins().uextend(types::I64, cmp)
        }
        BinOp::Lt => {
            let cmp = fb.ins().icmp(IntCC::SignedLessThan, lhs, rhs);
            fb.ins().uextend(types::I64, cmp)
        }
        BinOp::Gt => {
            let cmp = fb.ins().icmp(IntCC::SignedGreaterThan, lhs, rhs);
            fb.ins().uextend(types::I64, cmp)
        }
        BinOp::And => {
            let l_bool = fb.ins().icmp_imm(IntCC::NotEqual, lhs, 0);
            let r_bool = fb.ins().icmp_imm(IntCC::NotEqual, rhs, 0);
            let both = fb.ins().band(l_bool, r_bool);
            fb.ins().uextend(types::I64, both)
        }
        BinOp::Or => {
            let l_bool = fb.ins().icmp_imm(IntCC::NotEqual, lhs, 0);
            let r_bool = fb.ins().icmp_imm(IntCC::NotEqual, rhs, 0);
            let either = fb.ins().bor(l_bool, r_bool);
            fb.ins().uextend(types::I64, either)
        }
    };

    Ok(Some(result))
}

fn compile_if(
    fb: &mut FunctionBuilder<'_>,
    state: &mut LoweringState,
    cond: &Expr,
    then_branch: &Expr,
    else_branch: &Expr,
) -> Result<Option<ir::Value>, JitError> {
    let Some(cond_val) = compile_expr(fb, state, cond)? else {
        return Ok(None);
    };
    let cond_bool = fb.ins().icmp_imm(IntCC::NotEqual, cond_val, 0);

    let then_block = fb.create_block();
    let else_block = fb.create_block();
    let merge_block = fb.create_block();
    fb.append_block_param(merge_block, types::I64);

    fb.ins().brif(cond_bool, then_block, &[], else_block, &[]);

    let saved_len = state.env.len();

    fb.switch_to_block(then_block);
    fb.seal_block(then_block);
    let then_res = compile_expr(fb, state, then_branch)?;
    state.env.truncate(saved_len);
    if let Some(then_val) = then_res {
        fb.ins().jump(merge_block, &[then_val]);
    }

    fb.switch_to_block(else_block);
    fb.seal_block(else_block);
    let else_res = compile_expr(fb, state, else_branch)?;
    state.env.truncate(saved_len);
    if let Some(else_val) = else_res {
        fb.ins().jump(merge_block, &[else_val]);
    }

    fb.switch_to_block(merge_block);
    fb.seal_block(merge_block);

    if then_res.is_none() && else_res.is_none() {
        let zero = fb.ins().iconst(types::I64, 0);
        fb.ins().return_(&[zero]);
        return Ok(None);
    }

    Ok(Some(fb.block_params(merge_block)[0]))
}
