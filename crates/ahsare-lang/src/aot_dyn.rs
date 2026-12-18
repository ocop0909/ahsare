//! Dynamic C99 backend: compiles programs that use lists, strings, maps, models and the
//! standard library to native code.
//!
//! Every Ahsare value becomes a tagged `AV` handled by the embedded runtime
//! (`aot_runtime.c`), which mirrors the interpreter: value semantics for collections through
//! reference counting and copy-on-write, checked Int arithmetic, Rust-compatible rendering.
//! Expressions are lowered to single-assignment C temporaries evaluated left to right, so the
//! evaluation order (and therefore the output of side effects) matches the interpreter.
//!
//! Not supported here (reported as errors): `secret` values, views, routes, and the
//! table/file/tensor built-ins.

use crate::ast::*;
use crate::stdlib;
use crate::LangError;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

const RUNTIME_C: &str = include_str!("aot_runtime.c");

/// Built-ins the dynamic runtime implements, with their accepted argument counts.
const RUNTIME_BUILTINS: &[(&str, &[usize])] = &[
    ("len", &[1]),
    ("sum", &[1]),
    ("sorted", &[1]),
    ("reversed", &[1]),
    ("int", &[1]),
    ("float", &[1]),
    ("str", &[1]),
    ("gcd", &[2]),
    ("round", &[1, 2]),
    ("floor", &[1]),
    ("ceil", &[1]),
    ("sqrt", &[1]),
    ("pow", &[2]),
    (stdlib::POW_FN, &[2]),
    ("fmt", &[2]),
    (stdlib::BY_FN, &[1]),
    (stdlib::FMT_FN, &[2]),
    ("lcm", &[2]),
    ("counts", &[1]),
    ("zip", &[2]),
    ("enumerate", &[1]),
    ("any", &[1]),
    ("all", &[1]),
    ("abs", &[1]),
    ("min", &[1, 2]),
    ("max", &[1, 2]),
    ("json_encode", &[1]),
    ("json_decode", &[1]),
    ("json_decode_exact", &[1]),
    ("even", &[1]),
    ("odd", &[1]),
    ("digits", &[1]),
    ("csv", &[1]),
    ("matmul", &[2]),
    ("type", &[1]),
    (stdlib::UNPACK_FN, &[2]),
    (stdlib::PAIRS_FN, &[1]),
    (stdlib::CONTRACT_FN, &[4]),
    (stdlib::FUEL_FN, &[0]),
];

fn unsupported_at(line: usize, what: &str) -> LangError {
    LangError::RuntimeError(format!(
        "line {line}: native compilation does not yet support {what}; run this program with `ahsare run` (interpreter)"
    ))
}

/// A lexical frame: Ahsare names bound in it and the C locals to release when it ends.
#[derive(Default)]
struct Frame {
    vars: HashMap<String, String>,
    owned: Vec<String>,
}

struct Emitter<'p> {
    program: &'p Program,
    user_fns: HashSet<&'p str>,
    models: HashMap<&'p str, &'p ModelDecl>,
    globals: HashMap<String, String>,
    literals: Vec<(String, String)>,
    literal_ids: HashMap<String, String>,
    file: String,
    next_id: usize,
    out: String,
    indent: usize,
    /// Frames of the function (or of `main`) being emitted; index 0 is the outermost.
    frames: Vec<Frame>,
    /// Owned temporaries per open C block, released when the block closes.
    temps: Vec<Vec<String>>,
    in_function: bool,
    /// The program uses `try`: owned slots are registered on the runtime's root stack.
    rooting: bool,
    /// C variable holding the root-stack mark of the function (or `main`) being emitted.
    fn_mark: String,
    /// `AhsTry` handlers enclosing the current statement in this function, outermost first.
    try_stack: Vec<String>,
    /// Enclosing loops, innermost last: `(frames.len(), try_stack.len())` just outside the
    /// loop body, which is what `break` and `continue` unwind to.
    loop_stack: Vec<(usize, usize)>,
    /// Names bound by the script's statements (not declared globals), with the C flag that
    /// records whether the binding has run: a function reading one earlier fails as the
    /// interpreter does.
    script_flags: HashMap<String, String>,
    /// Source line of the statement being validated or emitted (for diagnostics).
    cur_line: std::cell::Cell<usize>,
    /// What each function does to its arguments (`effects.rs`).
    effects: HashMap<String, std::sync::Arc<crate::effects::FnEffects>>,
    /// Lent parameters of the function being emitted that its body also gives a new value:
    /// name -> (pointer variable, the parameter it starts as, the function's own slot).
    lent_rebinds: HashMap<String, (String, String, String)>,
}

/// One step from a variable to the place an argument names (`xs[i]`, `p.items`).
enum LendStep {
    Index(String),
    Field(String),
}

/// A place argument of a call that lends it.
struct Lend {
    pos: usize,
    root: String,
    root_c: String,
    steps: Vec<LendStep>,
    value: String,
    /// The temporaries the read of the value made, the value's own last.
    temps: Vec<String>,
}

/// Emits a complete C99 translation unit for `program` (already checked).
pub(crate) fn emit_dynamic_c99(program: &Program, filename: &str) -> Result<String, LangError> {
    if !program.views.is_empty() || !program.routes.is_empty() {
        let line = program
            .views
            .iter()
            .map(|v| v.line)
            .chain(program.routes.iter().map(|r| r.line))
            .min()
            .unwrap_or(1);
        return Err(unsupported_at(
            line,
            "interactive `view` or `route` declarations",
        ));
    }
    let mut em = Emitter {
        program,
        user_fns: program.functions.iter().map(|f| f.name.as_str()).collect(),
        models: program
            .models
            .iter()
            .map(|m| (m.name.as_str(), m))
            .collect(),
        globals: HashMap::new(),
        literals: Vec::new(),
        literal_ids: HashMap::new(),
        file: escape_c(filename),
        next_id: 0,
        out: String::new(),
        indent: 1,
        frames: Vec::new(),
        temps: Vec::new(),
        in_function: false,
        rooting: program_uses_try(program),
        fn_mark: String::new(),
        try_stack: Vec::new(),
        loop_stack: Vec::new(),
        script_flags: HashMap::new(),
        cur_line: std::cell::Cell::new(1),
        effects: crate::effects::analyze(program),
        lent_rebinds: HashMap::new(),
    };
    em.validate_program()?;
    em.collect_globals();

    let mut model_tables = String::new();
    for m in &program.models {
        let mut names: Vec<&str> = m.fields.iter().map(|f| f.name.as_str()).collect();
        names.sort_unstable();
        let list = names
            .iter()
            .map(|n| format!("\"{}\"", escape_c(n)))
            .collect::<Vec<_>>()
            .join(", ");
        let _ = writeln!(
            model_tables,
            "static const char *{}[] = {{{}}};",
            model_table(&m.name),
            if list.is_empty() {
                "\"\"".to_string()
            } else {
                list
            }
        );
    }

    let mut fn_protos = String::new();
    let mut fn_defs = String::new();
    for f in &program.functions {
        let params = if f.params.is_empty() {
            "void".to_string()
        } else {
            let lent = em.effects.get(&f.name).map(|e| e.lent.clone());
            (0..f.params.len())
                .map(|i| match &lent {
                    Some(lent) if lent[i] => format!("AV *a{i}"),
                    _ => format!("AV a{i}"),
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        let sig = format!("static AV {}({params})", fn_ident(&f.name));
        // The generated functions of contract lines are called only by `ahsare test`.
        if crate::desugar::generated_fn(&f.name) {
            let proto = sig.replacen("static ", "AHS_FN ", 1);
            let _ = writeln!(fn_protos, "{proto};");
        } else {
            let _ = writeln!(fn_protos, "{sig};");
        }
        em.emit_function(f, &sig)?;
        fn_defs.push_str(&std::mem::take(&mut em.out));
    }

    em.emit_main()?;
    let main_body = std::mem::take(&mut em.out);

    let mut out = String::new();
    out.push_str("/* Generated by the Ahsare C99 AOT compiler (dynamic runtime) */\n");
    out.push_str(&crate::limits::c_defines());
    // No trailing newline: a Windows checkout may store the runtime with CRLF line endings.
    let marker =
        "/* AHSARE_CASE_TABLES: the emitter inserts the Unicode case tables (case_map.rs) here. */";
    out.push_str(&RUNTIME_C.replacen(marker, &crate::case_map::c_tables(), 1));
    out.push_str(
        "\n/* ---------------------------------------------------------------- program */\n",
    );
    out.push_str(&model_tables);
    let mut global_names: Vec<&String> = em.globals.values().collect();
    global_names.sort();
    for g in global_names {
        let _ = writeln!(out, "static AV {g};");
    }
    let mut flags: Vec<&String> = em.script_flags.values().collect();
    flags.sort();
    for f in flags {
        let _ = writeln!(out, "static bool {f};");
    }
    for (id, _) in &em.literals {
        let _ = writeln!(out, "static AV {id};");
    }
    out.push_str(&fn_protos);
    out.push('\n');
    out.push_str(&fn_defs);
    out.push_str("static int ahs_program(void) {\n    ahs_start();\n");
    for (id, text) in &em.literals {
        let _ = writeln!(
            out,
            "    {id} = ahs_str_lit(\"{}\", {});",
            escape_c(text),
            text.len()
        );
    }
    out.push_str(&main_body);
    out.push_str(&em.release_globals());
    out.push_str("    fflush(stdout);\n    return 0;\n}\n");
    out.push_str("int main(void) { return ahs_run_on_big_stack(ahs_program); }\n");
    Ok(out)
}

fn stmts_use_try(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match s {
        Stmt::Try { .. } => true,
        Stmt::If {
            then_body,
            else_body,
            ..
        } => stmts_use_try(then_body) || stmts_use_try(else_body),
        Stmt::While { body, .. } | Stmt::For { body, .. } => stmts_use_try(body),
        _ => false,
    })
}

fn program_uses_try(program: &Program) -> bool {
    stmts_use_try(&program.top_stmts) || program.functions.iter().any(|f| stmts_use_try(&f.body))
}

fn fn_ident(name: &str) -> String {
    format!("f_{}", c_safe(name))
}

fn model_table(name: &str) -> String {
    format!("model_{}_fields", c_safe(name))
}

/// Maps any identifier (Turkish letters included) to a C-safe ASCII fragment.
fn c_safe(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
        } else if ch == '_' {
            out.push_str("__");
        } else {
            let _ = write!(out, "_u{:x}_", ch as u32);
        }
    }
    out
}

