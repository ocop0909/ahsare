//! General-purpose native C99 AOT compiler for verified Ahsare programs.

use crate::ast::*;
use crate::checker::check_program;
use crate::lexer::lex;
use crate::parser::parse;
use crate::stdlib;
use crate::LangError;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Build report returned by [`compile_general_native`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AotBuildReport {
    /// Path to the compiled native executable.
    pub output_path: PathBuf,
    /// Size in bytes of the emitted C99 translation unit.
    pub c_bytes: usize,
    /// Size in bytes of the compiled native binary on disk.
    pub binary_bytes: u64,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum CType {
    Unknown,
    I64,
    F64,
    Bool,
    Str,
    Void,
}

impl CType {
    fn c_name(self) -> &'static str {
        match self {
            CType::Unknown | CType::I64 => "int64_t",
            CType::F64 => "double",
            CType::Bool => "bool",
            CType::Str => "const char*",
            CType::Void => "void",
        }
    }

    fn zero_lit(self) -> &'static str {
        match self {
            CType::Unknown | CType::I64 => "0",
            CType::F64 => "0.0",
            CType::Bool => "false",
            CType::Str => "\"\"",
            CType::Void => "",
        }
    }

    fn join(self, other: CType) -> CType {
        match (self, other) {
            (CType::Unknown, x) | (x, CType::Unknown) => x,
            (CType::I64, CType::F64) | (CType::F64, CType::I64) => CType::F64,
            (x, y) if x == y => x,
            (x, _) => x,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FnTypeSig {
    params: Vec<CType>,
    ret: CType,
}

#[derive(Default)]
struct HelperUsage {
    abs_i64: bool,
    abs_f64: bool,
    min_i64: bool,
    min_f64: bool,
    max_i64: bool,
    max_f64: bool,
    fmod: bool,
    strcmp: bool,
    str_buf: bool,
    /// Set when the typed backend would not reproduce the interpreter exactly: it keeps
    /// strings in fixed-size scratch buffers and prints floats with `%g`. Such programs go to
    /// the dynamic runtime backend instead.
    inexact: bool,
    /// Checked `int64_t` arithmetic helpers (overflow and division by zero stop the
    /// program with an error, as in the interpreter).
    checked_int: bool,
}

fn is_inexact_type(ty: CType) -> bool {
    matches!(ty, CType::Str | CType::F64)
}

/// Verifies `source` through the Ahsare lexer, parser, and static checker, then emits
/// standard C99 source code with `#line` debug directives.
pub fn emit_general_c99(source: &str, filename: &str) -> Result<String, LangError> {
    let tokens = lex(source)?;
    let program = parse(&tokens)?;
    check_program(&program)?;

    // Integer/boolean programs use the statically typed backend (plain C `int64_t` and
    // `bool`, no runtime); every other program uses the dynamic runtime backend, which
    // reproduces the interpreter's values and output exactly.
    if validate_aot_subset(&program).is_ok() && !threads_pay(&program) {
        if let Ok(Some(code)) = emit_typed_c99(&program, filename) {
            return Ok(code);
        }
    }
    crate::aot_dyn::emit_dynamic_c99(&program, filename)
}

/// Which native backend `ahsare build` uses for a program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeBackend {
    /// Plain C `int64_t` / `bool` code, no runtime.
    Typed,
    /// The reference-counted dynamic runtime.
    Runtime,
}

impl NativeBackend {
    /// Stable name used in reports.
    pub fn name(self) -> &'static str {
        match self {
            NativeBackend::Typed => "typed",
            NativeBackend::Runtime => "runtime",
        }
    }
}

/// The backend `ahsare build` would use for an already parsed and checked program, or the
/// error explaining why it cannot be compiled natively. The decision comes from the same
/// analysis `emit_general_c99` runs (typed subset, inferred types, supported features); no
/// source is re-parsed and no generated text is inspected.
pub(crate) fn native_backend(
    program: &Program,
    filename: &str,
) -> Result<NativeBackend, LangError> {
    if validate_aot_subset(program).is_ok() && !threads_pay(program) {
        if let Ok(Some(_)) = emit_typed_c99(program, filename) {
            return Ok(NativeBackend::Typed);
        }
    }
    crate::aot_dyn::emit_dynamic_c99(program, filename).map(|_| NativeBackend::Runtime)
}

/// Whether the program has work the dynamic backend spreads over every core
/// (docs/DESIGN_V75.md): the typed backend runs on one core, so such a program takes the
/// dynamic one. Not on macOS, where built programs stay on one core.
fn threads_pay(program: &Program) -> bool {
    !cfg!(target_os = "macos") && crate::par::aot_has_parallel(program)
}

/// The statically typed backend; `Ok(None)` when its output would not match the interpreter.
fn emit_typed_c99(program: &Program, filename: &str) -> Result<Option<String>, LangError> {
    // A function returning the value of its last expression is left to the dynamic backend.
    if program
        .functions
        .iter()
        .any(|f| implicit_value_return(&f.body))
    {
        return Ok(None);
    }
    let fn_sigs = infer_program_types(program)?;
    if fn_sigs
        .values()
        .any(|s| is_inexact_type(s.ret) || s.params.iter().copied().any(is_inexact_type))
    {
        return Ok(None);
    }
    let mut helpers = HelperUsage::default();

    let escaped_file = escape_c_string(filename);
    let mut fn_defs = String::new();
    let mut global_decls = String::new();
    let mut main_body = String::new();

    // Global variable declarations & initializations inside main()
    let mut global_types: HashMap<String, CType> = HashMap::new();
    for g in &program.globals {
        let mut ty = match &g.ty {
            Some(ann) => ctype_from_ann(ann)?,
            None => CType::Unknown,
        };
        let init_ty = infer_expr_type(&g.init, &global_types, &fn_sigs);
        ty = ty.join(init_ty);
        if ty == CType::Unknown || ty == CType::Void {
            ty = CType::I64;
        }
        if is_inexact_type(ty) {
            return Ok(None);
        }
        global_types.insert(g.name.clone(), ty);

        let cname = sanitize_var_ident(&g.name);
        let _ = writeln!(
            global_decls,
            "static {} {cname} = {};",
            ty.c_name(),
            ty.zero_lit()
        );
    }

    // Emit global initializers into main_body
    for g in &program.globals {
        let cname = sanitize_var_ident(&g.name);
        let gty = global_types[&g.name];
        let _ = writeln!(main_body, "#line {} \"{escaped_file}\"", g.line.max(1));
        let expr_code = emit_expr(&g.init, gty, &global_types, &fn_sigs, &mut helpers)?;
        let _ = writeln!(main_body, "    {cname} = {expr_code};");
    }

    // Emit user-defined functions
    for f in &program.functions {
        let sig = fn_sigs
            .get(&f.name)
            .cloned()
            .expect("all functions have inferred signatures");
        let mut local_ctx = global_types.clone();
        let mut declared_in_root: HashSet<String> = HashSet::new();
        let mut used_params: HashSet<String> = HashSet::new();
        collect_used_vars_stmts(&f.body, &mut used_params);

        let c_fn_name = sanitize_fn_ident(&f.name);
        let mut sig_line = format!("static {} {c_fn_name}(", sig.ret.c_name());
        if f.params.is_empty() {
            sig_line.push_str("void");
        } else {
            for (i, p) in f.params.iter().enumerate() {
                if i > 0 {
                    sig_line.push_str(", ");
                }
                let p_ty = sig.params[i];
                local_ctx.insert(p.name.clone(), p_ty);
                declared_in_root.insert(p.name.clone());
                let p_cname = sanitize_var_ident(&p.name);
                let _ = write!(sig_line, "{} {p_cname}", p_ty.c_name());
            }
        }
        sig_line.push(')');

        // `name` checks the call depth (like the interpreter) and calls `name__impl`.
        helpers.checked_int = true;
        let impl_name = format!("{c_fn_name}__impl");
        let impl_sig = sig_line.replacen(&format!(" {c_fn_name}("), &format!(" {impl_name}("), 1);
        let arg_names = f
            .params
            .iter()
            .map(|p| sanitize_var_ident(&p.name))
            .collect::<Vec<_>>()
            .join(", ");
        let call = format!("{impl_name}({arg_names})");
        let _ = writeln!(fn_defs, "{impl_sig};");
        let _ = writeln!(fn_defs, "{sig_line} {{");
        let _ = writeln!(fn_defs, "    _ahs_enter(\"{}\");", escape_c_string(&f.name));
        if sig.ret == CType::Void {
            let _ = writeln!(fn_defs, "    {call};\n    _ahs_depth--;\n}}");
        } else {
            let _ = writeln!(
                fn_defs,
                "    {} r = {call};\n    _ahs_depth--;\n    return r;\n}}",
                sig.ret.c_name()
            );
        }

        let _ = writeln!(fn_defs, "#line {} \"{escaped_file}\"", f.line.max(1));
        let _ = writeln!(fn_defs, "{impl_sig} {{");

        for p in &f.params {
            if !used_params.contains(&p.name) {
                let p_cname = sanitize_var_ident(&p.name);
                let _ = writeln!(fn_defs, "    (void){p_cname};");
            }
        }

        let mut scope_stack = vec![declared_in_root];
        let mut temp_id = 0usize;
        emit_stmts(
            &f.body,
            1,
            sig.ret,
            &escaped_file,
            &mut local_ctx,
            &mut scope_stack,
            &fn_sigs,
            &mut helpers,
            &mut temp_id,
            &mut fn_defs,
        )?;
        if sig.ret != CType::Void && !ends_with_return(&f.body) {
            let _ = writeln!(fn_defs, "    return {};", sig.ret.zero_lit());
        }
        fn_defs.push_str("}\n\n");
    }

    // Emit top-level statements inside main() if present
    if !program.top_stmts.is_empty() {
        let mut top_ctx = global_types.clone();
        let mut scope_stack = vec![global_types.keys().cloned().collect::<HashSet<_>>()];
        let mut temp_id = 0usize;
        emit_stmts(
            &program.top_stmts,
            1,
            CType::Void,
            &escaped_file,
            &mut top_ctx,
            &mut scope_stack,
            &fn_sigs,
            &mut helpers,
            &mut temp_id,
            &mut main_body,
        )?;
    }

    if let Some(main_sig) = fn_sigs.get("main") {
        // The entry function is the root frame (see `limits.rs`).
        let _ = writeln!(main_body, "    _ahs_depth = 0;");
        let c_main = sanitize_fn_ident("main");
        match main_sig.ret {
            CType::Void => {
                let _ = writeln!(main_body, "    {c_main}();");
            }
            // `ahsare run` shows the entry function's result as a last line. A built program
            // prints it only when the command that started it asks (docs/DESIGN_V14.md).
            ret => {
                let shown = if ret == CType::Bool {
                    "printf(\"Return value: %s\\n\", _ahs_ret ? \"true\" : \"false\")"
                } else {
                    "printf(\"Return value: %lld\\n\", (long long)_ahs_ret)"
                };
                let _ = writeln!(
                    main_body,
                    "    {{\n        {} _ahs_ret = {c_main}();\n        const char *_ahs_show = getenv(\"{}\");\n        if (_ahs_show && _ahs_show[0] == '1') {shown};\n    }}",
                    ret.c_name(),
                    crate::native_run::SHOW_RETURN_ENV,
                );
            }
        }
    }

    // Assemble final C99 translation unit
    let mut out = String::new();
    out.push_str("/* Generated by Ahsare C99 AOT Compiler */\n");
    out.push_str(&crate::limits::c_defines());
    out.push_str("#include <stdio.h>\n");
    // Windows: "\n" stays one byte, as the interpreter writes it (see `ahs_start`).
    out.push_str("#ifdef _WIN32\n#include <fcntl.h>\n#include <io.h>\n#endif\n");
    out.push_str("#include <stdint.h>\n");
    out.push_str("#include <stdbool.h>\n");
    // Always: the entry result and the watch on the parent read the environment.
    out.push_str("#include <stdlib.h>\n");
    if helpers.fmod {
        out.push_str("#include <math.h>\n");
    }
    if helpers.strcmp {
        out.push_str("#include <string.h>\n");
    }
    if helpers.str_buf {
        out.push_str("#include <stdarg.h>\n");
    }
    out.push('\n');

    emit_helpers(&helpers, &mut out);

    if !global_decls.is_empty() {
        out.push_str(&global_decls);
        out.push('\n');
    }

    // Forward declarations for all user functions
    for f in &program.functions {
        let sig = fn_sigs.get(&f.name).expect("sig");
        let c_fn_name = sanitize_fn_ident(&f.name);
        let _ = write!(out, "static {} {c_fn_name}(", sig.ret.c_name());
        if f.params.is_empty() {
            out.push_str("void");
        } else {
            for (i, p) in f.params.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                let p_cname = sanitize_var_ident(&p.name);
                let _ = write!(out, "{} {p_cname}", sig.params[i].c_name());
            }
        }
        out.push_str(");\n");
    }
    if !program.functions.is_empty() {
        out.push('\n');
    }

    out.push_str(&fn_defs);

    out.push_str(crate::native_run::WIN_THREAD_DECLS_C);
    out.push_str(crate::native_run::PARENT_WATCH_C);
    out.push_str("int main(void) {\n");
    out.push_str(
        "#ifdef _WIN32\n    _setmode(_fileno(stdout), _O_BINARY);\n    _setmode(_fileno(stderr), _O_BINARY);\n#endif\n",
    );
    out.push_str("    ahs_watch_parent();\n");
    if helpers.checked_int {
        // The script's top-level statements are the root frame.
        out.push_str("    _ahs_depth = 1;\n");
    }
    out.push_str(&main_body);
    out.push_str("    return 0;\n");
    out.push_str("}\n");

    if helpers.inexact {
        return Ok(None);
    }
    Ok(Some(out))
}