fn escape_c(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            b'?' => out.push_str("\\?"),
            0x20..=0x7e => out.push(b as char),
            other => {
                let _ = write!(out, "\\{other:03o}");
            }
        }
    }
    out
}

fn c_double(f: f64) -> String {
    let s = format!("{f:?}");
    if s.contains('.') || s.contains('e') || s.contains("inf") || s.contains("NaN") {
        s
    } else {
        format!("{s}.0")
    }
}

impl<'p> Emitter<'p> {
    // ------------------------------------------------------------------ validation

    fn unsupported(&self, what: &str) -> LangError {
        unsupported_at(self.cur_line.get(), what)
    }

    fn validate_program(&self) -> Result<(), LangError> {
        for m in &self.program.models {
            for f in &m.fields {
                if let Some(d) = &f.default {
                    self.cur_line.set(f.line);
                    self.validate_expr(d)?;
                }
            }
        }
        for g in &self.program.globals {
            self.cur_line.set(g.line);
            self.validate_expr(&g.init)?;
        }
        for f in &self.program.functions {
            self.validate_stmts(&f.body)?;
        }
        self.validate_stmts(&self.program.top_stmts)
    }

    fn validate_stmts(&self, stmts: &[Stmt]) -> Result<(), LangError> {
        for stmt in stmts {
            self.cur_line.set(stmt_line(stmt));
            match stmt {
                Stmt::Let { value, .. }
                | Stmt::Assign { value, .. }
                | Stmt::CompoundAssign { value, .. } => self.validate_expr(value)?,
                Stmt::IndexAssign {
                    target,
                    index,
                    value,
                    ..
                } => {
                    self.validate_expr(target)?;
                    self.validate_expr(index)?;
                    self.validate_expr(value)?;
                }
                Stmt::FieldAssign { target, value, .. } => {
                    self.validate_expr(target)?;
                    self.validate_expr(value)?;
                }
                Stmt::If {
                    cond,
                    then_body,
                    else_body,
                    ..
                } => {
                    self.validate_expr(cond)?;
                    self.validate_stmts(then_body)?;
                    self.validate_stmts(else_body)?;
                }
                Stmt::While { cond, body, .. } => {
                    self.validate_expr(cond)?;
                    self.validate_stmts(body)?;
                }
                Stmt::For { iter, body, .. } => {
                    self.validate_expr(iter)?;
                    self.validate_stmts(body)?;
                }
                Stmt::Return { value, .. } => {
                    if let Some(v) = value {
                        self.validate_expr(v)?;
                    }
                }
                Stmt::Expr { expr, .. } => self.validate_expr(expr)?,
                Stmt::Try { body, handler, .. } => {
                    self.validate_stmts(body)?;
                    self.validate_stmts(handler)?;
                }
                Stmt::Raise { value, .. } => self.validate_expr(value)?,
                Stmt::Break { .. } | Stmt::Continue { .. } => {}
            }
        }
        Ok(())
    }

    fn validate_expr(&self, expr: &Expr) -> Result<(), LangError> {
        match expr {
            Expr::Secret { .. } => Err(self.unsupported("`secret` values")),
            Expr::QtyLit { .. }
            | Expr::IntLit(..)
            | Expr::FloatLit(..)
            | Expr::BoolLit(..)
            | Expr::StrLit(..)
            | Expr::UnitLit(..)
            | Expr::Var(..) => Ok(()),
            Expr::StrInterp(parts, _) => {
                for p in parts {
                    if let InterpPart::Expr(e) = p {
                        self.validate_expr(e)?;
                    }
                }
                Ok(())
            }
            Expr::Unary { expr, .. } => self.validate_expr(expr),
            Expr::Binary { left, right, .. } => {
                self.validate_expr(left)?;
                self.validate_expr(right)
            }
            Expr::Cond {
                cond,
                then_expr,
                else_expr,
                ..
            } => {
                self.validate_expr(cond)?;
                self.validate_expr(then_expr)?;
                self.validate_expr(else_expr)
            }
            Expr::Call { name, args, .. } => {
                let is_user = self.user_fns.contains(name.as_str());
                let is_model = !is_user && self.models.contains_key(name.as_str());
                if !is_user && !is_model {
                    match RUNTIME_BUILTINS.iter().find(|(n, _)| n == name) {
                        Some((_, arities)) if arities.contains(&args.len()) => {}
                        Some(_) => {
                            return Err(LangError::RuntimeError(format!(
                                "`{name}` called with {} argument(s)",
                                args.len()
                            )))
                        }
                        None => return Err(self.unsupported(&format!("the built-in `{name}`"))),
                    }
                    if name == stdlib::UNPACK_FN && !matches!(args.get(1), Some(Expr::IntLit(..))) {
                        return Err(self.unsupported("`__unpack` with a computed width"));
                    }
                }
                for a in args {
                    self.validate_expr(a)?;
                }
                Ok(())
            }
            Expr::Print { args, .. } | Expr::ListLit(args, _) => {
                for a in args {
                    self.validate_expr(a)?;
                }
                Ok(())
            }
            Expr::ListComp {
                item, iter, cond, ..
            } => {
                self.validate_expr(item)?;
                self.validate_expr(iter)?;
                if let Some(c) = cond {
                    self.validate_expr(c)?;
                }
                Ok(())
            }
            Expr::MapLit(entries, _) => {
                for (k, v) in entries {
                    self.validate_expr(k)?;
                    self.validate_expr(v)?;
                }
                Ok(())
            }
            Expr::Range { start, end, .. } => {
                self.validate_expr(start)?;
                self.validate_expr(end)
            }
            Expr::Index { target, index, .. } => {
                self.validate_expr(target)?;
                self.validate_expr(index)
            }
            Expr::FieldAccess { target, .. } => self.validate_expr(target),
            Expr::MethodCall { target, args, .. } => {
                self.validate_expr(target)?;
                for a in args {
                    self.validate_expr(a)?;
                }
                Ok(())
            }
            Expr::ModelInit { name, fields, .. } => {
                if !self.models.contains_key(name.as_str()) {
                    return Err(LangError::UnknownSymbol(name.clone()));
                }
                for (_, e) in fields {
                    self.validate_expr(e)?;
                }
                Ok(())
            }
        }
    }

    /// Globals: declared `let`/`var` at program level and top-level statement bindings
    /// outside any block (the interpreter keeps both in its global variable table).
    fn collect_globals(&mut self) {
        let mut names: Vec<String> = self
            .program
            .globals
            .iter()
            .map(|g| g.name.clone())
            .collect();
        let declared: HashSet<&String> = self.program.globals.iter().map(|g| &g.name).collect();
        for stmt in &self.program.top_stmts {
            if let Stmt::Let { name, .. } = stmt {
                names.push(name.clone());
                if !declared.contains(name) {
                    self.script_flags
                        .insert(name.clone(), format!("gs_{}", c_safe(name)));
                }
            }
        }
        for name in names {
            let cname = format!("g_{}", c_safe(&name));
            self.globals.entry(name).or_insert(cname);
        }
    }

    // ------------------------------------------------------------------ output helpers

    /// Statements releasing every global, in a stable order (run before `main` returns).
    fn release_globals(&self) -> String {
        let mut names: Vec<&String> = self.globals.values().collect();
        names.sort();
        names
            .iter()
            .map(|g| format!("    ahs_release({g});\n"))
            .collect()
    }

    fn line(&mut self, text: &str) {
        for _ in 0..self.indent {
            self.out.push_str("    ");
        }
        self.out.push_str(text);
        self.out.push('\n');
    }

    fn fresh(&mut self, prefix: &str) -> String {
        self.next_id += 1;
        format!("{prefix}{}", self.next_id)
    }

    fn open(&mut self) {
        self.line("{");
        self.indent += 1;
        self.temps.push(Vec::new());
    }

    /// Registers the owned C slot `c` on the root stack (programs using `try` only).
    fn root(&mut self, c: &str) {
        if self.rooting {
            self.line(&format!("ahs_root(&{c});"));
        }
    }

    /// Releases an owned slot at the end of its C block (unregistering it when rooted).
    fn release_slot(&mut self, c: &str) {
        if self.rooting {
            self.line(&format!("ahs_unroot(&{c});"));
        } else {
            self.line(&format!("ahs_release({c});"));
        }
    }

    fn close(&mut self) {
        if let Some(temps) = self.temps.pop() {
            for t in temps.iter().rev() {
                self.release_slot(t);
            }
        }
        self.indent -= 1;
        self.line("}");
    }

    /// Declares an owned temporary holding `init` (an expression returning an owned AV).
    fn owned(&mut self, init: &str) -> String {
        let t = self.fresh("t");
        self.line(&format!("AV {t} = {init};"));
        self.root(&t);
        if let Some(scope) = self.temps.last_mut() {
            scope.push(t.clone());
        }
        t
    }

    fn literal(&mut self, text: &str) -> String {
        if let Some(id) = self.literal_ids.get(text) {
            return id.clone();
        }
        let id = format!("L{}", self.literals.len());
        self.literals.push((id.clone(), text.to_string()));
        self.literal_ids.insert(text.to_string(), id.clone());
        id
    }

    fn line_directive(&mut self, line: usize) {
        let text = format!("#line {} \"{}\"", line.max(1), self.file);
        self.out.push_str(&text);
        self.out.push('\n');
    }

    // ------------------------------------------------------------------ names & frames

    fn lookup(&self, name: &str) -> Result<String, LangError> {
        for frame in self.frames.iter().rev() {
            if let Some(c) = frame.vars.get(name) {
                return Ok(c.clone());
            }
        }
        self.globals
            .get(name)
            .cloned()
            .ok_or_else(|| LangError::UnknownSymbol(name.to_string()))
    }

    /// [`Self::lookup`] for a use of the variable. Inside a function a script-level name may
    /// not be bound yet (the function was called above the statement that binds it), which
    /// is the interpreter's `unknown symbol` error.
    fn lookup_bound(&mut self, name: &str) -> Result<String, LangError> {
        let local = self.frames.iter().any(|f| f.vars.contains_key(name));
        if self.in_function && !local {
            if let Some(flag) = self.script_flags.get(name).cloned() {
                let lit = self.literal(name);
                self.line(&format!(
                    "if (!{flag}) ahs_unknown_symbol({lit}.u.s->data);"
                ));
            }
        }
        self.lookup(name)
    }

    fn push_frame(&mut self) {
        self.frames.push(Frame::default());
    }

    /// Releases the locals of the innermost frame and drops it.
    fn pop_frame(&mut self) {
        if let Some(frame) = self.frames.pop() {
            for c in frame.owned.iter().rev() {
                self.release_slot(c);
            }
        }
    }

    /// Declares a new local for `name` in the innermost frame (C name returned).
    fn declare_local(&mut self, name: &str) -> String {
        let c = format!("v_{}_{}", c_safe(name), {
            self.next_id += 1;
            self.next_id
        });
        self.line(&format!("AV {c} = ahs_unit();"));
        self.root(&c);
        if let Some(frame) = self.frames.last_mut() {
            frame.vars.insert(name.to_string(), c.clone());
            frame.owned.push(c.clone());
        }
        c
    }

    /// `true` when a `let` here creates a global (top level of the script, outside blocks).
    fn at_global_level(&self) -> bool {
        !self.in_function && self.frames.len() == 1
    }

    // ------------------------------------------------------------------ functions & main

    fn emit_function(&mut self, f: &FnDecl, sig: &str) -> Result<(), LangError> {
        self.in_function = true;
        self.indent = 0;
        self.line_directive(f.line);
        self.line(&format!("{sig} {{"));
        self.indent = 1;
        self.frames.clear();
        self.try_stack.clear();
        self.push_frame();
        if self.rooting {
            self.fn_mark = self.fresh("rm");
            let m = self.fn_mark.clone();
            self.line(&format!("size_t {m} = ahs_roots_len;"));
            self.line(&format!("(void){m};"));
        }
        let lit = self.literal(&f.name);
        self.line(&format!("ahs_enter_call({lit}.u.s->data);"));
        let effects = self.effects.get(&f.name).cloned();
        self.lent_rebinds.clear();
        for (i, p) in f.params.iter().enumerate() {
            let lent = effects.as_ref().is_some_and(|e| e.lent[i]);
            if !lent {
                let c = self.declare_local(&p.name);
                self.line(&format!("{c} = ahs_retain(a{i});"));
                continue;
            }
            // A lent parameter is the caller's place itself (see the runtime's notes).
            let mut place = format!("a{i}");
            if effects
                .as_ref()
                .is_some_and(|e| e.rebinds.contains(&p.name))
            {
                // Once the body gives the parameter a new value it goes on with a slot of
                // its own, and the caller keeps what its place held at that moment.
                let own = self.fresh("own");
                self.line(&format!("AV {own} = ahs_unit();"));
                self.root(&own);
                place = self.fresh("lp");
                self.line(&format!("AV *volatile {place} = a{i};"));
                self.line(&format!("(void){place};"));
                self.lent_rebinds.insert(
                    p.name.clone(),
                    (place.clone(), format!("a{i}"), own.clone()),
                );
                if let Some(frame) = self.frames.last_mut() {
                    frame.owned.push(own);
                }
            }
            if let Some(frame) = self.frames.last_mut() {
                frame.vars.insert(p.name.clone(), format!("(*{place})"));
            }
        }
        self.emit_block_stmts(&f.body, true)?;
        self.pop_frame();
        self.line("ahs_call_depth--;");
        self.line("return ahs_unit();");
        self.indent = 0;
        self.line("}");
        self.line("");
        Ok(())
    }