/// `true` when the statically typed backend (no dynamic runtime) compiles `source`. The JIT
/// tests use it to find every program the JIT is required to cover.
#[cfg(all(test, feature = "jit"))]
pub(crate) fn typed_backend_accepts(source: &str) -> bool {
    let Ok(tokens) = lex(source) else {
        return false;
    };
    let Ok(program) = parse(&tokens) else {
        return false;
    };
    check_program(&program).is_ok()
        && validate_aot_subset(&program).is_ok()
        && matches!(emit_typed_c99(&program, "program.ahs"), Ok(Some(_)))
}

/// Whether [`compile_general_native`] builds for `ahsare run`'s cache: `-O2` without debug
/// information. On the programs measured (bench/loops, Python programs) `-O2` runs as fast as
/// `-O3`, and the build takes about 40% less time, so a long run switches to machine code
/// sooner. `ahsare build` keeps `-O3 -g`.
static QUICK_BUILD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Builds from now on for `ahsare run`'s cache (see [`QUICK_BUILD`]).
pub fn set_quick_native_build(on: bool) {
    QUICK_BUILD.store(on, Ordering::Relaxed);
}

/// Emits C99 from `source` and compiles it to a native executable at `out_path` via `clang`.
pub fn compile_general_native(
    source: &str,
    filename: &str,
    out_path: &Path,
) -> Result<AotBuildReport, LangError> {
    let c_code = emit_general_c99(source, filename)?;
    let c_bytes = c_code.len();

    let resolved_out = if cfg!(windows) && out_path.extension().is_none() {
        out_path.with_extension("exe")
    } else {
        out_path.to_path_buf()
    };

    if let Some(parent) = resolved_out.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| {
                LangError::RuntimeError(format!(
                    "Failed to create output directory `{}`: {e}",
                    parent.display()
                ))
            })?;
        }
    }

    let temp_dir = private_temp_dir()?;
    let temp_c = temp_dir.join("program.c");
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp_c)
        .and_then(|mut f| std::io::Write::write_all(&mut f, c_code.as_bytes()));
    if let Err(e) = written {
        let _ = std::fs::remove_dir_all(&temp_dir);
        return Err(LangError::RuntimeError(format!(
            "Failed to write temporary C99 file `{}`: {e}",
            temp_c.display()
        )));
    }

    let mut cmd = Command::new("clang");
    if QUICK_BUILD.load(Ordering::Relaxed) {
        cmd.args(["-std=c99", "-O2", "-Wall", "-Wextra"]);
    } else {
        cmd.args(["-std=c99", "-O3", "-g", "-Wall", "-Wextra"]);
    }
    cmd.arg(&temp_c).arg("-o").arg(&resolved_out);
    // `-pthread`: the dynamic runtime runs the program on a thread with a large stack.
    #[cfg(not(windows))]
    cmd.args(["-lm", "-pthread"]);

    let output = cmd.output();
    let _ = std::fs::remove_dir_all(&temp_dir);

    let output = output.map_err(|e| {
        LangError::RuntimeError(format!(
            "Failed to invoke `clang` for native AOT build: {e}"
        ))
    })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(LangError::RuntimeError(format!(
            "clang C99 compilation failed (exit {:?}):\n{stderr}",
            output.status.code()
        )));
    }

    let binary_bytes = std::fs::metadata(&resolved_out)
        .map(|m| m.len())
        .map_err(|e| {
            LangError::RuntimeError(format!(
                "Failed to read compiled binary `{}`: {e}",
                resolved_out.display()
            ))
        })?;

    Ok(AotBuildReport {
        output_path: resolved_out,
        c_bytes,
        binary_bytes,
    })
}