    fn emit_main(&mut self) -> Result<(), LangError> {
        self.in_function = false;
        self.indent = 1;
        self.frames.clear();
        self.try_stack.clear();
        self.push_frame();
        if self.rooting {
            self.fn_mark = self.fresh("rm");
            let m = self.fn_mark.clone();
            self.line(&format!("size_t {m} = ahs_roots_len;"));
            self.line(&format!("(void){m};"));
        }
        for g in &self.program.globals {
            self.line_directive(g.line);
            let cname = self.lookup(&g.name)?;
            self.open();
            let v = self.emit_expr(&g.init)?;
            self.line(&format!("ahs_store(&{cname}, {v});"));
            self.close();
        }
        // The script's top-level statements are the root frame (see `limits.rs`).
        self.line("ahs_call_depth = 1;");
        self.emit_block_stmts(&self.program.top_stmts, false)?;
        // The entry function is the root frame when there is one.
        self.line("ahs_call_depth = 0;");
        // Entry point, as `ahsare run` chooses it.
        let entry = ["ana", "main"]
            .into_iter()
            .find(|n| self.user_fns.contains(n))
            .map(str::to_string);
        if let Some(name) = entry {
            self.line(&format!("ahs_release({}());", fn_ident(&name)));
        } else if let Some(first) = self.program.functions.first() {
            if first.params.is_empty() && !crate::desugar::generated_fn(&first.name) {
                self.line(&format!(
                    "if (!ahs_any_output) ahs_release({}());",
                    fn_ident(&first.name)
                ));
            }
        }
        self.line("(void)ahs_any_output;");
        self.frames.clear();
        Ok(())
    }

    // ------------------------------------------------------------------ statements

    /// Emits `stmts` in the innermost frame. With `tail`, a final expression statement is the
    /// function's result (the interpreter returns the value of the last statement).
    fn emit_block_stmts(&mut self, stmts: &[Stmt], tail: bool) -> Result<(), LangError> {
        for (i, stmt) in stmts.iter().enumerate() {
            let is_last = i + 1 == stmts.len();
            self.emit_stmt(stmt, tail && is_last)?;
        }
        Ok(())
    }

    /// Emits a nested block with its own frame (if bodies, loop bodies).
    fn emit_frame_block(&mut self, stmts: &[Stmt], tail: bool) -> Result<(), LangError> {
        self.line("{");
        self.indent += 1;
        self.push_frame();
        self.emit_block_stmts(stmts, tail)?;
        self.pop_frame();
        self.indent -= 1;
        self.line("}");
        Ok(())
    }

    fn emit_return_value(&mut self, value: &str) {
        let r = self.fresh("r");
        self.line(&format!("AV {r} = ahs_retain({value});"));
        // Release this statement's temporaries and every local of the function.
        let temps: Vec<String> = self.temps.iter().flatten().cloned().collect();
        for t in temps.iter().rev() {
            self.line(&format!("ahs_release({t});"));
        }
        let locals: Vec<String> = self
            .frames
            .iter()
            .flat_map(|f| f.owned.iter().cloned())
            .collect();
        for c in locals.iter().rev() {
            self.line(&format!("ahs_release({c});"));
        }
        if self.rooting {
            self.line(&format!("ahs_roots_len = {};", self.fn_mark));
        }
        if let Some(outer) = self.try_stack.first() {
            self.line(&format!("ahs_try_top = {outer}.prev;"));
        }
        if self.in_function {
            self.line("ahs_call_depth--;");
            self.line(&format!("return {r};"));
        } else {
            self.line(&format!("ahs_release({r});"));
            let globals = self.release_globals();
            for l in globals.lines() {
                self.line(l.trim());
            }
            self.line("fflush(stdout);");
            self.line("return 0;");
        }
    }

    fn emit_stmt(&mut self, stmt: &Stmt, tail: bool) -> Result<(), LangError> {
        self.cur_line.set(stmt_line(stmt));
        self.line_directive(stmt_line(stmt));
        match stmt {
            Stmt::Let { name, value, .. } => {
                if self.at_global_level() {
                    let cname = self.lookup(name)?;
                    self.open();
                    let v = self.emit_expr(value)?;
                    self.line(&format!("ahs_store(&{cname}, {v});"));
                    self.close();
                    if let Some(flag) = self.script_flags.get(name).cloned() {
                        self.line(&format!("{flag} = true;"));
                    }
                } else {
                    // The value is computed before the new name becomes visible.
                    let next = self.next_id + 1;
                    let cname = format!("v_{}_{next}", c_safe(name));
                    self.next_id = next;
                    self.line(&format!("AV {cname} = ahs_unit();"));
                    self.root(&cname);
                    self.open();
                    let v = self.emit_expr(value)?;
                    self.line(&format!("ahs_store(&{cname}, {v});"));
                    self.close();
                    if let Some(frame) = self.frames.last_mut() {
                        frame.vars.insert(name.clone(), cname.clone());
                        frame.owned.push(cname);
                    }
                }
            }
            Stmt::Assign { name, value, .. } => {
                self.open();
                let v = self.emit_expr(value)?;
                let cname = self.lookup_bound(name)?;
                if !crate::effects::is_method_store_back(name, value) {
                    self.emit_detach(name, &cname);
                }
                self.line(&format!("ahs_store(&{cname}, {v});"));
                self.close();
            }
            Stmt::CompoundAssign {
                name, op, value, ..
            } => {
                self.open();
                let v = self.emit_expr(value)?;
                let cname = self.lookup_bound(name)?;
                self.emit_detach(name, &cname);
                let r = self.owned(&format!(
                    "ahs_arith('{}', {cname}, {v})",
                    compound_char(*op)
                ));
                self.line(&format!("ahs_store(&{cname}, {r});"));
                self.close();
            }
            Stmt::IndexAssign {
                target,
                index,
                op,
                value,
                ..
            } => {
                self.open();
                let v = self.emit_expr(value)?;
                let i = self.emit_expr(index)?;
                let place = self.emit_place(target)?;
                let p = self.fresh("p");
                let insert = if op.is_none() { "true" } else { "false" };
                self.line(&format!(
                    "AV *{p} = ahs_place_index({place}, {i}, {insert});"
                ));
                self.store_into(&p, *op, &v);
                self.close();
            }
            Stmt::FieldAssign {
                target,
                field,
                op,
                value,
                ..
            } => {
                self.open();
                let v = self.emit_expr(value)?;
                let place = self.emit_place(target)?;
                let p = self.fresh("p");
                let f = self.literal(field);
                self.line(&format!(
                    "AV *{p} = ahs_place_field({place}, {f}.u.s->data);"
                ));
                self.store_into(&p, *op, &v);
                self.close();
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                let c = self.fresh("c");
                self.line(&format!("bool {c};"));
                self.open();
                let v = self.emit_expr(cond)?;
                self.line(&format!("{c} = ahs_truth({v});"));
                self.close();
                self.line(&format!("if ({c})"));
                self.emit_frame_block(then_body, tail)?;
                self.line("else");
                self.emit_frame_block(else_body, tail)?;
            }
            Stmt::While { cond, body, .. } => {
                let n = self.fresh("n");
                self.line("{");
                self.indent += 1;
                self.line(&format!("long {n} = 0;"));
                self.line("for (;;) {");
                self.indent += 1;
                let c = self.fresh("c");
                self.line(&format!("bool {c};"));
                self.open();
                let v = self.emit_expr(cond)?;
                self.line(&format!("{c} = ahs_truth({v});"));
                self.close();
                self.line(&format!("if (!{c}) break;"));
                self.line(&format!(
                    "if (++{n} > AHS_MAX_LOOP_ITERATIONS) ahs_loop_limit();"
                ));
                self.loop_stack
                    .push((self.frames.len(), self.try_stack.len()));
                let r = self.emit_frame_block(body, false);
                self.loop_stack.pop();
                r?;
                self.indent -= 1;
                self.line("}");
                self.indent -= 1;
                self.line("}");
            }
            Stmt::For {
                var, iter, body, ..
            } => self.emit_for(var, iter, body)?,
            Stmt::Return { value, .. } => {
                self.open();
                let v = match value {
                    Some(e) => self.emit_expr(e)?,
                    None => "ahs_unit()".to_string(),
                };
                self.emit_return_value(&v);
                self.close();
            }
            Stmt::Try {
                body,
                err_name,
                handler,
                recover_only,
                ..
            } => {
                let h = self.fresh("h");
                self.line("{");
                self.indent += 1;
                self.line(&format!("AhsTry {h};"));
                self.line(&format!(
                    "ahs_try_enter(&{h}, {});",
                    u8::from(*recover_only)
                ));
                self.line(&format!("if (setjmp({h}.jb) == 0) {{"));
                self.indent += 1;
                self.try_stack.push(h.clone());
                self.emit_frame_block(body, tail)?;
                self.try_stack.pop();
                self.line(&format!("ahs_try_top = {h}.prev;"));
                self.indent -= 1;
                self.line("} else {");
                self.indent += 1;
                self.push_frame();
                match err_name {
                    Some(name) => {
                        let c = self.declare_local(name);
                        self.line(&format!("{c} = {h}.err;"));
                    }
                    None => self.line(&format!("ahs_release({h}.err);")),
                }
                self.emit_block_stmts(handler, tail)?;
                self.pop_frame();
                self.indent -= 1;
                self.line("}");
                self.indent -= 1;
                self.line("}");
            }
            Stmt::Raise { value, .. } => {
                self.open();
                let v = self.emit_expr(value)?;
                self.line(&format!("ahs_raise({v});"));
                self.close();
            }
            Stmt::Break { .. } => self.emit_loop_jump("break")?,
            Stmt::Continue { .. } => self.emit_loop_jump("continue")?,
            Stmt::Expr { expr, .. } => {
                self.open();
                let v = self.emit_expr(expr)?;
                if tail && self.in_function {
                    self.emit_return_value(&v);
                }
                self.close();
            }
        }
        Ok(())
    }

    /// `break;` / `continue;` after releasing what the abandoned part of the loop body owns:
    /// the locals of every frame opened since the loop body began (innermost first, the order
    /// the root stack expects) and any `try` handler entered inside the body.
    fn emit_loop_jump(&mut self, keyword: &str) -> Result<(), LangError> {
        let Some(&(frame_base, try_base)) = self.loop_stack.last() else {
            return Err(LangError::RuntimeError(format!(
                "`{keyword}` outside a loop"
            )));
        };
        let owned: Vec<String> = self.frames[frame_base..]
            .iter()
            .flat_map(|f| f.owned.iter().cloned())
            .collect();
        for c in owned.iter().rev() {
            self.release_slot(c);
        }
        if let Some(outer) = self.try_stack.get(try_base).cloned() {
            self.line(&format!("ahs_try_top = {outer}.prev;"));
        }
        self.line(&format!("{keyword};"));
        Ok(())
    }

    fn store_into(&mut self, p: &str, op: Option<CompoundOp>, v: &str) {
        match op {
            None => self.line(&format!("ahs_store({p}, {v});")),
            Some(cop) => {
                let r = self.owned(&format!("ahs_arith('{}', *{p}, {v})", compound_char(cop)));
                self.line(&format!("ahs_store({p}, {r});"));
            }
        }
    }

    fn emit_for(&mut self, var: &str, iter: &Expr, body: &[Stmt]) -> Result<(), LangError> {
        self.line("{");
        self.indent += 1;
        self.push_frame();
        if let Expr::Range { start, end, .. } = iter {
            let (s, e) = (self.fresh("s"), self.fresh("e"));
            self.line(&format!("int64_t {s}, {e};"));
            self.open();
            let a = self.emit_expr(start)?;
            let b = self.emit_expr(end)?;
            self.line(&format!("{s} = ahs_range_bound({a});"));
            self.line(&format!("{e} = ahs_range_bound({b});"));
            self.close();
            let k = self.fresh("k");
            self.line(&format!("for (int64_t {k} = {s}; {k} < {e}; {k}++) {{"));
            self.indent += 1;
            self.line(&format!(
                "if ((uint64_t)({k} - {s}) >= AHS_MAX_LOOP_ITERATIONS) ahs_loop_limit();"
            ));
            self.loop_stack
                .push((self.frames.len(), self.try_stack.len()));
            self.push_frame();
            let c = self.declare_local(var);
            self.line(&format!("{c} = ahs_int({k});"));
        } else {
            let it = self.fresh("it");
            self.line(&format!("AV {it} = ahs_unit();"));
            self.root(&it);
            if let Some(frame) = self.frames.last_mut() {
                frame.owned.push(it.clone());
            }
            self.open();
            let v = self.emit_expr(iter)?;
            self.line(&format!("{it} = ahs_iter({v});"));
            self.close();
            let k = self.fresh("k");
            self.line(&format!(
                "for (size_t {k} = 0; {k} < {it}.u.l->len; {k}++) {{"
            ));
            self.indent += 1;
            self.line(&format!(
                "if ({k} >= AHS_MAX_LOOP_ITERATIONS) ahs_loop_limit();"
            ));
            self.loop_stack
                .push((self.frames.len(), self.try_stack.len()));
            self.push_frame();
            let c = self.declare_local(var);
            self.line(&format!("{c} = ahs_retain({it}.u.l->items[{k}]);"));
        }
        let r = self.emit_block_stmts(body, false);
        self.loop_stack.pop();
        r?;
        self.pop_frame();
        self.indent -= 1;
        self.line("}");
        self.pop_frame();
        self.indent -= 1;
        self.line("}");
        Ok(())
    }

    /// A C expression of type `AV *` for an assignable place (`x`, `x[i]`, `x.f`, nested).
    /// Index expressions inside the place are evaluated first, innermost first.
    fn emit_place(&mut self, expr: &Expr) -> Result<String, LangError> {
        match expr {
            Expr::Var(name, _) => Ok(format!("&{}", self.lookup_bound(name)?)),
            Expr::Index { target, index, .. } => {
                let inner = self.emit_place(target)?;
                let i = self.emit_expr(index)?;
                Ok(format!("ahs_place_index({inner}, {i}, false)"))
            }
            Expr::FieldAccess { target, field, .. } => {
                let inner = self.emit_place(target)?;
                let f = self.literal(field);
                Ok(format!("ahs_place_field({inner}, {f}.u.s->data)"))
            }
            _ => Err(LangError::RuntimeError(
                "Target expression is not a mutable place".into(),
            )),
        }
    }

    // ------------------------------------------------------------------ expressions