/// A new directory only this user can read, created exclusively (an existing path, even one
/// planted by another user, is never reused) under the system temporary directory.
fn private_temp_dir() -> Result<std::path::PathBuf, LangError> {
    let base = std::env::temp_dir();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let mut last_err = None;
    for _ in 0..64 {
        let uniq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = base.join(format!(
            "ahsare_build_{}_{nanos:08x}_{uniq}",
            std::process::id()
        ));
        // Only Unix sets a mode; elsewhere the builder is not mutated.
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        match builder.create(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => last_err = Some(e),
            Err(e) => {
                return Err(LangError::RuntimeError(format!(
                    "Failed to create a temporary build directory in `{}`: {e}",
                    base.display()
                )))
            }
        }
    }
    Err(LangError::RuntimeError(format!(
        "Failed to create a temporary build directory in `{}`: {}",
        base.display(),
        last_err.map_or_else(|| "too many attempts".to_string(), |e| e.to_string())
    )))
}

#[cfg(all(test, unix))]
mod temp_dir_tests {
    #[test]
    fn build_directories_are_private_and_unique() {
        use std::os::unix::fs::PermissionsExt;
        let a = super::private_temp_dir().unwrap();
        let b = super::private_temp_dir().unwrap();
        assert_ne!(a, b);
        let mode = std::fs::metadata(&a).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
        std::fs::remove_dir_all(&a).unwrap();
        std::fs::remove_dir_all(&b).unwrap();
    }
}

fn validate_aot_subset(program: &Program) -> Result<(), LangError> {
    let user_fns: HashSet<&str> = program.functions.iter().map(|f| f.name.as_str()).collect();
    let user_fns = &user_fns;
    if !program.views.is_empty() || !program.routes.is_empty() {
        return Err(LangError::RuntimeError(
            "AOT C99 does not yet support interactive `view` or `route` declarations".into(),
        ));
    }
    if !program.models.is_empty() {
        return Err(LangError::RuntimeError(
            "AOT C99 does not yet support `model` / `yapı` struct declarations".into(),
        ));
    }
    // The typed backend calls `main` after the script's statements and no other function.
    // `ahsare run` prefers `ana`, and with neither it calls the first function when that one
    // takes no argument and nothing was printed; both are the dynamic backend's.
    let has = |name: &str| program.functions.iter().any(|f| f.name == name);
    let first_is_entry = program
        .functions
        .first()
        .is_some_and(|f| f.params.is_empty() && !crate::desugar::generated_fn(&f.name));
    if has("ana") || (!has("main") && first_is_entry) {
        return Err(LangError::RuntimeError(
            "AOT C99 typed backend: the entry function is not `main`".into(),
        ));
    }
    let script = crate::desugar::script_level_names(program);
    if crate::desugar::functions_use_script_names(program, &script) {
        return Err(LangError::RuntimeError(
            "AOT C99 typed backend: a function uses a name bound by the script's statements".into(),
        ));
    }
    for g in &program.globals {
        validate_expr_subset(&g.init, user_fns)?;
    }
    for f in &program.functions {
        validate_stmts_subset(&f.body, user_fns)?;
    }
    validate_stmts_subset(&program.top_stmts, user_fns)?;
    Ok(())
}

fn validate_stmts_subset(stmts: &[Stmt], user_fns: &HashSet<&str>) -> Result<(), LangError> {
    for stmt in stmts {
        match stmt {
            Stmt::Let { value, .. }
            | Stmt::Assign { value, .. }
            | Stmt::CompoundAssign { value, .. } => validate_expr_subset(value, user_fns)?,
            Stmt::IndexAssign { .. } | Stmt::FieldAssign { .. } => {
                return Err(LangError::RuntimeError(
                    "AOT C99 does not yet support List, Map, or Model mutation".into(),
                ));
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                validate_expr_subset(cond, user_fns)?;
                validate_stmts_subset(then_body, user_fns)?;
                validate_stmts_subset(else_body, user_fns)?;
            }
            Stmt::While { cond, body, .. } => {
                validate_expr_subset(cond, user_fns)?;
                validate_stmts_subset(body, user_fns)?;
            }
            Stmt::For { iter, body, .. } => {
                match iter {
                    Expr::Range { start, end, .. } => {
                        validate_expr_subset(start, user_fns)?;
                        validate_expr_subset(end, user_fns)?;
                    }
                    _ => {
                        return Err(LangError::RuntimeError(
                            "AOT C99 only supports `for ... in start..end` integer range loops"
                                .into(),
                        ));
                    }
                }
                validate_stmts_subset(body, user_fns)?;
            }
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    validate_expr_subset(v, user_fns)?;
                }
            }
            Stmt::Expr { expr, .. } => validate_expr_subset(expr, user_fns)?,
            Stmt::Break { .. } | Stmt::Continue { .. } => {}
            Stmt::Try { .. } | Stmt::Raise { .. } => {
                return Err(LangError::RuntimeError(
                    "AOT C99 does not yet support `try` / `raise` in the typed backend".into(),
                ))
            }
        }
    }
    Ok(())
}

fn validate_expr_subset(expr: &Expr, user_fns: &HashSet<&str>) -> Result<(), LangError> {
    match expr {
        Expr::IntLit(_, _)
        | Expr::FloatLit(_, _)
        | Expr::BoolLit(_, _)
        | Expr::StrLit(_, _)
        | Expr::UnitLit(_)
        | Expr::QtyLit { .. }
        | Expr::Var(_, _) => Ok(()),
        Expr::StrInterp(parts, _) => {
            for p in parts {
                if let InterpPart::Expr(e) = p {
                    validate_expr_subset(e, user_fns)?;
                }
            }
            Ok(())
        }
        Expr::Unary { expr, .. } | Expr::Secret { expr, .. } => {
            validate_expr_subset(expr, user_fns)
        }
        Expr::Binary { left, right, .. } => {
            validate_expr_subset(left, user_fns)?;
            validate_expr_subset(right, user_fns)
        }
        Expr::Print { args, .. } => {
            for a in args {
                validate_expr_subset(a, user_fns)?;
            }
            Ok(())
        }
        Expr::Call { name, args, .. } => {
            if matches!(
                name.as_str(),
                "json_encode"
                    | "json_decode"
                    | "json_decode_exact"
                    | "table_insert"
                    | "table_all"
                    | "table_count"
                    | "file_read"
                    | "file_write"
                    | "tensor_t158_bench"
            ) || (name == "tool" && !user_fns.contains("tool"))
                || crate::pyrt::is_builtin(name)
            {
                return Err(LangError::RuntimeError(format!(
                    "AOT C99 does not yet support dynamic runtime builtin `{name}`"
                )));
            }
            if stdlib::is_stdlib_function(name) && !user_fns.contains(name.as_str()) {
                return Err(LangError::RuntimeError(format!(
                    "AOT C99 does not yet support standard-library function `{name}`"
                )));
            }
            if matches!(name.as_str(), "min" | "max") && args.len() != 2 {
                return Err(LangError::RuntimeError(format!(
                    "AOT C99 only supports two-argument `{name}(a, b)`"
                )));
            }
            for a in args {
                validate_expr_subset(a, user_fns)?;
            }
            Ok(())
        }
        Expr::ListLit(_, _) => Err(LangError::RuntimeError(
            "AOT C99 does not yet support dynamic List literals".into(),
        )),
        Expr::Cond {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            validate_expr_subset(cond, user_fns)?;
            validate_expr_subset(then_expr, user_fns)?;
            validate_expr_subset(else_expr, user_fns)
        }
        Expr::ListComp { .. } => Err(LangError::RuntimeError(
            "AOT C99 does not yet support list comprehensions".into(),
        )),
        Expr::MapLit(_, _) => Err(LangError::RuntimeError(
            "AOT C99 does not yet support dynamic Map literals".into(),
        )),
        Expr::Range { .. } => Err(LangError::RuntimeError(
            "AOT C99 does not yet support range values outside `for` loops".into(),
        )),
        Expr::Index { .. } => Err(LangError::RuntimeError(
            "AOT C99 does not yet support dynamic indexing".into(),
        )),
        Expr::FieldAccess { .. } | Expr::ModelInit { .. } => Err(LangError::RuntimeError(
            "AOT C99 does not yet support `model` structs".into(),
        )),
        Expr::MethodCall { method, .. } => Err(LangError::RuntimeError(format!(
            "AOT C99 does not yet support method call `.{method}()`"
        ))),
    }
}

fn ctype_from_ann(ann: &TypeAnn) -> Result<CType, LangError> {
    match ann {
        TypeAnn::Int64 => Ok(CType::I64),
        TypeAnn::Float64 | TypeAnn::Qty(_) => Ok(CType::F64),
        TypeAnn::Bool => Ok(CType::Bool),
        TypeAnn::Str => Ok(CType::Str),
        TypeAnn::Unit => Ok(CType::Void),
        TypeAnn::Secret(inner) => ctype_from_ann(inner),
        TypeAnn::List | TypeAnn::ListOf(_) | TypeAnn::Map | TypeAnn::Model(_) => {
            Err(LangError::RuntimeError(
                "AOT C99 does not yet support List, Map, or Model type annotations".into(),
            ))
        }
    }
}