    /// Emits `expr`; returns a C expression of type `AV` that stays valid until the current
    /// temporary block closes. Owned results are registered for release.
    fn emit_expr(&mut self, expr: &Expr) -> Result<String, LangError> {
        match expr {
            Expr::IntLit(n, _) => Ok(if *n == i64::MIN {
                "ahs_int(INT64_MIN)".to_string()
            } else {
                format!("ahs_int({n}LL)")
            }),
            Expr::FloatLit(f, _) => Ok(format!("ahs_float({})", c_double(*f))),
            Expr::BoolLit(b, _) => Ok(format!("ahs_bool({b})")),
            Expr::UnitLit(_) => Ok("ahs_unit()".to_string()),
            Expr::StrLit(s, _) => Ok(self.literal(s)),
            Expr::StrInterp(parts, _) => {
                // Every embedded expression is evaluated (into owned, rooted temporaries)
                // before the builder exists, so an error caught by `try` cannot leak it.
                let mut values = Vec::new();
                for part in parts {
                    if let InterpPart::Expr(e) = part {
                        values.push(self.emit_expr(e)?);
                    }
                }
                let sb = self.fresh("sb");
                self.line(&format!("SB {sb} = {{NULL, 0, 0}};"));
                let mut values = values.into_iter();
                for part in parts {
                    match part {
                        InterpPart::Lit(s) => {
                            let lit = self.literal(s);
                            self.line(&format!(
                                "ahs_sb_lit(&{sb}, {lit}.u.s->data, {lit}.u.s->len);"
                            ));
                        }
                        InterpPart::Expr(_) => {
                            let v = values.next().unwrap_or_default();
                            self.line(&format!("ahs_sb_value(&{sb}, {v});"));
                        }
                    }
                }
                Ok(self.owned(&format!("ahs_sb_finish(&{sb})")))
            }
            Expr::Var(name, _) => {
                let c = self.lookup_bound(name)?;
                Ok(self.owned(&format!("ahs_retain({c})")))
            }
            Expr::Unary { op, expr, .. } => {
                let v = self.emit_expr(expr)?;
                let f = match op {
                    UnaryOp::Neg => "ahs_neg",
                    UnaryOp::Not => "ahs_not",
                };
                Ok(self.owned(&format!("{f}({v})")))
            }
            Expr::Binary {
                op, left, right, ..
            } => self.emit_binary(*op, left, right),
            Expr::Cond {
                cond,
                then_expr,
                else_expr,
                ..
            } => {
                let r = self.owned("ahs_unit()");
                let c = self.fresh("c");
                self.line(&format!("bool {c};"));
                self.open();
                let v = self.emit_expr(cond)?;
                self.line(&format!("{c} = ahs_truth({v});"));
                self.close();
                self.line(&format!("if ({c})"));
                self.open();
                let t = self.emit_expr(then_expr)?;
                self.line(&format!("{r} = ahs_retain({t});"));
                self.close();
                self.line("else");
                self.open();
                let e = self.emit_expr(else_expr)?;
                self.line(&format!("{r} = ahs_retain({e});"));
                self.close();
                Ok(r)
            }
            Expr::Call { name, args, .. } => self.emit_call(name, args),
            Expr::Print { args, .. } => {
                let mut vals = Vec::with_capacity(args.len());
                for a in args {
                    vals.push(self.emit_expr(a)?);
                }
                for (i, v) in vals.iter().enumerate() {
                    self.line(&format!("ahs_print_part({v}, {});", i32::from(i == 0)));
                }
                self.line("ahs_print_end();");
                Ok("ahs_unit()".to_string())
            }
            Expr::ListLit(items, _) => {
                let l = self.owned(&format!("ahs_list_new({})", items.len()));
                for item in items {
                    let v = self.emit_expr(item)?;
                    self.line(&format!("ahs_list_push_move({l}, ahs_retain({v}));"));
                }
                Ok(l)
            }
            Expr::ListComp {
                item,
                vars,
                iter,
                cond,
                ..
            } => self.emit_list_comp(item, vars, iter, cond.as_deref()),
            Expr::MapLit(entries, _) => {
                let m = self.owned("ahs_map_new()");
                for (k, v) in entries {
                    let kv = self.emit_expr(k)?;
                    let vv = self.emit_expr(v)?;
                    self.line(&format!("ahs_map_insert({m}, {kv}, {vv});"));
                }
                Ok(m)
            }
            Expr::Range { start, end, .. } => {
                let a = self.emit_expr(start)?;
                let b = self.emit_expr(end)?;
                Ok(self.owned(&format!("ahs_range({a}, {b})")))
            }
            Expr::Index { target, index, .. } => {
                let t = self.emit_expr(target)?;
                let i = self.emit_expr(index)?;
                Ok(self.owned(&format!("ahs_index({t}, {i})")))
            }
            Expr::FieldAccess { target, field, .. } => {
                let t = self.emit_expr(target)?;
                let f = self.literal(field);
                Ok(self.owned(&format!("ahs_field({t}, {f}.u.s->data)")))
            }
            Expr::MethodCall {
                target,
                method,
                args,
                ..
            } => self.emit_method(target, method, args),
            Expr::ModelInit { name, fields, .. } => self.emit_model_init(name, fields),
            Expr::QtyLit {
                raw, dim, label, ..
            } => {
                let d = dim.0.map(|e| e.to_string()).join(", ");
                Ok(self.owned(&format!(
                    "ahs_qty_lit({}, {d}, \"{}\")",
                    c_double(*raw),
                    escape_c(label)
                )))
            }
            Expr::Secret { .. } => Err(self.unsupported("`secret` values")),
        }
    }

    fn emit_binary(&mut self, op: BinOp, left: &Expr, right: &Expr) -> Result<String, LangError> {
        let cmp = |name: &str| format!("AHS_{name}");
        let kind = match op {
            BinOp::Add => Some(("arith", "'+'".to_string())),
            BinOp::Sub => Some(("arith", "'-'".to_string())),
            BinOp::Mul => Some(("arith", "'*'".to_string())),
            BinOp::Div => Some(("arith", "'/'".to_string())),
            BinOp::Rem => Some(("arith", "'%'".to_string())),
            BinOp::Eq => Some(("cmp", cmp("EQ"))),
            BinOp::Ne => Some(("cmp", cmp("NE"))),
            BinOp::Lt => Some(("cmp", cmp("LT"))),
            BinOp::Le => Some(("cmp", cmp("LE"))),
            BinOp::Gt => Some(("cmp", cmp("GT"))),
            BinOp::Ge => Some(("cmp", cmp("GE"))),
            BinOp::And | BinOp::Or => None,
        };
        if let Some((family, code)) = kind {
            let l = self.emit_expr(left)?;
            let r = self.emit_expr(right)?;
            return Ok(if family == "arith" {
                self.owned(&format!("ahs_arith({code}, {l}, {r})"))
            } else {
                self.owned(&format!("ahs_cmp({code}, {l}, {r})"))
            });
        }
        // `and` / `or` short-circuit; both operands must be Bool.
        let is_and = op == BinOp::And;
        let res = self.fresh("b");
        self.line(&format!("bool {res};"));
        self.open();
        let l = self.emit_expr(left)?;
        self.line(&format!("{res} = ahs_truth({l});"));
        self.close();
        self.line(&format!("if ({}{res})", if is_and { "" } else { "!" }));
        self.open();
        let r = self.emit_expr(right)?;
        self.line(&format!("{res} = ahs_truth({r});"));
        self.close();
        Ok(format!("ahs_bool({res})"))
    }

    /// Before a statement gives the variable `cname` of `name` a new value: a lent parameter
    /// still standing for the caller's place moves to the function's own slot.
    fn emit_detach(&mut self, name: &str, cname: &str) {
        let Some((place, start, own)) = self.lent_rebinds.get(name).cloned() else {
            return;
        };
        if cname != format!("(*{place})") {
            return; // an inner `let` of the same name
        }
        self.line(&format!("if ({place} == {start}) {{"));
        self.line(&format!("    ahs_store(&{own}, *{start});"));
        self.line(&format!("    {place} = &{own};"));
        self.line("}");
    }

    /// Reads a place argument as any expression is read, keeping what finds the place again.
    fn emit_lent_read(
        &mut self,
        expr: &Expr,
        steps: &mut Vec<LendStep>,
        temps: &mut Vec<String>,
    ) -> Result<(String, String, String), LangError> {
        match expr {
            Expr::Var(name, _) => {
                let c = self.lookup_bound(name)?;
                Ok((name.clone(), c.clone(), c))
            }
            Expr::Index { target, index, .. } => {
                let (root, root_c, t) = self.emit_lent_read(target, steps, temps)?;
                // The index is kept as a value: a later argument may change the variable.
                let i = self.emit_expr(index)?;
                let i = self.owned(&format!("ahs_retain({i})"));
                let v = self.owned(&format!("ahs_index({t}, {i})"));
                steps.push(LendStep::Index(i));
                temps.push(v.clone());
                Ok((root, root_c, v))
            }
            Expr::FieldAccess { target, field, .. } => {
                let (root, root_c, t) = self.emit_lent_read(target, steps, temps)?;
                let f = self.literal(field);
                let v = self.owned(&format!("ahs_field({t}, {f}.u.s->data)"));
                steps.push(LendStep::Field(f));
                temps.push(v.clone());
                Ok((root, root_c, v))
            }
            _ => Err(LangError::RuntimeError(
                "Target expression is not a mutable place".into(),
            )),
        }
    }

    /// Calls a function that changes values it is given (the interpreter's `eval_call_expr`
    /// has the same steps in the same order).
    fn emit_lending_call(
        &mut self,
        name: &str,
        args: &[Expr],
        effects: &crate::effects::FnEffects,
    ) -> Result<String, LangError> {
        let mut vals = Vec::with_capacity(args.len());
        let mut lends: Vec<Lend> = Vec::new();
        for (pos, arg) in args.iter().enumerate() {
            let lent = effects.lent.get(pos).copied().unwrap_or(false);
            if lent && is_place(arg) {
                let (mut steps, mut temps) = (Vec::new(), Vec::new());
                let (root, root_c, value) = self.emit_lent_read(arg, &mut steps, &mut temps)?;
                lends.push(Lend {
                    pos,
                    root,
                    root_c,
                    steps,
                    value,
                    temps,
                });
                vals.push(String::new());
                continue;
            }
            // A value of its own: nothing the call does to a lent place reaches it.
            let v = self.emit_expr(arg)?;
            let own = self.owned(&format!("ahs_retain({v})"));
            vals.push(if lent { format!("&{own}") } else { own });
        }
        let mut after = Vec::new();
        for lend in &lends {
            let mut place = format!("&{}", lend.root_c);
            for step in &lend.steps {
                place = match step {
                    LendStep::Index(i) => format!("ahs_lend_index({place}, {i})"),
                    LendStep::Field(f) => format!("ahs_lend_field({place}, {f}.u.s->data)"),
                };
            }
            let twice = lends.iter().filter(|l| l.root == lend.root).count() > 1;
            let local = self.frames.iter().any(|f| f.vars.contains_key(&lend.root));
            if !twice && (local || !effects.touches.contains(&lend.root)) {
                // The function works on the caller's place; nothing else may hold on to
                // the value meanwhile, or the first change would copy it.
                let (last, earlier) = match lend.temps.split_last() {
                    Some((last, earlier)) => (Some(last), earlier),
                    None => (None, &lend.temps[..]),
                };
                for t in earlier {
                    self.line(&format!("ahs_store(&{t}, ahs_unit());"));
                }
                let p = self.fresh("lp");
                self.line(&format!("AV *{p} = {place};"));
                if let Some(last) = last {
                    self.line(&format!(
                        "if ({p}) ahs_store(&{last}, ahs_unit()); else {p} = &{last};"
                    ));
                }
                vals[lend.pos] = p;
            } else {
                // A variable is always a place; a longer path is asked. The function gets
                // what the place holds now, after every argument was evaluated.
                let (ok, now) = if lend.steps.is_empty() {
                    (String::new(), lend.value.clone())
                } else {
                    let q = self.fresh("lq");
                    self.line(&format!("AV *{q} = {place};"));
                    (format!("{q} && "), format!("({q} ? *{q} : {})", lend.value))
                };
                let kept = self.owned(&format!("ahs_retain({now})"));
                let copy = self.owned(&format!("ahs_retain({now})"));
                let root = self.literal(&lend.root);
                let callee = self.literal(name);
                after.push(format!(
                    "if ({ok}ahs_lend_changed({kept}, {copy})) ahs_lend_back({place}, {kept}, {copy}, {root}.u.s->data, {callee}.u.s->data);"
                ));
                vals[lend.pos] = format!("&{copy}");
            }
        }
        let result = self.owned(&format!("{}({})", fn_ident(name), vals.join(", ")));
        for line in after {
            self.line(&line);
        }
        Ok(result)
    }

    fn emit_args(&mut self, args: &[Expr]) -> Result<Vec<String>, LangError> {
        let mut vals = Vec::with_capacity(args.len());
        for a in args {
            vals.push(self.emit_expr(a)?);
        }
        Ok(vals)
    }

    fn emit_call(&mut self, name: &str, args: &[Expr]) -> Result<String, LangError> {
        let is_user = self.user_fns.contains(name);
        if !is_user {
            if let Some(model) = self.models.get(name) {
                let order: Vec<String> = model.fields.iter().map(|f| f.name.clone()).collect();
                let named = crate::checker::positional_fields(name, &order, args)?;
                return self.emit_model_init(name, &named);
            }
        }
        if name == stdlib::UNPACK_FN && !is_user {
            let v = self.emit_expr(&args[0])?;
            let width = match &args[1] {
                Expr::IntLit(n, _) => *n,
                _ => return Err(self.unsupported("`__unpack` with a computed width")),
            };
            return Ok(self.owned(&format!("ahs_f_unpack({v}, {width}LL)")));
        }
        if is_user {
            if let Some(effects) = self.effects.get(name).filter(|e| e.lends_any()).cloned() {
                return self.emit_lending_call(name, args, &effects);
            }
        }
        let vals = self.emit_args(args)?;
        let joined = vals.join(", ");
        if is_user {
            return Ok(self.owned(&format!("{}({joined})", fn_ident(name))));
        }
        let call = match (name, vals.len()) {
            ("any", 1) => format!("ahs_f_any_all({joined}, 0)"),
            ("all", 1) => format!("ahs_f_any_all({joined}, 1)"),
            ("gcd", 2) => format!("ahs_f_gcd_lcm({joined}, 0)"),
            ("round", 1) => format!("ahs_f_whole({joined}, 0)"),
            ("floor", 1) => format!("ahs_f_whole({joined}, 1)"),
            ("ceil", 1) => format!("ahs_f_whole({joined}, 2)"),
            ("round", 2) => format!("ahs_f_round_places({joined})"),
            ("pow" | stdlib::POW_FN, 2) => format!("ahs_f_pow({joined})"),
            ("fmt" | stdlib::FMT_FN, 2) => format!("ahs_f_fmt({joined})"),
            (stdlib::BY_FN, 1) => format!("ahs_f_by({joined})"),
            (stdlib::CONTRACT_FN, 4) => format!("ahs_f_contract({joined})"),
            // Only `ahsare test` weaves it, and that command runs on the interpreter.
            (stdlib::FUEL_FN, 0) => "ahs_unit()".to_string(),
            ("lcm", 2) => format!("ahs_f_gcd_lcm({joined}, 1)"),
            ("min", 1) => format!("ahs_f_min_max1({joined}, 1)"),
            ("max", 1) => format!("ahs_f_min_max1({joined}, 0)"),
            ("min", 2) => format!("ahs_f_min_max2({joined}, 1)"),
            ("max", 2) => format!("ahs_f_min_max2({joined}, 0)"),
            (other, _) if RUNTIME_BUILTINS.iter().any(|(n, _)| *n == other) => {
                format!("ahs_f_{other}({joined})")
            }
            _ => return Err(LangError::UnknownSymbol(name.to_string())),
        };
        Ok(self.owned(&call))
    }