fn infer_program_types(program: &Program) -> Result<HashMap<String, FnTypeSig>, LangError> {
    let mut fn_sigs = HashMap::new();
    for f in &program.functions {
        let mut params = Vec::with_capacity(f.params.len());
        for p in &f.params {
            params.push(match &p.ty {
                Some(ann) => ctype_from_ann(ann)?,
                None => CType::Unknown,
            });
        }
        let ret = match &f.return_type {
            Some(ann) => ctype_from_ann(ann)?,
            None => CType::Unknown,
        };
        fn_sigs.insert(f.name.clone(), FnTypeSig { params, ret });
    }

    // Fixed-point type inference over globals, functions, and top_stmts
    for _ in 0..8 {
        let prev = fn_sigs.clone();
        let mut global_env: HashMap<String, CType> = HashMap::new();
        for g in &program.globals {
            let mut ty = match &g.ty {
                Some(ann) => ctype_from_ann(ann)?,
                None => CType::Unknown,
            };
            let init_ty = infer_and_propagate_expr(&g.init, &mut global_env, &mut fn_sigs);
            ty = ty.join(init_ty);
            global_env.insert(g.name.clone(), ty);
        }

        for f in &program.functions {
            let mut env = global_env.clone();
            let sig = fn_sigs.get(&f.name).cloned().unwrap();
            for (p, &pt) in f.params.iter().zip(sig.params.iter()) {
                env.insert(p.name.clone(), pt);
            }
            let mut ret_ty = sig.ret;
            infer_and_propagate_stmts(&f.body, &mut env, &mut fn_sigs, &mut ret_ty);

            // Propagate any parameter type refinements back to fn_sigs
            let mut new_params = sig.params.clone();
            for (i, p) in f.params.iter().enumerate() {
                if let Some(&t) = env.get(&p.name) {
                    new_params[i] = new_params[i].join(t);
                }
            }
            if let Some(entry) = fn_sigs.get_mut(&f.name) {
                entry.params = new_params;
                entry.ret = ret_ty;
            }
        }

        if !program.top_stmts.is_empty() {
            let mut env = global_env.clone();
            let mut dummy_ret = CType::Void;
            infer_and_propagate_stmts(&program.top_stmts, &mut env, &mut fn_sigs, &mut dummy_ret);
        }

        if fn_sigs == prev {
            break;
        }
    }

    // Finalize unresolved Unknown types: params -> I64, returns -> Void
    for sig in fn_sigs.values_mut() {
        for p in &mut sig.params {
            if *p == CType::Unknown {
                *p = CType::I64;
            }
        }
        if sig.ret == CType::Unknown {
            sig.ret = CType::Void;
        }
    }

    Ok(fn_sigs)
}

fn infer_and_propagate_stmts(
    stmts: &[Stmt],
    env: &mut HashMap<String, CType>,
    fn_sigs: &mut HashMap<String, FnTypeSig>,
    fn_ret: &mut CType,
) {
    for stmt in stmts {
        match stmt {
            Stmt::Let {
                name, ty, value, ..
            } => {
                let mut vty = infer_and_propagate_expr(value, env, fn_sigs);
                if let Some(ann) = ty {
                    if let Ok(ct) = ctype_from_ann(ann) {
                        vty = ct.join(vty);
                    }
                }
                env.insert(name.clone(), vty);
            }
            Stmt::Assign { name, value, .. } => {
                let vty = infer_and_propagate_expr(value, env, fn_sigs);
                let prev = env.get(name).copied().unwrap_or(CType::Unknown);
                env.insert(name.clone(), prev.join(vty));
            }
            Stmt::CompoundAssign { name, value, .. } => {
                let vty = infer_and_propagate_expr(value, env, fn_sigs);
                let prev = env.get(name).copied().unwrap_or(CType::Unknown);
                env.insert(name.clone(), prev.join(vty));
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                let _ = infer_and_propagate_expr(cond, env, fn_sigs);
                infer_and_propagate_stmts(then_body, env, fn_sigs, fn_ret);
                infer_and_propagate_stmts(else_body, env, fn_sigs, fn_ret);
            }
            Stmt::While { cond, body, .. } => {
                let _ = infer_and_propagate_expr(cond, env, fn_sigs);
                infer_and_propagate_stmts(body, env, fn_sigs, fn_ret);
            }
            Stmt::For {
                var, iter, body, ..
            } => {
                if let Expr::Range { start, end, .. } = iter {
                    let _ = infer_and_propagate_expr(start, env, fn_sigs);
                    let _ = infer_and_propagate_expr(end, env, fn_sigs);
                }
                env.insert(var.clone(), CType::I64);
                infer_and_propagate_stmts(body, env, fn_sigs, fn_ret);
            }
            Stmt::Return { value, .. } => {
                if let Some(expr) = value {
                    let rty = infer_and_propagate_expr(expr, env, fn_sigs);
                    *fn_ret = fn_ret.join(rty);
                } else if *fn_ret == CType::Unknown {
                    *fn_ret = CType::Void;
                }
            }
            Stmt::Expr { expr, .. } => {
                let _ = infer_and_propagate_expr(expr, env, fn_sigs);
            }
            Stmt::IndexAssign { .. }
            | Stmt::FieldAssign { .. }
            | Stmt::Try { .. }
            | Stmt::Raise { .. }
            | Stmt::Break { .. }
            | Stmt::Continue { .. } => {}
        }
    }
}

fn infer_and_propagate_expr(
    expr: &Expr,
    env: &mut HashMap<String, CType>,
    fn_sigs: &mut HashMap<String, FnTypeSig>,
) -> CType {
    match expr {
        Expr::IntLit(_, _) => CType::I64,
        Expr::FloatLit(_, _) | Expr::QtyLit { .. } => CType::F64,
        Expr::BoolLit(_, _) => CType::Bool,
        Expr::StrLit(_, _) => CType::Str,
        Expr::StrInterp(parts, _) => {
            for p in parts {
                if let InterpPart::Expr(e) = p {
                    let _ = infer_and_propagate_expr(e, env, fn_sigs);
                }
            }
            CType::Str
        }
        Expr::UnitLit(_) => CType::Void,
        Expr::Var(name, _) => env.get(name).copied().unwrap_or(CType::Unknown),
        Expr::Secret { expr, .. } => infer_and_propagate_expr(expr, env, fn_sigs),
        Expr::Cond {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            let _ = infer_and_propagate_expr(cond, env, fn_sigs);
            let t = infer_and_propagate_expr(then_expr, env, fn_sigs);
            let e = infer_and_propagate_expr(else_expr, env, fn_sigs);
            t.join(e)
        }
        Expr::Unary { op, expr, .. } => {
            let inner = infer_and_propagate_expr(expr, env, fn_sigs);
            match op {
                UnaryOp::Neg => inner,
                UnaryOp::Not => CType::Bool,
            }
        }
        Expr::Binary {
            op, left, right, ..
        } => {
            let lt = infer_and_propagate_expr(left, env, fn_sigs);
            let rt = infer_and_propagate_expr(right, env, fn_sigs);
            match op {
                BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                    let joined = lt.join(rt);
                    if let Expr::Var(v, _) = left.as_ref() {
                        if let Some(slot) = env.get_mut(v) {
                            *slot = slot.join(joined);
                        }
                    }
                    if let Expr::Var(v, _) = right.as_ref() {
                        if let Some(slot) = env.get_mut(v) {
                            *slot = slot.join(joined);
                        }
                    }
                    joined
                }
                BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                    let joined = lt.join(rt);
                    if let Expr::Var(v, _) = left.as_ref() {
                        if let Some(slot) = env.get_mut(v) {
                            *slot = slot.join(joined);
                        }
                    }
                    if let Expr::Var(v, _) = right.as_ref() {
                        if let Some(slot) = env.get_mut(v) {
                            *slot = slot.join(joined);
                        }
                    }
                    CType::Bool
                }
                BinOp::And | BinOp::Or => CType::Bool,
            }
        }
        Expr::Print { args, .. } => {
            for a in args {
                let _ = infer_and_propagate_expr(a, env, fn_sigs);
            }
            CType::Void
        }
        Expr::Call { name, args, .. } => {
            let mut arg_tys = Vec::with_capacity(args.len());
            for a in args {
                arg_tys.push(infer_and_propagate_expr(a, env, fn_sigs));
            }
            match name.as_str() {
                "abs" => arg_tys.first().copied().unwrap_or(CType::I64),
                "min" | "max" => {
                    let a = arg_tys.first().copied().unwrap_or(CType::I64);
                    let b = arg_tys.get(1).copied().unwrap_or(CType::I64);
                    a.join(b)
                }
                _ => {
                    if let Some(sig) = fn_sigs.get_mut(name) {
                        for (p_slot, arg_t) in sig.params.iter_mut().zip(arg_tys.iter()) {
                            *p_slot = p_slot.join(*arg_t);
                        }
                        sig.ret
                    } else {
                        CType::Unknown
                    }
                }
            }
        }
        _ => CType::Unknown,
    }
}

fn infer_expr_type(
    expr: &Expr,
    env: &HashMap<String, CType>,
    fn_sigs: &HashMap<String, FnTypeSig>,
) -> CType {
    match expr {
        Expr::IntLit(_, _) => CType::I64,
        Expr::FloatLit(_, _) | Expr::QtyLit { .. } => CType::F64,
        Expr::BoolLit(_, _) => CType::Bool,
        Expr::StrLit(_, _) | Expr::StrInterp(_, _) => CType::Str,
        Expr::UnitLit(_) | Expr::Print { .. } => CType::Void,
        Expr::Var(name, _) => env.get(name).copied().unwrap_or(CType::I64),
        Expr::Secret { expr, .. } => infer_expr_type(expr, env, fn_sigs),
        Expr::Cond {
            then_expr,
            else_expr,
            ..
        } => {
            infer_expr_type(then_expr, env, fn_sigs).join(infer_expr_type(else_expr, env, fn_sigs))
        }
        Expr::Unary { op, expr, .. } => match op {
            UnaryOp::Neg => infer_expr_type(expr, env, fn_sigs),
            UnaryOp::Not => CType::Bool,
        },
        Expr::Binary {
            op, left, right, ..
        } => match op {
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                infer_expr_type(left, env, fn_sigs).join(infer_expr_type(right, env, fn_sigs))
            }
            BinOp::Eq
            | BinOp::Ne
            | BinOp::Lt
            | BinOp::Le
            | BinOp::Gt
            | BinOp::Ge
            | BinOp::And
            | BinOp::Or => CType::Bool,
        },
        Expr::Call { name, args, .. } => match name.as_str() {
            "abs" => args
                .first()
                .map(|a| infer_expr_type(a, env, fn_sigs))
                .unwrap_or(CType::I64),
            "min" | "max" => {
                let a = args
                    .first()
                    .map(|x| infer_expr_type(x, env, fn_sigs))
                    .unwrap_or(CType::I64);
                let b = args
                    .get(1)
                    .map(|x| infer_expr_type(x, env, fn_sigs))
                    .unwrap_or(CType::I64);
                a.join(b)
            }
            _ => fn_sigs
                .get(name)
                .map(|s| {
                    if s.ret == CType::Unknown {
                        CType::I64
                    } else {
                        s.ret
                    }
                })
                .unwrap_or(CType::I64),
        },
        _ => CType::I64,
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_stmts(
    stmts: &[Stmt],
    indent: usize,
    fn_ret: CType,
    filename: &str,
    env: &mut HashMap<String, CType>,
    scope_stack: &mut Vec<HashSet<String>>,
    fn_sigs: &HashMap<String, FnTypeSig>,
    helpers: &mut HelperUsage,
    temp_id: &mut usize,
    out: &mut String,
) -> Result<(), LangError> {
    let pad = "    ".repeat(indent);
    for stmt in stmts {
        let line = stmt_line(stmt).max(1);
        let _ = writeln!(out, "#line {line} \"{filename}\"");
        match stmt {
            Stmt::Let {
                name, ty, value, ..
            } => {
                let mut vty = infer_expr_type(value, env, fn_sigs);
                if let Some(ann) = ty {
                    vty = ctype_from_ann(ann)?.join(vty);
                }
                if vty == CType::Unknown || vty == CType::Void {
                    vty = CType::I64;
                }
                let val_c = emit_expr(value, vty, env, fn_sigs, helpers)?;
                let cname = sanitize_var_ident(name);
                let already_in_curr_scope = scope_stack
                    .last()
                    .map(|s| s.contains(name))
                    .unwrap_or(false)
                    && env.get(name).copied() == Some(vty);
                env.insert(name.clone(), vty);
                if already_in_curr_scope {
                    let _ = writeln!(out, "{pad}{cname} = {val_c};");
                } else {
                    if let Some(top) = scope_stack.last_mut() {
                        top.insert(name.clone());
                    }
                    if is_inexact_type(vty) {
                        helpers.inexact = true;
                    }
                    let _ = writeln!(out, "{pad}{} {cname} = {val_c};", vty.c_name());
                    let _ = writeln!(out, "{pad}(void){cname};");
                }
            }
            Stmt::Assign { name, value, .. } => {
                let vty = env
                    .get(name)
                    .copied()
                    .unwrap_or_else(|| infer_expr_type(value, env, fn_sigs));
                let val_c = emit_expr(value, vty, env, fn_sigs, helpers)?;
                let cname = sanitize_var_ident(name);
                let _ = writeln!(out, "{pad}{cname} = {val_c};");
            }
            Stmt::CompoundAssign {
                name, op, value, ..
            } => {
                let vty = env
                    .get(name)
                    .copied()
                    .unwrap_or_else(|| infer_expr_type(value, env, fn_sigs));
                let val_c = emit_expr(value, vty, env, fn_sigs, helpers)?;
                let cname = sanitize_var_ident(name);
                let bin = op.bin_op();
                if vty == CType::F64 {
                    helpers.inexact = true;
                    if bin == BinOp::Rem {
                        helpers.fmod = true;
                        let _ = writeln!(out, "{pad}{cname} = fmod({cname}, {val_c});");
                    } else {
                        let _ = writeln!(out, "{pad}{cname} {}= {val_c};", bin.as_str());
                    }
                } else {
                    helpers.checked_int = true;
                    let _ = writeln!(
                        out,
                        "{pad}{cname} = {}({cname}, {val_c});",
                        checked_int_fn(bin)
                    );
                }
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                let cond_c = emit_expr(cond, CType::Bool, env, fn_sigs, helpers)?;
                let _ = writeln!(out, "{pad}if ({}) {{", strip_outer_parens(&cond_c));
                scope_stack.push(HashSet::new());
                let mut then_env = env.clone();
                emit_stmts(
                    then_body,
                    indent + 1,
                    fn_ret,
                    filename,
                    &mut then_env,
                    scope_stack,
                    fn_sigs,
                    helpers,
                    temp_id,
                    out,
                )?;
                scope_stack.pop();
                if else_body.is_empty() {
                    let _ = writeln!(out, "{pad}}}");
                } else {
                    let _ = writeln!(out, "{pad}}} else {{");
                    scope_stack.push(HashSet::new());
                    let mut else_env = env.clone();
                    emit_stmts(
                        else_body,
                        indent + 1,
                        fn_ret,
                        filename,
                        &mut else_env,
                        scope_stack,
                        fn_sigs,
                        helpers,
                        temp_id,
                        out,
                    )?;
                    scope_stack.pop();
                    let _ = writeln!(out, "{pad}}}");
                }
            }
            Stmt::While { cond, body, .. } => {
                let cond_c = emit_expr(cond, CType::Bool, env, fn_sigs, helpers)?;
                helpers.checked_int = true;
                let id = *temp_id;
                *temp_id += 1;
                let count = format!("_ahs_n_{id}");
                let _ = writeln!(out, "{pad}long {count} = 0;");
                let _ = writeln!(out, "{pad}while ({}) {{", strip_outer_parens(&cond_c));
                let _ = writeln!(
                    out,
                    "{pad}    if (++{count} > AHS_MAX_LOOP_ITERATIONS) _ahs_loop_limit();"
                );
                scope_stack.push(HashSet::new());
                let mut body_env = env.clone();
                emit_stmts(
                    body,
                    indent + 1,
                    fn_ret,
                    filename,
                    &mut body_env,
                    scope_stack,
                    fn_sigs,
                    helpers,
                    temp_id,
                    out,
                )?;
                scope_stack.pop();
                let _ = writeln!(out, "{pad}}}");
            }
            Stmt::For {
                var, iter, body, ..
            } => {
                let Expr::Range { start, end, .. } = iter else {
                    return Err(LangError::RuntimeError(
                        "AOT C99 only supports `for ... in start..end` integer range loops".into(),
                    ));
                };
                let start_c = emit_expr(start, CType::I64, env, fn_sigs, helpers)?;
                let end_c = emit_expr(end, CType::I64, env, fn_sigs, helpers)?;
                let id = *temp_id;
                *temp_id += 1;
                let end_var = format!("_ahs_end_{id}");
                let loop_var = sanitize_var_ident(var);
                let _ = writeln!(out, "{pad}{{");
                let _ = writeln!(out, "{pad}    int64_t {end_var} = {end_c};");
                let _ = writeln!(out, "{pad}    long _ahs_n_{id} = 0;");
                let _ = writeln!(
                    out,
                    "{pad}    for (int64_t {loop_var} = {start_c}; {loop_var} < {end_var}; {loop_var}++) {{"
                );
                let _ = writeln!(out, "{pad}        (void){loop_var};");
                helpers.checked_int = true;
                let _ = writeln!(
                    out,
                    "{pad}        if (++_ahs_n_{id} > AHS_MAX_LOOP_ITERATIONS) _ahs_loop_limit();"
                );
                let mut body_env = env.clone();
                body_env.insert(var.clone(), CType::I64);
                let mut loop_scope = HashSet::new();
                loop_scope.insert(var.clone());
                scope_stack.push(loop_scope);
                emit_stmts(
                    body,
                    indent + 2,
                    fn_ret,
                    filename,
                    &mut body_env,
                    scope_stack,
                    fn_sigs,
                    helpers,
                    temp_id,
                    out,
                )?;
                scope_stack.pop();
                let _ = writeln!(out, "{pad}    }}");
                let _ = writeln!(out, "{pad}}}");
            }
            Stmt::Return { value, .. } => match (value, fn_ret) {
                (Some(expr), CType::Void) => {
                    let e = emit_expr(expr, CType::I64, env, fn_sigs, helpers)?;
                    let _ = writeln!(out, "{pad}(void)({e});");
                    let _ = writeln!(out, "{pad}return;");
                }
                (Some(expr), ret_ty) => {
                    let e = emit_expr(expr, ret_ty, env, fn_sigs, helpers)?;
                    let _ = writeln!(out, "{pad}return {e};");
                }
                (None, CType::Void) => {
                    let _ = writeln!(out, "{pad}return;");
                }
                (None, ret_ty) => {
                    let _ = writeln!(out, "{pad}return {};", ret_ty.zero_lit());
                }
            },
            Stmt::Expr { expr, .. } => {
                if let Expr::Print { args, .. } = expr {
                    emit_print_stmt(args, &pad, env, fn_sigs, helpers, out)?;
                } else {
                    let ety = infer_expr_type(expr, env, fn_sigs);
                    let e = emit_expr(expr, ety, env, fn_sigs, helpers)?;
                    if ety == CType::Void {
                        let _ = writeln!(out, "{pad}{e};");
                    } else {
                        let _ = writeln!(out, "{pad}(void)({e});");
                    }
                }
            }
            Stmt::Break { .. } => {
                let _ = writeln!(out, "{pad}break;");
            }
            Stmt::Continue { .. } => {
                let _ = writeln!(out, "{pad}continue;");
            }
            Stmt::IndexAssign { .. }
            | Stmt::FieldAssign { .. }
            | Stmt::Try { .. }
            | Stmt::Raise { .. } => {
                return Err(LangError::RuntimeError(
                    "AOT C99 does not yet support List, Map, or Model mutation".into(),
                ));
            }
        }
    }
    Ok(())
}

fn emit_print_stmt(
    args: &[Expr],
    pad: &str,
    env: &HashMap<String, CType>,
    fn_sigs: &HashMap<String, FnTypeSig>,
    helpers: &mut HelperUsage,
    out: &mut String,
) -> Result<(), LangError> {
    for (i, arg) in args.iter().enumerate() {
        if i > 0 {
            let _ = writeln!(out, "{pad}putchar(' ');");
        }
        if let Expr::StrInterp(parts, _) = arg {
            for part in parts {
                match part {
                    InterpPart::Lit(s) => {
                        let escaped = escape_c_string(s);
                        let _ = writeln!(out, "{pad}fputs(\"{escaped}\", stdout);");
                    }
                    InterpPart::Expr(inner) => {
                        emit_print_value(inner, pad, env, fn_sigs, helpers, out)?;
                    }
                }
            }
        } else {
            emit_print_value(arg, pad, env, fn_sigs, helpers, out)?;
        }
    }
    let _ = writeln!(out, "{pad}putchar('\\n');");
    Ok(())
}

fn emit_print_value(
    expr: &Expr,
    pad: &str,
    env: &HashMap<String, CType>,
    fn_sigs: &HashMap<String, FnTypeSig>,
    helpers: &mut HelperUsage,
    out: &mut String,
) -> Result<(), LangError> {
    let ty = infer_expr_type(expr, env, fn_sigs);
    let c_expr = emit_expr(expr, ty, env, fn_sigs, helpers)?;
    match ty {
        CType::Unknown | CType::I64 => {
            let _ = writeln!(out, "{pad}printf(\"%lld\", (long long)({c_expr}));");
        }
        CType::F64 => {
            helpers.inexact = true;
            let _ = writeln!(out, "{pad}printf(\"%g\", (double)({c_expr}));");
        }
        CType::Bool => {
            let _ = writeln!(
                out,
                "{pad}fputs(({c_expr}) ? \"true\" : \"false\", stdout);"
            );
        }
        CType::Str => {
            let _ = writeln!(out, "{pad}fputs({c_expr}, stdout);");
        }
        CType::Void => {
            let _ = writeln!(out, "{pad}{c_expr};");
            let _ = writeln!(out, "{pad}fputs(\"()\", stdout);");
        }
    }
    Ok(())
}

fn emit_expr(
    expr: &Expr,
    expected: CType,
    env: &HashMap<String, CType>,
    fn_sigs: &HashMap<String, FnTypeSig>,
    helpers: &mut HelperUsage,
) -> Result<String, LangError> {
    match expr {
        Expr::IntLit(n, _) => {
            if expected == CType::F64 {
                Ok(format!("{n}.0"))
            } else if *n == i64::MIN {
                Ok("(-9223372036854775807LL - 1LL)".to_string())
            } else {
                Ok(format!("{n}LL"))
            }
        }
        Expr::FloatLit(f, _) => Ok(format_c_double(*f)),
        Expr::QtyLit { raw, .. } => {
            // Quantities print with their unit label; only the dynamic backend keeps it.
            helpers.inexact = true;
            Ok(format_c_double(*raw))
        }
        Expr::Cond {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            let then_ty = infer_expr_type(then_expr, env, fn_sigs);
            let else_ty = infer_expr_type(else_expr, env, fn_sigs);
            let numeric = |t: CType| matches!(t, CType::I64 | CType::F64);
            let compatible = then_ty == else_ty
                || then_ty == CType::Unknown
                || else_ty == CType::Unknown
                || (numeric(then_ty) && numeric(else_ty));
            if !compatible {
                // `"Fizz" if c else 7`: one C type cannot hold both branches; the dynamic
                // backend compiles it instead.
                return Err(LangError::RuntimeError(
                    "conditional branches of different types".into(),
                ));
            }
            let joined = then_ty.join(else_ty);
            let branch_ty = if expected == CType::F64 {
                CType::F64
            } else {
                joined
            };
            let c = emit_expr(cond, CType::Bool, env, fn_sigs, helpers)?;
            let t = emit_expr(then_expr, branch_ty, env, fn_sigs, helpers)?;
            let e = emit_expr(else_expr, branch_ty, env, fn_sigs, helpers)?;
            Ok(format!("({c} ? {t} : {e})"))
        }
        Expr::BoolLit(b, _) => Ok(if *b { "true" } else { "false" }.to_string()),
        Expr::StrLit(s, _) => Ok(format!("\"{}\"", escape_c_string(s))),
        Expr::StrInterp(parts, _) => {
            helpers.str_buf = true;
            let mut fmt = String::new();
            let mut c_args = Vec::new();
            for p in parts {
                match p {
                    InterpPart::Lit(s) => {
                        for ch in s.chars() {
                            if ch == '%' {
                                fmt.push_str("%%");
                            } else {
                                push_escaped_c_char(ch, &mut fmt);
                            }
                        }
                    }
                    InterpPart::Expr(inner) => {
                        let ty = infer_expr_type(inner, env, fn_sigs);
                        let ce = emit_expr(inner, ty, env, fn_sigs, helpers)?;
                        match ty {
                            CType::Unknown | CType::I64 => {
                                fmt.push_str("%lld");
                                c_args.push(format!("(long long)({ce})"));
                            }
                            CType::F64 => {
                                helpers.inexact = true;
                                fmt.push_str("%g");
                                c_args.push(format!("(double)({ce})"));
                            }
                            CType::Bool => {
                                fmt.push_str("%s");
                                c_args.push(format!("({ce}) ? \"true\" : \"false\""));
                            }
                            CType::Str => {
                                fmt.push_str("%s");
                                c_args.push(ce);
                            }
                            CType::Void => {
                                fmt.push_str("()");
                            }
                        }
                    }
                }
            }
            if c_args.is_empty() {
                Ok(format!("_ahs_fmt(\"{fmt}\")"))
            } else {
                Ok(format!("_ahs_fmt(\"{fmt}\", {})", c_args.join(", ")))
            }
        }
        Expr::UnitLit(_) => Ok("((void)0)".to_string()),
        Expr::Var(name, _) => {
            let cname = sanitize_var_ident(name);
            let actual = env.get(name).copied().unwrap_or(CType::I64);
            if expected == CType::F64 && actual == CType::I64 {
                Ok(format!("((double){cname})"))
            } else {
                Ok(cname)
            }
        }
        Expr::Secret { expr, .. } => emit_expr(expr, expected, env, fn_sigs, helpers),
        Expr::Unary { op, expr, .. } => {
            let ty = infer_expr_type(expr, env, fn_sigs);
            let inner = emit_expr(expr, ty, env, fn_sigs, helpers)?;
            match op {
                UnaryOp::Neg => {
                    let res = if ty == CType::F64 {
                        format!("(-({inner}))")
                    } else {
                        helpers.checked_int = true;
                        format!("_ahs_neg({inner})")
                    };
                    if expected == CType::F64 && ty == CType::I64 {
                        Ok(format!("((double){res})"))
                    } else {
                        Ok(res)
                    }
                }
                UnaryOp::Not => Ok(format!("(!({inner}))")),
            }
        }
        Expr::Binary {
            op, left, right, ..
        } => {
            let lt = infer_expr_type(left, env, fn_sigs);
            let rt = infer_expr_type(right, env, fn_sigs);
            let op_ty = lt.join(rt);
            if lt == CType::Str || rt == CType::Str {
                // String arithmetic beyond `+` (e.g. `"*" * n`) belongs to the dynamic backend.
                helpers.inexact = true;
            }
            match op {
                BinOp::Add if op_ty == CType::Str => {
                    helpers.str_buf = true;
                    helpers.inexact = true;
                    let l = emit_expr(left, CType::Str, env, fn_sigs, helpers)?;
                    let r = emit_expr(right, CType::Str, env, fn_sigs, helpers)?;
                    Ok(format!("_ahs_fmt(\"%s%s\", {l}, {r})"))
                }
                BinOp::Rem if op_ty == CType::F64 => {
                    helpers.fmod = true;
                    let l = emit_expr(left, CType::F64, env, fn_sigs, helpers)?;
                    let r = emit_expr(right, CType::F64, env, fn_sigs, helpers)?;
                    Ok(format!("fmod({l}, {r})"))
                }
                BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                    let target_ty = if expected == CType::F64 {
                        CType::F64
                    } else {
                        op_ty
                    };
                    let l = emit_expr(left, target_ty, env, fn_sigs, helpers)?;
                    let r = emit_expr(right, target_ty, env, fn_sigs, helpers)?;
                    if target_ty == CType::F64 {
                        // Float division by zero is an error in the interpreter.
                        helpers.inexact = true;
                        Ok(format!("({l} {} {r})", op.as_str()))
                    } else {
                        helpers.checked_int = true;
                        Ok(format!("{}({l}, {r})", checked_int_fn(*op)))
                    }
                }
                BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                    if op_ty == CType::Str {
                        helpers.strcmp = true;
                        let l = emit_expr(left, CType::Str, env, fn_sigs, helpers)?;
                        let r = emit_expr(right, CType::Str, env, fn_sigs, helpers)?;
                        Ok(format!("(strcmp({l}, {r}) {} 0)", op.as_str()))
                    } else {
                        let l = emit_expr(left, op_ty, env, fn_sigs, helpers)?;
                        let r = emit_expr(right, op_ty, env, fn_sigs, helpers)?;
                        Ok(format!("({l} {} {r})", op.as_str()))
                    }
                }
                BinOp::And => {
                    let l = emit_expr(left, CType::Bool, env, fn_sigs, helpers)?;
                    let r = emit_expr(right, CType::Bool, env, fn_sigs, helpers)?;
                    Ok(format!("({l} && {r})"))
                }
                BinOp::Or => {
                    let l = emit_expr(left, CType::Bool, env, fn_sigs, helpers)?;
                    let r = emit_expr(right, CType::Bool, env, fn_sigs, helpers)?;
                    Ok(format!("({l} || {r})"))
                }
            }
        }
        Expr::Call { name, args, .. } => match name.as_str() {
            "abs" => {
                let ty = infer_expr_type(&args[0], env, fn_sigs);
                let arg_c = emit_expr(&args[0], ty, env, fn_sigs, helpers)?;
                if ty == CType::F64 {
                    helpers.abs_f64 = true;
                    Ok(format!("_ahs_abs_f64({arg_c})"))
                } else {
                    helpers.abs_i64 = true;
                    helpers.checked_int = true;
                    Ok(format!("_ahs_abs_i64({arg_c})"))
                }
            }
            "min" => {
                let ty = infer_expr_type(&args[0], env, fn_sigs)
                    .join(infer_expr_type(&args[1], env, fn_sigs));
                let a = emit_expr(&args[0], ty, env, fn_sigs, helpers)?;
                let b = emit_expr(&args[1], ty, env, fn_sigs, helpers)?;
                if ty == CType::F64 {
                    helpers.min_f64 = true;
                    Ok(format!("_ahs_min_f64({a}, {b})"))
                } else {
                    helpers.min_i64 = true;
                    Ok(format!("_ahs_min_i64({a}, {b})"))
                }
            }
            "max" => {
                let ty = infer_expr_type(&args[0], env, fn_sigs)
                    .join(infer_expr_type(&args[1], env, fn_sigs));
                let a = emit_expr(&args[0], ty, env, fn_sigs, helpers)?;
                let b = emit_expr(&args[1], ty, env, fn_sigs, helpers)?;
                if ty == CType::F64 {
                    helpers.max_f64 = true;
                    Ok(format!("_ahs_max_f64({a}, {b})"))
                } else {
                    helpers.max_i64 = true;
                    Ok(format!("_ahs_max_i64({a}, {b})"))
                }
            }
            _ => {
                let sig = fn_sigs
                    .get(name)
                    .ok_or_else(|| LangError::UnknownSymbol(name.clone()))?;
                let mut rendered_args = Vec::with_capacity(args.len());
                for (i, a) in args.iter().enumerate() {
                    let p_ty = sig.params.get(i).copied().unwrap_or(CType::I64);
                    rendered_args.push(emit_expr(a, p_ty, env, fn_sigs, helpers)?);
                }
                let call = format!("{}({})", sanitize_fn_ident(name), rendered_args.join(", "));
                if expected == CType::F64 && sig.ret == CType::I64 {
                    Ok(format!("((double){call})"))
                } else {
                    Ok(call)
                }
            }
        },
        Expr::Print { args, .. } => {
            let _ = args;
            Err(LangError::RuntimeError(
                "AOT C99 only supports `print` / `println` as a statement".into(),
            ))
        }
        other => Err(LangError::RuntimeError(format!(
            "AOT C99 does not yet support expression `{other:?}`"
        ))),
    }
}