    fn emit_method(
        &mut self,
        target: &Expr,
        method: &str,
        args: &[Expr],
    ) -> Result<String, LangError> {
        if stdlib::is_mutating_list_method(method) {
            let vals = self.emit_args(args)?;
            let slot = if is_place(target) {
                self.emit_place(target)?
            } else {
                let t = self.emit_expr(target)?;
                let own = self.owned(&format!("ahs_retain({t})"));
                format!("&{own}")
            };
            let call = match (method, vals.len()) {
                ("push" | "append", 1) => format!("ahs_mm_push({slot}, {})", vals[0]),
                ("pop", 0) => format!("ahs_mm_pop({slot})"),
                ("pop", 1) => format!("ahs_mm_pop_at({slot}, {})", vals[0]),
                ("insert", 2) => format!("ahs_mm_insert({slot}, {}, {})", vals[0], vals[1]),
                ("remove", 1) => format!("ahs_mm_remove({slot}, {})", vals[0]),
                ("sort", 0) => format!("ahs_mm_sort({slot})"),
                ("reverse", 0) => format!("ahs_mm_reverse({slot})"),
                _ => {
                    return Err(LangError::RuntimeError(format!(
                        "Method `.{method}()` expects a different number of arguments"
                    )))
                }
            };
            return Ok(self.owned(&call));
        }
        let t = self.emit_expr(target)?;
        let vals = self.emit_args(args)?;
        let mut all = vec![t.clone()];
        all.extend(vals.iter().cloned());
        let joined = all.join(", ");
        let func = match (method, vals.len()) {
            (
                "len" | "keys" | "values" | "items" | "chars" | "upper" | "lower" | "trim"
                | "lines",
                0,
            ) => {
                format!("ahs_m_{method}")
            }
            ("split", 0) => "ahs_m_split0".to_string(),
            (
                "split" | "contains" | "index" | "binary_search" | "join" | "find" | "repeat"
                | "count",
                1,
            ) => {
                format!("ahs_m_{method}")
            }
            ("starts_with" | "startswith", 1) => "ahs_m_starts_with".to_string(),
            ("ends_with" | "endswith", 1) => "ahs_m_ends_with".to_string(),
            ("get" | "slice" | "replace", 2) => format!("ahs_m_{method}"),
            _ => {
                let lit = self.literal(method);
                return Ok(format!("(ahs_no_method({t}, {lit}.u.s->data), ahs_unit())"));
            }
        };
        Ok(self.owned(&format!("{func}({joined})")))
    }

    fn emit_model_init(
        &mut self,
        name: &str,
        given: &[(String, Expr)],
    ) -> Result<String, LangError> {
        let model = *self
            .models
            .get(name)
            .ok_or_else(|| LangError::UnknownSymbol(name.to_string()))?;
        let mut seen = HashSet::new();
        let mut names = Vec::new();
        let mut vals = Vec::new();
        for (fname, e) in given {
            if !seen.insert(fname.as_str()) {
                return Err(LangError::RuntimeError(format!(
                    "Duplicate field `{fname}` in `{name}` instantiation"
                )));
            }
            if !model.fields.iter().any(|f| &f.name == fname) {
                return Err(LangError::RuntimeError(format!(
                    "Unknown field `{fname}` on model `{name}`"
                )));
            }
            names.push(fname.clone());
            vals.push(self.emit_expr(e)?);
        }
        for f in &model.fields {
            if seen.contains(f.name.as_str()) {
                continue;
            }
            let Some(default) = &f.default else {
                return Err(LangError::RuntimeError(format!(
                    "Missing required field `{}` for model `{name}`",
                    f.name
                )));
            };
            // Defaults see only globals, like the interpreter's model defaults.
            let saved = std::mem::take(&mut self.frames);
            let saved_fn = self.in_function;
            self.frames.push(Frame::default());
            self.in_function = true;
            let v = self.emit_expr(default);
            self.frames = saved;
            self.in_function = saved_fn;
            names.push(f.name.clone());
            vals.push(v?);
        }
        let n = model.fields.len();
        let gn = self.fresh("gn");
        let gv = self.fresh("gv");
        let name_list = names
            .iter()
            .map(|s| format!("\"{}\"", escape_c(s)))
            .collect::<Vec<_>>()
            .join(", ");
        let (name_list, val_list) = if names.is_empty() {
            ("\"\"".to_string(), "ahs_unit()".to_string())
        } else {
            (name_list, vals.join(", "))
        };
        self.line(&format!("const char *{gn}[] = {{{name_list}}};"));
        self.line(&format!("AV {gv}[] = {{{val_list}}};"));
        let lit = self.literal(name);
        Ok(self.owned(&format!(
            "ahs_model_new({lit}.u.s->data, {n}, {}, {gn}, {gv})",
            model_table(name)
        )))
    }

    fn emit_list_comp(
        &mut self,
        item: &Expr,
        vars: &[String],
        iter: &Expr,
        cond: Option<&Expr>,
    ) -> Result<String, LangError> {
        let out = self.owned("ahs_list_new(0)");
        let src = self.emit_expr(iter)?;
        let it = self.owned(&format!("ahs_iter({src})"));
        self.line(&format!(
            "if ({it}.u.l->len > AHS_MAX_LOOP_ITERATIONS) ahs_loop_limit();"
        ));
        let k = self.fresh("k");
        self.line(&format!(
            "for (size_t {k} = 0; {k} < {it}.u.l->len; {k}++) {{"
        ));
        self.indent += 1;
        self.push_frame();
        self.temps.push(Vec::new());
        if vars.len() == 1 {
            let c = self.declare_local(&vars[0]);
            self.line(&format!("{c} = ahs_retain({it}.u.l->items[{k}]);"));
        } else {
            let u = self.owned(&format!(
                "ahs_f_unpack({it}.u.l->items[{k}], {}LL)",
                vars.len()
            ));
            for (i, name) in vars.iter().enumerate() {
                let c = self.declare_local(name);
                self.line(&format!("{c} = ahs_retain({u}.u.l->items[{i}]);"));
            }
        }
        let keep = self.fresh("c");
        self.line(&format!("bool {keep} = true;"));
        if let Some(cond) = cond {
            self.open();
            let v = self.emit_expr(cond)?;
            self.line(&format!("{keep} = ahs_truth({v});"));
            self.close();
        }
        self.line(&format!("if ({keep})"));
        self.open();
        let v = self.emit_expr(item)?;
        self.line(&format!("ahs_list_push_move({out}, ahs_retain({v}));"));
        self.close();
        if let Some(temps) = self.temps.pop() {
            for t in temps.iter().rev() {
                self.release_slot(t);
            }
        }
        self.pop_frame();
        self.indent -= 1;
        self.line("}");
        Ok(out)
    }
}

fn compound_char(op: CompoundOp) -> char {
    match op {
        CompoundOp::AddAssign => '+',
        CompoundOp::SubAssign => '-',
        CompoundOp::MulAssign => '*',
        CompoundOp::DivAssign => '/',
        CompoundOp::RemAssign => '%',
    }
}

fn is_place(expr: &Expr) -> bool {
    match expr {
        Expr::Var(..) => true,
        Expr::Index { target, .. } | Expr::FieldAccess { target, .. } => is_place(target),
        _ => false,
    }
}

fn stmt_line(stmt: &Stmt) -> usize {
    stmt.line()
}