/// `true` when the body can end on an expression statement (other than `print`) whose value
/// the interpreter returns from the function.
fn implicit_value_return(body: &[Stmt]) -> bool {
    match body.last() {
        Some(Stmt::Expr { expr, .. }) => !matches!(expr, Expr::Print { .. }),
        Some(Stmt::If {
            then_body,
            else_body,
            ..
        }) => implicit_value_return(then_body) || implicit_value_return(else_body),
        _ => false,
    }
}

fn checked_int_fn(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "_ahs_add",
        BinOp::Sub => "_ahs_sub",
        BinOp::Mul => "_ahs_mul",
        BinOp::Div => "_ahs_div",
        _ => "_ahs_rem",
    }
}

const CHECKED_INT_HELPERS: &str = "\
static __attribute__((unused)) void _ahs_fail(const char* msg) {
    fflush(stdout);
    fprintf(stderr, \"error: %s\\n\", msg);
    exit(1);
}
static __attribute__((unused)) int _ahs_depth = 0;
static __attribute__((unused)) void _ahs_enter(const char* name) {
    if (++_ahs_depth > AHS_MAX_CALL_DEPTH) {
        fflush(stdout);
        fprintf(stderr, \"error: Maximum call depth (%d) exceeded calling `%s`\\n\", AHS_MAX_CALL_DEPTH, name);
        exit(1);
    }
}
static __attribute__((unused)) void _ahs_loop_limit(void) {
    fflush(stdout);
    fprintf(stderr, \"error: Loop iteration limit (%d) exceeded\\n\", AHS_MAX_LOOP_ITERATIONS);
    exit(1);
}
static inline __attribute__((unused)) int64_t _ahs_add(int64_t a, int64_t b) {
    int64_t r;
    if (__builtin_add_overflow(a, b, &r)) _ahs_fail(\"Integer overflow\");
    return r;
}
static inline __attribute__((unused)) int64_t _ahs_sub(int64_t a, int64_t b) {
    int64_t r;
    if (__builtin_sub_overflow(a, b, &r)) _ahs_fail(\"Integer overflow\");
    return r;
}
static inline __attribute__((unused)) int64_t _ahs_mul(int64_t a, int64_t b) {
    int64_t r;
    if (__builtin_mul_overflow(a, b, &r)) _ahs_fail(\"Integer overflow\");
    return r;
}
static inline __attribute__((unused)) int64_t _ahs_div(int64_t a, int64_t b) {
    if (b == 0) _ahs_fail(\"Division by zero\");
    if (a == INT64_MIN && b == -1) _ahs_fail(\"Integer overflow\");
    return a / b;
}
static inline __attribute__((unused)) int64_t _ahs_rem(int64_t a, int64_t b) {
    if (b == 0) _ahs_fail(\"Modulo by zero\");
    if (a == INT64_MIN && b == -1) _ahs_fail(\"Integer overflow\");
    return a % b;
}
static inline __attribute__((unused)) int64_t _ahs_neg(int64_t a) {
    if (a == INT64_MIN) _ahs_fail(\"Integer overflow on negation\");
    return -a;
}
";

fn emit_helpers(helpers: &HelperUsage, out: &mut String) {
    if helpers.checked_int {
        out.push_str(CHECKED_INT_HELPERS);
    }
    if helpers.abs_i64 {
        out.push_str(
            "static inline int64_t _ahs_abs_i64(int64_t x) { return x < 0 ? _ahs_neg(x) : x; }\n",
        );
    }
    if helpers.abs_f64 {
        out.push_str("static inline double _ahs_abs_f64(double x) { return x < 0.0 ? -x : x; }\n");
    }
    if helpers.min_i64 {
        out.push_str(
            "static inline int64_t _ahs_min_i64(int64_t a, int64_t b) { return a < b ? a : b; }\n",
        );
    }
    if helpers.min_f64 {
        out.push_str(
            "static inline double _ahs_min_f64(double a, double b) { return a < b ? a : b; }\n",
        );
    }
    if helpers.max_i64 {
        out.push_str(
            "static inline int64_t _ahs_max_i64(int64_t a, int64_t b) { return a > b ? a : b; }\n",
        );
    }
    if helpers.max_f64 {
        out.push_str(
            "static inline double _ahs_max_f64(double a, double b) { return a > b ? a : b; }\n",
        );
    }
    if helpers.str_buf {
        out.push_str(
            "static const char* _ahs_fmt(const char* fmt, ...) {\n\
             \x20   static char bufs[8][512];\n\
             \x20   static int idx = 0;\n\
             \x20   char* buf = bufs[idx];\n\
             \x20   idx = (idx + 1) & 7;\n\
             \x20   va_list ap;\n\
             \x20   va_start(ap, fmt);\n\
             \x20   vsnprintf(buf, 512, fmt, ap);\n\
             \x20   va_end(ap);\n\
             \x20   return buf;\n\
             }\n",
        );
    }
    if helpers.abs_i64
        || helpers.abs_f64
        || helpers.min_i64
        || helpers.min_f64
        || helpers.max_i64
        || helpers.max_f64
        || helpers.str_buf
    {
        out.push('\n');
    }
}

fn stmt_line(stmt: &Stmt) -> usize {
    stmt.line()
}

fn ends_with_return(stmts: &[Stmt]) -> bool {
    matches!(stmts.last(), Some(Stmt::Return { .. }))
}

fn collect_used_vars_stmts(stmts: &[Stmt], used: &mut HashSet<String>) {
    for stmt in stmts {
        match stmt {
            Stmt::Let { value, .. } => collect_used_vars_expr(value, used),
            Stmt::Assign { name, value, .. } | Stmt::CompoundAssign { name, value, .. } => {
                used.insert(name.clone());
                collect_used_vars_expr(value, used);
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                collect_used_vars_expr(cond, used);
                collect_used_vars_stmts(then_body, used);
                collect_used_vars_stmts(else_body, used);
            }
            Stmt::While { cond, body, .. } => {
                collect_used_vars_expr(cond, used);
                collect_used_vars_stmts(body, used);
            }
            Stmt::For { iter, body, .. } => {
                collect_used_vars_expr(iter, used);
                collect_used_vars_stmts(body, used);
            }
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    collect_used_vars_expr(v, used);
                }
            }
            Stmt::Expr { expr, .. } | Stmt::Raise { value: expr, .. } => {
                collect_used_vars_expr(expr, used)
            }
            Stmt::Try { body, handler, .. } => {
                collect_used_vars_stmts(body, used);
                collect_used_vars_stmts(handler, used);
            }
            Stmt::IndexAssign { .. }
            | Stmt::FieldAssign { .. }
            | Stmt::Break { .. }
            | Stmt::Continue { .. } => {}
        }
    }
}

fn collect_used_vars_expr(expr: &Expr, used: &mut HashSet<String>) {
    match expr {
        Expr::Var(name, _) => {
            used.insert(name.clone());
        }
        Expr::StrInterp(parts, _) => {
            for p in parts {
                if let InterpPart::Expr(e) = p {
                    collect_used_vars_expr(e, used);
                }
            }
        }
        Expr::Unary { expr, .. } | Expr::Secret { expr, .. } => {
            collect_used_vars_expr(expr, used);
        }
        Expr::Binary { left, right, .. } => {
            collect_used_vars_expr(left, used);
            collect_used_vars_expr(right, used);
        }
        Expr::Cond {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            collect_used_vars_expr(cond, used);
            collect_used_vars_expr(then_expr, used);
            collect_used_vars_expr(else_expr, used);
        }
        Expr::Call { args, .. } | Expr::Print { args, .. } => {
            for a in args {
                collect_used_vars_expr(a, used);
            }
        }
        Expr::Range { start, end, .. } => {
            collect_used_vars_expr(start, used);
            collect_used_vars_expr(end, used);
        }
        _ => {}
    }
}

fn format_c_double(f: f64) -> String {
    if f.fract() == 0.0 && f.abs() < 1e15 {
        format!("{f:.1}")
    } else {
        format!("{f}")
    }
}

fn escape_c_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        push_escaped_c_char(ch, &mut out);
    }
    out
}

fn push_escaped_c_char(ch: char, out: &mut String) {
    match ch {
        '"' => out.push_str("\\\""),
        '\\' => out.push_str("\\\\"),
        '\n' => out.push_str("\\n"),
        '\r' => out.push_str("\\r"),
        '\t' => out.push_str("\\t"),
        // `??x` is a trigraph in strict C99 and would silently rewrite string contents.
        '?' => out.push_str("\\?"),
        c if (c as u32) < 0x20 => {
            // Three-digit octal escapes stop at exactly three digits, unlike greedy `\x` escapes
            // that would swallow a following hex-digit character.
            let _ = write!(out, "\\{:03o}", c as u32);
        }
        c => out.push(c),
    }
}

fn sanitize_fn_ident(name: &str) -> String {
    if name == "main" {
        return "ahsare_user_main".to_string();
    }
    sanitize_c_ident(name)
}

fn sanitize_var_ident(name: &str) -> String {
    if name == "main" {
        return "ahs_v_main".to_string();
    }
    sanitize_c_ident(name)
}

fn sanitize_c_ident(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for (idx, ch) in name.chars().enumerate() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            if idx == 0 && ch.is_ascii_digit() {
                out.push('_');
            }
            out.push(ch);
        } else {
            let _ = write!(out, "_u{:x}_", ch as u32);
        }
    }
    if out.is_empty() || is_c_reserved(&out) {
        format!("ahs_{out}")
    } else {
        out
    }
}

fn is_c_reserved(name: &str) -> bool {
    matches!(
        name,
        "auto"
            | "break"
            | "case"
            | "char"
            | "const"
            | "continue"
            | "default"
            | "do"
            | "double"
            | "else"
            | "enum"
            | "extern"
            | "float"
            | "for"
            | "goto"
            | "if"
            | "inline"
            | "int"
            | "long"
            | "register"
            | "restrict"
            | "return"
            | "short"
            | "signed"
            | "sizeof"
            | "static"
            | "struct"
            | "switch"
            | "typedef"
            | "union"
            | "unsigned"
            | "void"
            | "volatile"
            | "while"
            | "bool"
            | "true"
            | "false"
            | "printf"
            | "snprintf"
            | "vsnprintf"
            | "putchar"
            | "fputs"
            | "strcmp"
            | "fmod"
            | "stdout"
            | "stderr"
            | "stdin"
            | "abs"
            | "min"
            | "max"
            | "exit"
            | "abort"
            | "malloc"
            | "free"
    ) || name.starts_with("_ahs_")
        || name.starts_with('_')
}

/// `(a == b)` → `a == b` when one pair of parentheses wraps the whole expression, so
/// `if ((a == b))` does not trip clang's `-Wparentheses-equality`.
fn strip_outer_parens(c: &str) -> &str {
    let Some(inner) = c.strip_prefix('(').and_then(|r| r.strip_suffix(')')) else {
        return c;
    };
    let mut depth = 0i32;
    for ch in inner.chars() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return c;
                }
            }
            _ => {}
        }
    }
    if depth == 0 {
        inner
    } else {
        c
    }
}

#[cfg(test)]
mod paren_tests {
    use super::strip_outer_parens;

    #[test]
    fn only_a_pair_around_the_whole_condition_is_removed() {
        assert_eq!(strip_outer_parens("(n == 0)"), "n == 0");
        assert_eq!(strip_outer_parens("(a) && (b)"), "(a) && (b)");
        assert_eq!(strip_outer_parens("x"), "x");
        assert_eq!(strip_outer_parens("((a))"), "(a)");
    }
}
