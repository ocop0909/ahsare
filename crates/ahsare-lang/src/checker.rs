//! Static Type, Dimensional Unit, Secret-Taint, Capability, and Symbol Checker.

use crate::ast::*;
use crate::stdlib;
use crate::LangError;
use ahsare_ast::{CapabilityMask, DimVec};
use std::collections::{HashMap, HashSet};

/// Static type inferred or declared during checking.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StaticType {
    Int,
    Float,
    Bool,
    Str,
    Unit,
    Qty(DimVec),
    List(Box<StaticType>),
    Map,
    Model(String),
    Secret(Box<StaticType>),
    Unknown,
}

impl StaticType {
    fn from_ann(ann: &TypeAnn) -> Self {
        match ann {
            TypeAnn::Int64 => StaticType::Int,
            TypeAnn::Float64 => StaticType::Float,
            TypeAnn::Bool => StaticType::Bool,
            TypeAnn::Str => StaticType::Str,
            TypeAnn::Unit => StaticType::Unit,
            TypeAnn::List => StaticType::List(Box::new(StaticType::Unknown)),
            // The element type is for `ahsare prove` and `ahsare test`; the checker treats the
            // list as it treats any other.
            TypeAnn::ListOf(_) => StaticType::List(Box::new(StaticType::Unknown)),
            TypeAnn::Map => StaticType::Map,
            TypeAnn::Model(name) => StaticType::Model(name.clone()),
            TypeAnn::Qty(d) => StaticType::Qty(*d),
            TypeAnn::Secret(inner) => StaticType::Secret(Box::new(Self::from_ann(inner))),
        }
    }

    fn is_secret(&self) -> bool {
        matches!(self, StaticType::Secret(_))
    }

    fn contains_secret(&self) -> bool {
        match self {
            StaticType::Secret(_) => true,
            StaticType::List(inner) => inner.contains_secret(),
            _ => false,
        }
    }

    fn dim(&self) -> Option<DimVec> {
        match self {
            StaticType::Int | StaticType::Float => Some(DimVec::SCALAR),
            StaticType::Qty(d) => Some(*d),
            StaticType::Secret(inner) => inner.dim(),
            _ => None,
        }
    }

    fn join(&self, other: &StaticType) -> StaticType {
        if self == other {
            return self.clone();
        }
        if self.is_secret() || other.is_secret() {
            let l = match self {
                StaticType::Secret(inner) => inner.as_ref(),
                other_t => other_t,
            };
            let r = match other {
                StaticType::Secret(inner) => inner.as_ref(),
                other_t => other_t,
            };
            return StaticType::Secret(Box::new(l.join(r)));
        }
        match (self, other) {
            (StaticType::Int, StaticType::Float) | (StaticType::Float, StaticType::Int) => {
                StaticType::Float
            }
            (StaticType::List(l), StaticType::List(r)) => StaticType::List(Box::new(l.join(r))),
            _ => StaticType::Unknown,
        }
    }
}

struct FnSig {
    arity: usize,
    /// `true` for language built-ins (core or standard library), `false` for program functions.
    builtin: bool,
    /// Declared parameter types (`Unknown` for unannotated parameters); empty for built-ins.
    param_types: Vec<StaticType>,
    return_type: StaticType,
    capabilities: CapabilityMask,
}

struct ModelFieldSig {
    ty: StaticType,
    has_default: bool,
}

struct ModelSig {
    fields: HashMap<String, ModelFieldSig>,
    /// Field names in declaration order, for positional instantiation `Item("pen", 3)`.
    order: Vec<String>,
}

fn register_builtins(fn_sigs: &mut HashMap<String, FnSig>) {
    let mut reg = |name: &str, arity: usize, ret: StaticType, caps: CapabilityMask| {
        fn_sigs.insert(
            name.to_string(),
            FnSig {
                arity,
                builtin: true,
                param_types: Vec::new(),
                return_type: ret,
                capabilities: caps,
            },
        );
    };
    reg("abs", 1, StaticType::Unknown, CapabilityMask::PURE);
    reg("min", 2, StaticType::Unknown, CapabilityMask::PURE);
    reg("max", 2, StaticType::Unknown, CapabilityMask::PURE);
    reg("json_encode", 1, StaticType::Str, CapabilityMask::PURE);
    reg("json_decode", 1, StaticType::Unknown, CapabilityMask::PURE);
    reg(
        "json_decode_exact",
        1,
        StaticType::Unknown,
        CapabilityMask::PURE,
    );
    reg("table_insert", 2, StaticType::Int, CapabilityMask::PURE);
    reg(
        "table_all",
        1,
        StaticType::List(Box::new(StaticType::Unknown)),
        CapabilityMask::PURE,
    );
    reg("table_count", 1, StaticType::Int, CapabilityMask::PURE);
    reg("file_read", 1, StaticType::Str, CapabilityMask::FS);
    reg("file_write", 2, StaticType::Bool, CapabilityMask::FS);
    reg("tool", 2, StaticType::Unknown, CapabilityMask::TOOLS);
    // Internal: what the Python spellings of `habit_calls.rs` call (`pyrt.rs`).
    for name in [
        crate::pyrt::OUT_FN,
        crate::pyrt::ERR_FN,
        crate::pyrt::ARGV_FN,
        crate::pyrt::EXIT_FN,
        crate::pyrt::STDIN_FN,
        crate::pyrt::ORD_FN,
        crate::pyrt::CHR_FN,
        crate::pyrt::NOW_FN,
        crate::pyrt::STR_FN,
        crate::pyrt::REPR_FN,
        crate::pyrt::JSON_FN,
        crate::pyrt::ORDER_FN,
        crate::pyrt::FILL_FN,
        crate::pyrt::DDICT_FN,
        crate::pyrt::DDNEW_FN,
        crate::pyrt::IS_FN,
        crate::pyrt::BOR_FN,
        crate::pyrt::BAND_FN,
        crate::pyrt::BXOR_FN,
        crate::pyrt::IXOR_FN,
        crate::pyrt::IAND_FN,
        crate::pyrt::FIRSTKEY_FN,
        crate::pyrt::SET_FN,
        crate::pyrt::TUPLE_FN,
        crate::pyrt::DICTOF_FN,
        crate::pyrt::ZIPDICT_FN,
        crate::pyrt::WHAT_FN,
        crate::pyrt::CATCHQ_FN,
        crate::pyrt::MARK_FN,
        crate::pyrt::SHL_FN,
        crate::pyrt::MOD_FN,
        crate::pyrt::FDIV_FN,
        crate::pyrt::KEY2_FN,
        crate::pyrt::KEY3_FN,
        crate::pyrt::STRIP_FN,
        crate::pyrt::LSTRIP_FN,
        crate::pyrt::RSTRIP_FN,
        crate::pyrt::BISECTL_FN,
        crate::pyrt::BISECTR_FN,
        crate::pyrt::DIVMOD_FN,
        crate::pyrt::PARTITION_FN,
        crate::pyrt::RPARTITION_FN,
        crate::pyrt::REPLACEN_FN,
        crate::pyrt::SPLITN_FN,
        crate::pyrt::RSPLITN_FN,
        crate::pyrt::FINDFROM_FN,
        crate::pyrt::COUNTFROM_FN,
        crate::pyrt::FLOORDIV_FN,
        crate::pyrt::TITLE_FN,
        crate::pyrt::SWAPCASE_FN,
        crate::pyrt::CAPITALIZE_FN,
        crate::pyrt::ISTITLE_FN,
        crate::pyrt::ZFILL_FN,
        crate::pyrt::CENTER_FN,
        crate::pyrt::LJUST_FN,
        crate::pyrt::RJUST_FN,
        crate::pyrt::GENB_FN,
        crate::pyrt::SETGENB_FN,
        crate::pyrt::SHR_FN,
        crate::pyrt::SETSLICE_FN,
        crate::pyrt::SETSTEP_FN,
        crate::pyrt::RX_FIND,
        crate::pyrt::RX_FINDALL,
        crate::pyrt::RX_FINDITER,
        crate::pyrt::RX_SUB,
        crate::pyrt::RX_SUBN,
        crate::pyrt::RX_SPLIT,
        crate::pyrt::RX_COMPILE,
        crate::pyrt::RX_ESCAPE,
        crate::pyrt::FMT_FN,
        crate::pyrt::PCT_FN,
        crate::pyrt::RANDOM_FN,
        crate::pyrt::BELOW_FN,
        crate::pyrt::RX_METHOD,
        crate::pyrt::RX_GROUP,
        crate::pysys::LIB_FN,
    ] {
        let arity = crate::pyrt::arity(name).unwrap_or(0);
        reg(name, arity, StaticType::Unknown, CapabilityMask::PURE);
    }
    reg(
        crate::pyrt::EXISTS_FN,
        1,
        StaticType::Bool,
        CapabilityMask::FS,
    );
    reg(
        crate::pysys::SYS_FN,
        2,
        StaticType::Unknown,
        CapabilityMask::FS,
    );
    reg(
        crate::pyrt::APPEND_FN,
        2,
        StaticType::Unit,
        CapabilityMask::FS,
    );
    reg(
        crate::lookahead::AHEAD_FN,
        4,
        StaticType::Unit,
        CapabilityMask::PURE,
    );
    reg(
        crate::lookahead::AFTER_FN,
        6,
        StaticType::Unit,
        CapabilityMask::PURE,
    );
    reg(
        "tensor_t158_bench",
        3,
        StaticType::Map,
        CapabilityMask::PURE,
    );
    reg("len", 1, StaticType::Int, CapabilityMask::PURE);
    reg("sum", 1, StaticType::Unknown, CapabilityMask::PURE);
    reg(
        "sorted",
        1,
        StaticType::List(Box::new(StaticType::Unknown)),
        CapabilityMask::PURE,
    );
    reg("reversed", 1, StaticType::Unknown, CapabilityMask::PURE);
    reg(
        stdlib::FLAT_FN,
        1,
        StaticType::Unknown,
        CapabilityMask::PURE,
    );
    reg(stdlib::TALLY_FN, 1, StaticType::Map, CapabilityMask::PURE);
    reg("int", 1, StaticType::Int, CapabilityMask::PURE);
    reg("float", 1, StaticType::Float, CapabilityMask::PURE);
    reg("str", 1, StaticType::Str, CapabilityMask::PURE);
    reg("gcd", 2, StaticType::Int, CapabilityMask::PURE);
    reg("round", 1, StaticType::Unknown, CapabilityMask::PURE);
    reg("floor", 1, StaticType::Int, CapabilityMask::PURE);
    reg("ceil", 1, StaticType::Int, CapabilityMask::PURE);
    reg("sqrt", 1, StaticType::Float, CapabilityMask::PURE);
    for name in [
        "sin", "cos", "tan", "asin", "acos", "atan", "exp", "log", "log2", "log10",
    ] {
        reg(name, 1, StaticType::Float, CapabilityMask::PURE);
    }
    reg("atan2", 2, StaticType::Float, CapabilityMask::PURE);
    reg("hypot", 2, StaticType::Float, CapabilityMask::PURE);
    reg("pow", 2, StaticType::Unknown, CapabilityMask::PURE);
    reg(stdlib::POW_FN, 2, StaticType::Unknown, CapabilityMask::PURE);
    reg("fmt", 2, StaticType::Str, CapabilityMask::PURE);
    reg(
        stdlib::BY_FN,
        1,
        StaticType::List(Box::new(StaticType::Unknown)),
        CapabilityMask::PURE,
    );
    reg(
        stdlib::MAXBY_FN,
        1,
        StaticType::Unknown,
        CapabilityMask::PURE,
    );
    reg(
        stdlib::MINBY_FN,
        1,
        StaticType::Unknown,
        CapabilityMask::PURE,
    );
    reg(stdlib::FMT_FN, 2, StaticType::Str, CapabilityMask::PURE);
    reg(
        stdlib::CONTRACT_FN,
        4,
        StaticType::Unknown,
        CapabilityMask::PURE,
    );
    reg(
        stdlib::FUEL_FN,
        0,
        StaticType::Unknown,
        CapabilityMask::PURE,
    );
    reg(
        stdlib::INT_LIST_FN,
        1,
        StaticType::Bool,
        CapabilityMask::PURE,
    );
    reg("lcm", 2, StaticType::Int, CapabilityMask::PURE);
    reg("counts", 1, StaticType::Map, CapabilityMask::PURE);
    reg("zip", 2, StaticType::Unknown, CapabilityMask::PURE);
    reg("enumerate", 1, StaticType::Unknown, CapabilityMask::PURE);
    reg("any", 1, StaticType::Bool, CapabilityMask::PURE);
    reg("all", 1, StaticType::Bool, CapabilityMask::PURE);
    reg("even", 1, StaticType::Bool, CapabilityMask::PURE);
    reg("type", 1, StaticType::Str, CapabilityMask::PURE);
    reg("odd", 1, StaticType::Bool, CapabilityMask::PURE);
    reg(
        "digits",
        1,
        StaticType::List(Box::new(StaticType::Int)),
        CapabilityMask::PURE,
    );
    reg(
        "csv",
        1,
        StaticType::List(Box::new(StaticType::Map)),
        CapabilityMask::PURE,
    );
    reg(
        "matmul",
        2,
        StaticType::List(Box::new(StaticType::List(Box::new(StaticType::Unknown)))),
        CapabilityMask::PURE,
    );
    reg(
        stdlib::UNPACK_FN,
        2,
        StaticType::Unknown,
        CapabilityMask::PURE,
    );
    reg(
        stdlib::PAIRS_FN,
        1,
        StaticType::Unknown,
        CapabilityMask::PURE,
    );
}

fn validate_type_ann(
    ann: &TypeAnn,
    model_names: &HashSet<String>,
    line: usize,
) -> Result<(), LangError> {
    match ann {
        TypeAnn::Model(name) if !model_names.contains(name) => Err(LangError::ParseError {
            line,
            msg: format!(
                "Unknown type annotation `{name}`{}",
                crate::hints::type_hint(name)
            ),
        }),
        TypeAnn::Secret(inner) => validate_type_ann(inner, model_names, line),
        _ => Ok(()),
    }
}

thread_local! {
    /// Line of the declaration or statement the checker examined last; an error raised by
    /// [`check_program`] belongs to it (used by `ahsare check --json`).
    static LAST_LINE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn note_line(line: usize) {
    LAST_LINE.with(|l| l.set(line));
}

/// Source line of the declaration or statement the most recent [`check_program`] call on this
/// thread examined last (0 if none).
pub(crate) fn last_checked_line() -> usize {
    LAST_LINE.with(|l| l.get())
}

thread_local! {
    /// The program being checked is read by Python's rules.
    static PYTHON: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A name a value has not. In a program read by Python's rules that is an error of the line
/// when it runs: `conn = None`, and later `if conn: conn.close()`.
fn no_such_name(message: String) -> Result<StaticType, LangError> {
    if PYTHON.with(std::cell::Cell::get) {
        return Ok(StaticType::Unknown);
    }
    Err(LangError::RuntimeError(message))
}

/// Validates symbols, capabilities, dimensional algebra, and secret non-leakage.
pub fn check_program(program: &Program) -> Result<(), LangError> {
    PYTHON.with(|p| p.set(crate::effects::reads_as_python(program)));
    note_line(0);
    let mut model_names: HashSet<String> = HashSet::new();
    for m in &program.models {
        note_line(m.line);
        if !model_names.insert(m.name.clone()) {
            return Err(LangError::RuntimeError(format!(
                "Duplicate model declaration `{}`",
                m.name
            )));
        }
    }

    let mut fn_sigs: HashMap<String, FnSig> = HashMap::new();
    register_builtins(&mut fn_sigs);

    let mut user_fn_names: HashSet<&str> = HashSet::new();
    for f in &program.functions {
        note_line(f.line);
        if !user_fn_names.insert(f.name.as_str()) {
            return Err(LangError::RuntimeError(format!(
                "Duplicate function declaration `{}`",
                f.name
            )));
        }
        // Standard-library names (`len`, `sum`, `str`, ...) may be redefined by the program, as in
        // Python; the core built-ins may not. `tool` came late (docs/DESIGN_V13.md), so a
        // program that has a function of that name keeps it.
        if fn_sigs.contains_key(&f.name) && !stdlib::is_stdlib_function(&f.name) && f.name != "tool"
        {
            return Err(LangError::RuntimeError(format!(
                "`{}` is a built-in function and cannot be redefined",
                f.name
            )));
        }
        let mut param_names: HashSet<&str> = HashSet::new();
        for p in &f.params {
            if !param_names.insert(p.name.as_str()) {
                return Err(LangError::RuntimeError(format!(
                    "Duplicate parameter `{}` in function `{}`",
                    p.name, f.name
                )));
            }
            if let Some(ann) = &p.ty {
                validate_type_ann(ann, &model_names, f.line)?;
            }
        }
        if let Some(ann) = &f.return_type {
            validate_type_ann(ann, &model_names, f.line)?;
        }
        let ret = f
            .return_type
            .as_ref()
            .map(StaticType::from_ann)
            .unwrap_or(StaticType::Unknown);
        fn_sigs.insert(
            f.name.clone(),
            FnSig {
                arity: f.params.len(),
                builtin: false,
                param_types: f
                    .params
                    .iter()
                    .map(|p| {
                        p.ty.as_ref()
                            .map(StaticType::from_ann)
                            .unwrap_or(StaticType::Unknown)
                    })
                    .collect(),
                return_type: ret,
                capabilities: f.capabilities,
            },
        );
    }

    let mut models: HashMap<String, ModelSig> = HashMap::new();
    let mut globals: HashMap<String, StaticType> = HashMap::new();

    // Check model field declarations and default expressions
    for m in &program.models {
        note_line(m.line);
        let mut fields = HashMap::new();
        // Field defaults run at every instantiation site, in whatever context instantiates the
        // model, so they must be pure: otherwise a pure function could reach `file_read` or a
        // `uses FS` function simply by writing `Model()`.
        let mut field_checker = Checker {
            fn_sigs: &fn_sigs,
            models: &models,
            globals: &mut globals,
            scopes: Vec::new(),
            caller_name: Some(format!("<model {}>", m.name)),
            caller_caps: CapabilityMask::PURE,
            declared_ret: None,
            in_function: false,
        };
        for field in &m.fields {
            if fields.contains_key(&field.name) {
                return Err(LangError::RuntimeError(format!(
                    "Duplicate field `{}` on model `{}`",
                    field.name, m.name
                )));
            }
            if let Some(ann) = &field.ty {
                validate_type_ann(ann, &model_names, field.line)?;
            }
            let def_ty = match &field.default {
                Some(def_expr) => Some(field_checker.check_expr(def_expr)?),
                None => None,
            };
            let final_ty = match (&field.ty, def_ty) {
                (Some(ann), Some(dt)) => {
                    let expected = StaticType::from_ann(ann);
                    check_declared_compat(&expected, &dt, "=")?;
                    expected
                }
                (Some(ann), None) => StaticType::from_ann(ann),
                (None, Some(dt)) => dt,
                (None, None) => StaticType::Unknown,
            };
            fields.insert(
                field.name.clone(),
                ModelFieldSig {
                    ty: final_ty,
                    has_default: field.default.is_some(),
                },
            );
        }
        let order = m.fields.iter().map(|f| f.name.clone()).collect();
        models.insert(m.name.clone(), ModelSig { fields, order });
    }

    let mut init_checker = Checker {
        fn_sigs: &fn_sigs,
        models: &models,
        globals: &mut globals,
        scopes: Vec::new(),
        caller_name: None,
        caller_caps: CapabilityMask(!0),
        declared_ret: None,
        in_function: false,
    };

    for g in &program.globals {
        note_line(g.line);
        if let Some(ann) = &g.ty {
            validate_type_ann(ann, &model_names, g.line)?;
        }
        let ty = init_checker.check_expr(&g.init)?;
        let final_ty = match &g.ty {
            Some(ann) => {
                let expected = StaticType::from_ann(ann);
                check_declared_compat(&expected, &ty, "=")?;
                expected
            }
            None => ty,
        };
        init_checker.globals.insert(g.name.clone(), final_ty);
    }

    // Pre-register direct state declarations inside `sayfa` / `page` / `view` / `ekran`
    for v in &program.views {
        note_line(v.line);
        let mut view_init_checker = Checker {
            fn_sigs: &fn_sigs,
            models: &models,
            globals: &mut globals,
            scopes: vec![HashMap::new()],
            caller_name: None,
            caller_caps: CapabilityMask(!0),
            declared_ret: None,
            in_function: false,
        };
        view_init_checker.collect_view_state_vars(&v.body)?;
    }

    // Functions see the names the script binds outside any block (`LIMIT = 10` above or
    // below them), as an outermost scope under their parameters.
    let script = script_names(program, &fn_sigs, &models, &globals);

    // Check functions
    for f in &program.functions {
        note_line(f.line);
        let mut checker = Checker {
            fn_sigs: &fn_sigs,
            models: &models,
            globals: &mut globals,
            scopes: vec![script.clone(), HashMap::new()],
            caller_name: Some(f.name.clone()),
            caller_caps: f.capabilities,
            declared_ret: f.return_type.as_ref().map(StaticType::from_ann),
            in_function: true,
        };
        for p in &f.params {
            let p_ty =
                p.ty.as_ref()
                    .map(StaticType::from_ann)
                    .unwrap_or(StaticType::Unknown);
            checker.scopes[1].insert(p.name.clone(), p_ty);
        }
        checker.check_stmts(&f.body)?;
    }

    // Check views (host-level UI capability context)
    for v in &program.views {
        note_line(v.line);
        let mut checker = Checker {
            fn_sigs: &fn_sigs,
            models: &models,
            globals: &mut globals,
            scopes: vec![HashMap::new()],
            caller_name: None,
            caller_caps: CapabilityMask(!0),
            declared_ret: None,
            in_function: false,
        };
        checker.check_ui_stmts(&v.body)?;
    }

    // Check routes (host-level endpoint context)
    for r in &program.routes {
        note_line(r.line);
        let mut checker = Checker {
            fn_sigs: &fn_sigs,
            models: &models,
            globals: &mut globals,
            scopes: vec![HashMap::new()],
            caller_name: None,
            caller_caps: CapabilityMask(!0),
            declared_ret: None,
            in_function: false,
        };
        let last_ty = checker.check_stmts(&r.body)?;
        if let Some(ty) = last_ty {
            if ty.contains_secret() {
                return Err(LangError::SecretLeak(format!(
                    "Route `{} {}` cannot return a secret value",
                    r.method, r.path
                )));
            }
        }
    }

    // Check top-level statements (host-level execution context)
    if !program.top_stmts.is_empty() {
        let mut checker = Checker {
            fn_sigs: &fn_sigs,
            models: &models,
            globals: &mut globals,
            scopes: vec![HashMap::new()],
            caller_name: None,
            caller_caps: CapabilityMask(!0),
            declared_ret: None,
            in_function: false,
        };
        let _ = checker.check_stmts(&program.top_stmts)?;
    }

    // A call whose arguments are all written out can be held against the callee's
    // `requires` lines now, before anything runs.
    if let Some((line, err)) = crate::contracts::literal_call_fault(program) {
        note_line(line);
        return Err(err);
    }
    Ok(())
}

struct Checker<'a> {
    fn_sigs: &'a HashMap<String, FnSig>,
    models: &'a HashMap<String, ModelSig>,
    globals: &'a mut HashMap<String, StaticType>,
    scopes: Vec<HashMap<String, StaticType>>,
    caller_name: Option<String>,
    caller_caps: CapabilityMask,
    /// Declared (annotated) return type of the function being checked, if any.
    declared_ret: Option<StaticType>,
    /// Checking a function body: `scopes[0]` then holds the script-level names.
    in_function: bool,
}

/// Types of the names the script's own statements bind outside any block. They are what a
/// function can read besides its parameters, locals and the declared globals.
///
/// The statements are checked on a scratch copy of the globals; a statement that fails stops
/// the typing (the error itself is reported when the script is checked for real) and the
/// names after it stay `Unknown`, which the run-time checks still cover.
fn script_names(
    program: &Program,
    fn_sigs: &HashMap<String, FnSig>,
    models: &HashMap<String, ModelSig>,
    globals: &HashMap<String, StaticType>,
) -> HashMap<String, StaticType> {
    let mut names: HashMap<String, StaticType> = program
        .top_stmts
        .iter()
        .filter_map(|s| match s {
            Stmt::Let { name, .. } => Some((name.clone(), StaticType::Unknown)),
            _ => None,
        })
        .collect();
    if names.is_empty() {
        return names;
    }
    let mut scratch = globals.clone();
    let mut checker = Checker {
        fn_sigs,
        models,
        globals: &mut scratch,
        scopes: vec![HashMap::new()],
        caller_name: None,
        caller_caps: CapabilityMask(!0),
        declared_ret: None,
        in_function: false,
    };
    for stmt in &program.top_stmts {
        if checker.check_stmt(stmt).is_err() {
            break;
        }
    }
    for (name, ty) in checker.scopes.swap_remove(0) {
        if let Some(slot) = names.get_mut(&name) {
            *slot = ty;
        }
    }
    names
}

impl<'a> Checker<'a> {
    fn lookup_var(&self, name: &str) -> Option<StaticType> {
        for scope in self.scopes.iter().rev() {
            if let Some(ty) = scope.get(name) {
                return Some(ty.clone());
            }
        }
        self.globals.get(name).cloned()
    }

    /// Returns `true` if `name` resolves to a binding of the innermost (current) scope.
    fn declared_in_current_scope(&self, name: &str) -> bool {
        match self
            .scopes
            .iter()
            .rposition(|scope| scope.contains_key(name))
        {
            Some(idx) => idx + 1 == self.scopes.len(),
            None => false,
        }
    }

    fn set_var_type(&mut self, name: &str, ty: StaticType) -> Result<(), LangError> {
        for scope in self.scopes.iter_mut().rev() {
            if let Some(existing) = scope.get_mut(name) {
                *existing = ty;
                return Ok(());
            }
        }
        if let Some(existing) = self.globals.get_mut(name) {
            *existing = ty;
            return Ok(());
        }
        Err(LangError::UnknownSymbol(name.to_string()))
    }

    /// Inside a function `count = count + 1` would read the script-level `count` and store
    /// the result in a new local, leaving the script's variable untouched. That is never what
    /// was meant, so it is an error that says how to write the update.
    fn reject_shadowing_update(&self, name: &str, value: &Expr) -> Result<(), LangError> {
        if !self.in_function
            || self.scopes[1..].iter().any(|s| s.contains_key(name))
            || !self.scopes[0].contains_key(name)
        {
            return Ok(());
        }
        let mut reads = std::collections::BTreeSet::new();
        crate::desugar::collect_free_vars(value, &Default::default(), &mut reads);
        if !reads.contains(name) {
            return Ok(());
        }
        Err(LangError::RuntimeError(format!(
            "`{name} = ...` inside a function makes a new local variable, but its value reads the script's `{name}`. \
             To update the script's variable write `{name} += ...`, or declare it with `var {name} = ...` at script level"
        )))
    }

    fn check_stmts(&mut self, stmts: &[Stmt]) -> Result<Option<StaticType>, LangError> {
        let mut last_expr_ty = None;
        for stmt in stmts {
            last_expr_ty = self.check_stmt(stmt)?;
        }
        Ok(last_expr_ty)
    }

    fn check_stmt(&mut self, stmt: &Stmt) -> Result<Option<StaticType>, LangError> {
        note_line(stmt.line());
        match stmt {
            Stmt::Let {
                name, ty, value, ..
            } => {
                self.reject_shadowing_update(name, value)?;
                let val_ty = self.check_expr(value)?;
                let final_ty = match ty {
                    Some(ann) => {
                        let expected = StaticType::from_ann(ann);
                        check_declared_compat(&expected, &val_ty, "=")?;
                        expected
                    }
                    None => val_ty,
                };
                if let Some(scope) = self.scopes.last_mut() {
                    scope.insert(name.clone(), final_ty);
                } else {
                    self.globals.insert(name.clone(), final_ty);
                }
                Ok(None)
            }
            Stmt::Assign { name, value, .. } => {
                let existing_ty = self
                    .lookup_var(name)
                    .ok_or_else(|| LangError::UnknownSymbol(name.clone()))?;
                let val_ty = self.check_expr(value)?;
                check_type_compat(&existing_ty, &val_ty, "=")?;
                // Overwriting a secret variable with a public value only makes it public for the
                // rest of the block that performs the assignment: the other control-flow paths
                // keep the secret value, so inside a nested block (`if` / loop body) the public
                // type is recorded as a block-local shadow and the outer binding stays secret.
                if existing_ty.contains_secret()
                    && !val_ty.contains_secret()
                    && !self.declared_in_current_scope(name)
                {
                    if let Some(scope) = self.scopes.last_mut() {
                        scope.insert(name.clone(), val_ty);
                    }
                } else {
                    self.set_var_type(name, val_ty)?;
                }
                Ok(None)
            }
            Stmt::CompoundAssign {
                name, op, value, ..
            } => {
                let lhs_ty = self
                    .lookup_var(name)
                    .ok_or_else(|| LangError::UnknownSymbol(name.clone()))?;
                let rhs_ty = self.check_expr(value)?;
                let op_str = op.bin_op().as_str();
                let result_ty = check_binop_types(op_str, &lhs_ty, &rhs_ty)?;
                self.set_var_type(name, result_ty)?;
                Ok(None)
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                let cond_ty = self.check_expr(cond)?;
                if cond_ty.is_secret() {
                    return Err(LangError::SecretLeak(
                        "Cannot branch `if` on a secret value".into(),
                    ));
                }
                self.scopes.push(HashMap::new());
                let _ = self.check_stmts(then_body)?;
                self.scopes.pop();
                if !else_body.is_empty() {
                    self.scopes.push(HashMap::new());
                    let _ = self.check_stmts(else_body)?;
                    self.scopes.pop();
                }
                Ok(None)
            }
            Stmt::Try {
                body,
                err_name,
                handler,
                ..
            } => {
                self.scopes.push(HashMap::new());
                let _ = self.check_stmts(body)?;
                self.scopes.pop();
                let mut frame = HashMap::new();
                if let Some(name) = err_name {
                    frame.insert(name.clone(), StaticType::Str);
                }
                self.scopes.push(frame);
                let _ = self.check_stmts(handler)?;
                self.scopes.pop();
                Ok(None)
            }
            Stmt::Break { .. } | Stmt::Continue { .. } => Ok(None),
            Stmt::Raise { value, .. } => {
                let ty = self.check_expr(value)?;
                if ty.contains_secret() {
                    return Err(LangError::SecretLeak(
                        "Cannot `raise` / `fırlat` a secret value (the message is observable)"
                            .into(),
                    ));
                }
                Ok(None)
            }
            Stmt::While { cond, body, .. } => {
                let cond_ty = self.check_expr(cond)?;
                if cond_ty.is_secret() {
                    return Err(LangError::SecretLeak(
                        "Cannot branch `while` on a secret value".into(),
                    ));
                }
                self.scopes.push(HashMap::new());
                let _ = self.check_stmts(body)?;
                self.scopes.pop();
                Ok(None)
            }
            Stmt::For {
                var, iter, body, ..
            } => {
                let iter_ty = self.check_expr(iter)?;
                if iter_ty.contains_secret() {
                    return Err(LangError::SecretLeak(
                        "Cannot iterate `for` over a secret value".into(),
                    ));
                }
                let elem_ty = element_type(iter_ty);
                self.scopes.push(HashMap::new());
                if let Some(scope) = self.scopes.last_mut() {
                    scope.insert(var.clone(), elem_ty);
                }
                let _ = self.check_stmts(body)?;
                self.scopes.pop();
                Ok(None)
            }
            Stmt::IndexAssign {
                target,
                index,
                op,
                value,
                ..
            } => {
                let tt = self.check_expr(target)?;
                let it = self.check_expr(index)?;
                if tt.is_secret() || it.contains_secret() {
                    return Err(LangError::SecretLeak(
                        "Cannot index or mutate with secret value".into(),
                    ));
                }
                let vt = self.check_expr(value)?;
                if let Some(cop) = op {
                    let elem_ty = match tt {
                        StaticType::List(inner) => *inner,
                        _ => StaticType::Unknown,
                    };
                    let op_str = cop.bin_op().as_str();
                    let _ = check_binop_types(op_str, &elem_ty, &vt)?;
                }
                Ok(None)
            }
            Stmt::FieldAssign {
                target,
                field,
                op,
                value,
                ..
            } => {
                let tt = self.check_expr(target)?;
                if tt.is_secret() {
                    return Err(LangError::SecretLeak(
                        "Cannot mutate field on a secret value".into(),
                    ));
                }
                let vt = self.check_expr(value)?;
                if let StaticType::Model(model_name) = &tt {
                    let field_ty = self.lookup_model_field(model_name, field)?;
                    if let Some(cop) = op {
                        let op_str = cop.bin_op().as_str();
                        let _ = check_binop_types(op_str, &field_ty, &vt)?;
                    } else {
                        check_declared_compat(&field_ty, &vt, "=")?;
                    }
                }
                Ok(None)
            }
            Stmt::Return { value, .. } => {
                if let Some(expr) = value {
                    let ty = self.check_expr(expr)?;
                    if self.caller_name.is_none() && ty.contains_secret() {
                        return Err(LangError::SecretLeak(
                            "Route cannot return a secret value".into(),
                        ));
                    }
                    if let Some(declared) = &self.declared_ret {
                        check_declared_compat(declared, &ty, "return")?;
                    }
                    Ok(Some(ty))
                } else {
                    Ok(Some(StaticType::Unit))
                }
            }
            Stmt::Expr { expr, .. } => {
                let ty = self.check_expr(expr)?;
                Ok(Some(ty))
            }
        }
    }

    fn check_ui_stmts(&mut self, stmts: &[UiStmt]) -> Result<(), LangError> {
        for stmt in stmts {
            match stmt {
                UiStmt::Title { expr, .. }
                | UiStmt::Text { expr, .. }
                | UiStmt::Badge { expr, .. } => {
                    let ty = self.check_expr(expr)?;
                    if ty.contains_secret() {
                        return Err(LangError::SecretLeak(
                            "Cannot display secret value in UI node".into(),
                        ));
                    }
                }
                UiStmt::Button { label, action, .. } => {
                    let ty = self.check_expr(label)?;
                    if ty.contains_secret() {
                        return Err(LangError::SecretLeak(
                            "Cannot display secret value in Button label".into(),
                        ));
                    }
                    let ButtonAction::Stmts(stmts) = action;
                    self.scopes.push(HashMap::new());
                    let _ = self.check_stmts(stmts)?;
                    self.scopes.pop();
                }
                UiStmt::Slider {
                    label,
                    var_name,
                    min,
                    max,
                    ..
                } => {
                    let lty = self.check_expr(label)?;
                    if lty.is_secret() {
                        return Err(LangError::SecretLeak(
                            "Cannot display secret value in Slider label".into(),
                        ));
                    }
                    let vty = self
                        .lookup_var(var_name)
                        .ok_or_else(|| LangError::UnknownSymbol(var_name.clone()))?;
                    if vty.is_secret() {
                        return Err(LangError::SecretLeak(
                            "Cannot bind Slider to a secret variable".into(),
                        ));
                    }
                    let min_ty = self.check_expr(min)?;
                    let max_ty = self.check_expr(max)?;
                    if min_ty.is_secret() || max_ty.is_secret() {
                        return Err(LangError::SecretLeak(
                            "Cannot use secret value in Slider bounds".into(),
                        ));
                    }
                }
                UiStmt::Progress {
                    label, value, max, ..
                } => {
                    let lty = self.check_expr(label)?;
                    let vty = self.check_expr(value)?;
                    let mty = self.check_expr(max)?;
                    if lty.contains_secret() || vty.contains_secret() || mty.contains_secret() {
                        return Err(LangError::SecretLeak(
                            "Cannot expose secret value in Progress bar".into(),
                        ));
                    }
                }
                UiStmt::Container { children, .. } => {
                    self.scopes.push(HashMap::new());
                    let res = self.check_ui_stmts(children);
                    self.scopes.pop();
                    res?;
                }
                UiStmt::If {
                    cond,
                    then_body,
                    else_body,
                    ..
                } => {
                    let cty = self.check_expr(cond)?;
                    if cty.is_secret() {
                        return Err(LangError::SecretLeak(
                            "Cannot branch UI `if` on secret value".into(),
                        ));
                    }
                    self.scopes.push(HashMap::new());
                    let res_t = self.check_ui_stmts(then_body);
                    self.scopes.pop();
                    res_t?;
                    self.scopes.push(HashMap::new());
                    let res_e = self.check_ui_stmts(else_body);
                    self.scopes.pop();
                    res_e?;
                }
                UiStmt::Stmt(stmt) => {
                    if let Stmt::Assign { name, value, .. } = stmt {
                        if self.lookup_var(name).is_none() {
                            let val_ty = self.check_expr(value)?;
                            self.globals.insert(name.clone(), val_ty);
                            continue;
                        }
                    }
                    let _ = self.check_stmt(stmt)?;
                }
            }
        }
        Ok(())
    }

    fn collect_view_state_vars(&mut self, stmts: &[UiStmt]) -> Result<(), LangError> {
        for stmt in stmts {
            match stmt {
                UiStmt::Stmt(Stmt::Let {
                    name, ty, value, ..
                }) => {
                    let val_ty = self.check_expr(value)?;
                    let final_ty = match ty {
                        Some(ann) => {
                            let expected = StaticType::from_ann(ann);
                            check_declared_compat(&expected, &val_ty, "=")?;
                            expected
                        }
                        None => val_ty,
                    };
                    if let Some(scope) = self.scopes.last_mut() {
                        scope.insert(name.clone(), final_ty);
                    }
                }
                UiStmt::Stmt(Stmt::Assign { name, value, .. }) => {
                    let in_local = self.scopes.iter().any(|s| s.contains_key(name));
                    if !in_local && !self.globals.contains_key(name) {
                        let val_ty = self.check_expr(value)?;
                        self.globals.insert(name.clone(), val_ty);
                    }
                }
                UiStmt::Container { children, .. } => {
                    self.scopes.push(HashMap::new());
                    let res = self.collect_view_state_vars(children);
                    self.scopes.pop();
                    res?;
                }
                UiStmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    self.scopes.push(HashMap::new());
                    let res_t = self.collect_view_state_vars(then_body);
                    self.scopes.pop();
                    res_t?;
                    self.scopes.push(HashMap::new());
                    let res_e = self.collect_view_state_vars(else_body);
                    self.scopes.pop();
                    res_e?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn check_expr(&mut self, expr: &Expr) -> Result<StaticType, LangError> {
        match expr {
            Expr::IntLit(_, _) => Ok(StaticType::Int),
            Expr::FloatLit(_, _) => Ok(StaticType::Float),
            Expr::BoolLit(_, _) => Ok(StaticType::Bool),
            Expr::StrLit(_, _) => Ok(StaticType::Str),
            Expr::UnitLit(_) => Ok(StaticType::Unit),
            Expr::QtyLit { dim, .. } => Ok(StaticType::Qty(*dim)),
            Expr::StrInterp(parts, _) => {
                for part in parts {
                    if let InterpPart::Expr(inner) = part {
                        let ty = self.check_expr(inner)?;
                        if ty.contains_secret() {
                            return Err(LangError::SecretLeak(
                                "Cannot interpolate secret value into string".into(),
                            ));
                        }
                    }
                }
                Ok(StaticType::Str)
            }
            Expr::Var(name, _) => self
                .lookup_var(name)
                .ok_or_else(|| LangError::UnknownSymbol(name.clone())),
            Expr::Unary { op, expr, .. } => {
                let inner = self.check_expr(expr)?;
                match op {
                    UnaryOp::Neg | UnaryOp::Not => Ok(inner),
                }
            }
            Expr::Binary {
                op, left, right, ..
            } => {
                let lt = self.check_expr(left)?;
                let rt = self.check_expr(right)?;
                check_binop_types(op.as_str(), &lt, &rt)
            }
            Expr::Secret { expr, .. } => {
                let inner = self.check_expr(expr)?;
                if inner.is_secret() {
                    Ok(inner)
                } else {
                    Ok(StaticType::Secret(Box::new(inner)))
                }
            }
            Expr::Print { args, .. } => {
                for arg in args {
                    let ty = self.check_expr(arg)?;
                    if ty.contains_secret() {
                        return Err(LangError::SecretLeak(
                            "Cannot pass secret value to `print` / `yaz`".into(),
                        ));
                    }
                }
                Ok(StaticType::Unit)
            }
            Expr::ListLit(items, _) => {
                let mut elem_ty: Option<StaticType> = None;
                for item in items {
                    let ty = self.check_expr(item)?;
                    elem_ty = Some(match elem_ty {
                        Some(prev) => prev.join(&ty),
                        None => ty,
                    });
                }
                Ok(StaticType::List(Box::new(
                    elem_ty.unwrap_or(StaticType::Unknown),
                )))
            }
            Expr::Cond {
                cond,
                then_expr,
                else_expr,
                ..
            } => {
                if self.check_expr(cond)?.is_secret() {
                    return Err(LangError::SecretLeak(
                        "Cannot choose a branch of `a if c else b` on a secret value".into(),
                    ));
                }
                let t = self.check_expr(then_expr)?;
                let e = self.check_expr(else_expr)?;
                Ok(t.join(&e))
            }
            Expr::ListComp {
                item,
                vars,
                iter,
                cond,
                ..
            } => {
                let iter_ty = self.check_expr(iter)?;
                if iter_ty.contains_secret() {
                    return Err(LangError::SecretLeak(
                        "Cannot iterate a comprehension over a secret value".into(),
                    ));
                }
                let elem_ty = element_type(iter_ty);
                let mut scope = HashMap::new();
                for var in vars {
                    let ty = if vars.len() == 1 {
                        elem_ty.clone()
                    } else {
                        StaticType::Unknown
                    };
                    scope.insert(var.clone(), ty);
                }
                self.scopes.push(scope);
                let result = (|| {
                    if let Some(c) = cond {
                        if self.check_expr(c)?.is_secret() {
                            return Err(LangError::SecretLeak(
                                "Cannot filter a comprehension on a secret value".into(),
                            ));
                        }
                    }
                    self.check_expr(item)
                })();
                self.scopes.pop();
                Ok(StaticType::List(Box::new(result?)))
            }
            Expr::MapLit(entries, _) => {
                for (k, v) in entries {
                    let kt = self.check_expr(k)?;
                    if kt.contains_secret() {
                        return Err(LangError::SecretLeak(
                            "Cannot use secret value as map key".into(),
                        ));
                    }
                    let _ = self.check_expr(v)?;
                }
                Ok(StaticType::Map)
            }
            Expr::Range { start, end, .. } => {
                let st = self.check_expr(start)?;
                let et = self.check_expr(end)?;
                if st.is_secret() || et.is_secret() {
                    return Err(LangError::SecretLeak(
                        "Cannot construct range from secret bounds".into(),
                    ));
                }
                Ok(StaticType::List(Box::new(StaticType::Int)))
            }
            Expr::Index { target, index, .. } => {
                let tt = self.check_expr(target)?;
                let it = self.check_expr(index)?;
                if tt.is_secret() || it.contains_secret() {
                    return Err(LangError::SecretLeak(
                        "Cannot index using or into a secret value".into(),
                    ));
                }
                match tt {
                    StaticType::List(elem) => Ok(*elem),
                    _ => Ok(StaticType::Unknown),
                }
            }
            Expr::FieldAccess { target, field, .. } => {
                let tt = self.check_expr(target)?;
                if tt.is_secret() {
                    return Err(LangError::SecretLeak(
                        "Cannot access field on a secret value".into(),
                    ));
                }
                self.field_type(tt, field)
            }
            Expr::MethodCall {
                target,
                method,
                args,
                ..
            } => {
                let tt = self.check_expr(target)?;
                if tt.is_secret() {
                    return Err(LangError::SecretLeak(
                        "Cannot call method on a secret value".into(),
                    ));
                }
                let mut arg_tys = Vec::with_capacity(args.len());
                for a in args {
                    arg_tys.push(self.check_expr(a)?);
                }
                // Appending a secret makes the list variable secret-bearing from here on, so later
                // branches on its elements are rejected statically, not only at run time.
                if matches!(method.as_str(), "push" | "append") && arg_tys.len() == 1 {
                    if let (Expr::Var(name, _), StaticType::List(inner)) = (target.as_ref(), &tt) {
                        if arg_tys[0].contains_secret() && !inner.contains_secret() {
                            let joined = StaticType::List(Box::new(inner.join(&arg_tys[0])));
                            self.set_var_type(name, joined)?;
                        }
                    }
                }
                if let Some(ty) = stdlib_method_type(&tt, method, &arg_tys) {
                    return ty;
                }
                self.check_method_call(&tt, method, &arg_tys)
            }
            Expr::ModelInit { name, fields, .. } => self.check_model_init(name, fields),
            Expr::Call { name, args, .. } => {
                if !self.fn_sigs.contains_key(name) {
                    if let Some(model) = self.models.get(name) {
                        let named = positional_fields(name, &model.order, args)?;
                        return self.check_model_init(name, &named);
                    }
                }
                let sig = self
                    .fn_sigs
                    .get(name)
                    .ok_or_else(|| LangError::UnknownSymbol(name.clone()))?;
                let one_arg_extreme =
                    sig.builtin && matches!(name.as_str(), "min" | "max") && args.len() == 1;
                // `round(x)` and `round(x, places)`.
                let round_places = sig.builtin
                    && ((name == "round" || name == "log") && args.len() == 2
                        || name == "pow" && args.len() == 3);
                // `tool("name")` and `tool("name", {..})`.
                let tool_no_args = sig.builtin && name == "tool" && args.len() == 1;
                if args.len() != sig.arity && !one_arg_extreme && !round_places && !tool_no_args {
                    return Err(LangError::RuntimeError(format!(
                        "Function `{name}` expects {} argument(s), got {}",
                        sig.arity,
                        args.len()
                    )));
                }
                if let Some(caller_name) = &self.caller_name {
                    let missing = sig.capabilities.missing_from(self.caller_caps);
                    if !missing.is_pure() {
                        return Err(LangError::CapabilityViolation {
                            fn_name: caller_name.clone(),
                            missing: missing.to_string(),
                        });
                    }
                }
                let ret_ty = sig.return_type.clone();
                let is_builtin = sig.builtin;
                let param_tys = sig.param_types.clone();
                let mut arg_tys = Vec::with_capacity(args.len());
                for arg in args {
                    arg_tys.push(self.check_expr(arg)?);
                }
                for (param_ty, arg_ty) in param_tys.iter().zip(arg_tys.iter()) {
                    check_declared_compat(param_ty, arg_ty, "call argument")?;
                }
                if !is_builtin {
                    return Ok(ret_ty);
                }
                if stdlib::is_stdlib_function(name) || one_arg_extreme {
                    return stdlib_call_type(name, &arg_tys);
                }
                match name.as_str() {
                    "abs" => Ok(arg_tys[0].clone()),
                    "min" | "max" => {
                        if arg_tys[0].is_secret() || arg_tys[1].is_secret() {
                            return Err(LangError::SecretLeak(format!(
                                "Ordering comparison `{name}` is disallowed on secret values"
                            )));
                        }
                        check_binop_types("<", &arg_tys[0], &arg_tys[1])?;
                        Ok(arg_tys[0].join(&arg_tys[1]))
                    }
                    "json_encode" => {
                        if arg_tys[0].contains_secret() {
                            return Err(LangError::SecretLeak(
                                "Cannot pass secret value to `json_encode`".into(),
                            ));
                        }
                        Ok(StaticType::Str)
                    }
                    "json_decode" | "json_decode_exact" => {
                        if arg_tys[0].contains_secret() {
                            return Err(LangError::SecretLeak(format!(
                                "Cannot pass secret value to `{name}`"
                            )));
                        }
                        Ok(StaticType::Unknown)
                    }
                    "table_insert" | "table_all" | "table_count" => {
                        if arg_tys[0].contains_secret() {
                            return Err(LangError::SecretLeak(format!(
                                "Cannot use secret table name in `{name}`"
                            )));
                        }
                        Ok(ret_ty)
                    }
                    "file_read" | "file_write" | "tool" => {
                        if arg_tys.iter().any(|t| t.contains_secret()) {
                            return Err(LangError::SecretLeak(format!(
                                "Cannot pass secret value to `{name}`"
                            )));
                        }
                        Ok(ret_ty)
                    }
                    "tensor_t158_bench" => {
                        if arg_tys.iter().any(|t| t.contains_secret()) {
                            return Err(LangError::SecretLeak(
                                "Cannot pass secret value to `tensor_t158_bench`".into(),
                            ));
                        }
                        Ok(StaticType::Map)
                    }
                    _ => Ok(ret_ty),
                }
            }
        }
    }

    /// Type of `target.field`: a model field, a map key (unknown type), or on a list the field
    /// of every element (`rows.qty`).
    fn field_type(&self, target: StaticType, field: &str) -> Result<StaticType, LangError> {
        match target {
            StaticType::Model(model_name) => self.lookup_model_field(&model_name, field),
            StaticType::Unknown | StaticType::Map => Ok(StaticType::Unknown),
            StaticType::List(inner) => {
                Ok(StaticType::List(Box::new(self.field_type(*inner, field)?)))
            }
            other => no_such_name(format!("Cannot access field `{field}` on {other:?}")),
        }
    }

    fn lookup_model_field(&self, model_name: &str, field: &str) -> Result<StaticType, LangError> {
        let model = self
            .models
            .get(model_name)
            .ok_or_else(|| LangError::UnknownSymbol(model_name.to_string()))?;
        model
            .fields
            .get(field)
            .map(|f| f.ty.clone())
            .ok_or_else(|| {
                LangError::RuntimeError(format!("Model `{model_name}` has no field `{field}`"))
            })
    }

    fn check_model_init(
        &mut self,
        name: &str,
        fields: &[(String, Expr)],
    ) -> Result<StaticType, LangError> {
        let model = self
            .models
            .get(name)
            .ok_or_else(|| LangError::UnknownSymbol(name.to_string()))?;

        let mut seen = HashSet::new();
        for (fname, fexpr) in fields {
            if !seen.insert(fname.as_str()) {
                return Err(LangError::RuntimeError(format!(
                    "Duplicate field `{fname}` in `{name}` instantiation"
                )));
            }
            let f_sig = model.fields.get(fname).ok_or_else(|| {
                LangError::RuntimeError(format!("Unknown field `{fname}` on model `{name}`"))
            })?;
            let val_ty = self.check_expr(fexpr)?;
            check_declared_compat(&f_sig.ty, &val_ty, "=")?;
        }

        for (fname, fsig) in &model.fields {
            if !fsig.has_default && !seen.contains(fname.as_str()) {
                return Err(LangError::RuntimeError(format!(
                    "Missing required field `{fname}` for model `{name}`"
                )));
            }
        }

        Ok(StaticType::Model(name.to_string()))
    }

    fn check_method_call(
        &self,
        target: &StaticType,
        method: &str,
        arg_tys: &[StaticType],
    ) -> Result<StaticType, LangError> {
        let check_arity = |expected: usize| -> Result<(), LangError> {
            if arg_tys.len() != expected {
                Err(LangError::RuntimeError(format!(
                    "Method `.{method}()` expects {expected} argument(s), got {}",
                    arg_tys.len()
                )))
            } else {
                Ok(())
            }
        };
        match target {
            StaticType::List(_) => match method {
                "len" => {
                    check_arity(0)?;
                    Ok(StaticType::Int)
                }
                "push" => {
                    check_arity(1)?;
                    Ok(StaticType::Unit)
                }
                _ => no_such_name(format!("List has no method `.{method}()`")),
            },
            StaticType::Map => match method {
                "len" => {
                    check_arity(0)?;
                    Ok(StaticType::Int)
                }
                "keys" => {
                    check_arity(0)?;
                    Ok(StaticType::List(Box::new(StaticType::Unknown)))
                }
                "contains" => {
                    check_arity(1)?;
                    if arg_tys[0].contains_secret() {
                        return Err(LangError::SecretLeak(
                            "Cannot check secret key in Map.contains()".into(),
                        ));
                    }
                    Ok(StaticType::Bool)
                }
                _ => no_such_name(format!("Map has no method `.{method}()`")),
            },
            StaticType::Str => match method {
                "len" => {
                    check_arity(0)?;
                    Ok(StaticType::Int)
                }
                "upper" | "lower" | "trim" => {
                    check_arity(0)?;
                    Ok(StaticType::Str)
                }
                "split" => {
                    check_arity(1)?;
                    if arg_tys[0].contains_secret() {
                        return Err(LangError::SecretLeak(
                            "Cannot pass secret separator to Str.split()".into(),
                        ));
                    }
                    Ok(StaticType::List(Box::new(StaticType::Str)))
                }
                "contains" => {
                    check_arity(1)?;
                    if arg_tys[0].contains_secret() {
                        return Err(LangError::SecretLeak(
                            "Cannot check secret substring in Str.contains()".into(),
                        ));
                    }
                    Ok(StaticType::Bool)
                }
                _ => no_such_name(format!("String has no method `.{method}()`")),
            },
            StaticType::Unknown => match method {
                "len" => {
                    check_arity(0)?;
                    Ok(StaticType::Int)
                }
                "push" => {
                    check_arity(1)?;
                    Ok(StaticType::Unit)
                }
                "keys" => {
                    check_arity(0)?;
                    Ok(StaticType::List(Box::new(StaticType::Unknown)))
                }
                "upper" | "lower" | "trim" => {
                    check_arity(0)?;
                    Ok(StaticType::Str)
                }
                "split" => {
                    check_arity(1)?;
                    if arg_tys[0].contains_secret() {
                        return Err(LangError::SecretLeak(
                            "Cannot pass secret argument to `.split()`".into(),
                        ));
                    }
                    Ok(StaticType::List(Box::new(StaticType::Str)))
                }
                "contains" => {
                    check_arity(1)?;
                    if arg_tys[0].contains_secret() {
                        return Err(LangError::SecretLeak(
                            "Cannot pass secret argument to `.contains()`".into(),
                        ));
                    }
                    Ok(StaticType::Bool)
                }
                _ => Ok(StaticType::Unknown),
            },
            other => no_such_name(format!("Type {other:?} has no method `.{method}()`")),
        }
    }
}

/// Compatibility check for a *declared* destination (annotated binding, parameter, return type,
/// or model field): besides the dimensional check, a secret value may only flow into a
/// destination whose declared type is itself secret (or untyped).
fn check_declared_compat(
    expected: &StaticType,
    actual: &StaticType,
    op: &str,
) -> Result<(), LangError> {
    if !matches!(expected, StaticType::Unknown)
        && actual.contains_secret()
        && !expected.contains_secret()
    {
        return Err(LangError::SecretLeak(
            "Cannot store a secret value in a non-secret declared type".into(),
        ));
    }
    check_type_compat(expected, actual, op)
}

fn check_type_compat(
    expected: &StaticType,
    actual: &StaticType,
    op: &str,
) -> Result<(), LangError> {
    if matches!(expected, StaticType::Unknown) || matches!(actual, StaticType::Unknown) {
        return Ok(());
    }
    if let (Some(ld), Some(rd)) = (expected.dim(), actual.dim()) {
        if ld != rd {
            return Err(LangError::DimensionMismatch {
                left: ld,
                right: rd,
                op: op.to_string(),
            });
        }
    }
    Ok(())
}

fn check_binop_types(
    op: &str,
    left: &StaticType,
    right: &StaticType,
) -> Result<StaticType, LangError> {
    if left.is_secret() || right.is_secret() {
        let l = match left {
            StaticType::Secret(inner) => inner.as_ref(),
            other => other,
        };
        let r = match right {
            StaticType::Secret(inner) => inner.as_ref(),
            other => other,
        };
        let inner_res = check_binop_types(op, l, r)?;
        return match op {
            "==" | "!=" => Ok(StaticType::Bool),
            "<" | "<=" | ">" | ">=" => Err(LangError::SecretLeak(format!(
                "Ordering comparison `{op}` is disallowed on secret values"
            ))),
            _ => Ok(StaticType::Secret(Box::new(inner_res))),
        };
    }

    if matches!(left, StaticType::Unknown) || matches!(right, StaticType::Unknown) {
        return match op {
            "==" | "!=" | "<" | "<=" | ">" | ">=" | "and" | "or" => Ok(StaticType::Bool),
            _ => Ok(StaticType::Unknown),
        };
    }

    // Elementwise list arithmetic: `[1, 2] * [3, 4]`.
    if let (StaticType::List(l), StaticType::List(r)) = (left, right) {
        if matches!(op, "-" | "*" | "/" | "%") {
            return Ok(StaticType::List(Box::new(check_binop_types(op, l, r)?)));
        }
    }

    // Sequence repetition: `"-" * 10`, `[0] * n`.
    if op == "*" {
        match (left, right) {
            (StaticType::Str, StaticType::Int) | (StaticType::Int, StaticType::Str) => {
                return Ok(StaticType::Str)
            }
            (list @ StaticType::List(_), StaticType::Int)
            | (StaticType::Int, list @ StaticType::List(_)) => return Ok(list.clone()),
            _ => {}
        }
    }

    match op {
        "+" | "-" => {
            if let (Some(ld), Some(rd)) = (left.dim(), right.dim()) {
                if ld != rd {
                    return Err(LangError::DimensionMismatch {
                        left: ld,
                        right: rd,
                        op: op.to_string(),
                    });
                }
                if ld.is_scalar() {
                    Ok(left.join(right))
                } else {
                    Ok(StaticType::Qty(ld))
                }
            } else {
                Ok(left.join(right))
            }
        }
        "*" => match (left.dim(), right.dim()) {
            (Some(ld), Some(rd)) => {
                let d = ld
                    .checked_mul_dims(rd)
                    .ok_or_else(crate::value::dim_overflow_error)?;
                if d.is_scalar() {
                    Ok(left.join(right))
                } else {
                    Ok(StaticType::Qty(d))
                }
            }
            _ => Ok(StaticType::Unknown),
        },
        "/" => match (left.dim(), right.dim()) {
            (Some(ld), Some(rd)) => {
                let d = ld
                    .checked_div_dims(rd)
                    .ok_or_else(crate::value::dim_overflow_error)?;
                if d.is_scalar() {
                    if matches!(left, StaticType::Int) && matches!(right, StaticType::Int) {
                        Ok(StaticType::Int)
                    } else {
                        Ok(StaticType::Float)
                    }
                } else {
                    Ok(StaticType::Qty(d))
                }
            }
            _ => Ok(StaticType::Unknown),
        },
        "%" => Ok(left.join(right)),
        "==" | "!=" | "<" | "<=" | ">" | ">=" => {
            if let (Some(ld), Some(rd)) = (left.dim(), right.dim()) {
                if ld != rd {
                    return Err(LangError::DimensionMismatch {
                        left: ld,
                        right: rd,
                        op: op.to_string(),
                    });
                }
            }
            Ok(StaticType::Bool)
        }
        "and" | "or" => Ok(StaticType::Bool),
        _ => Ok(StaticType::Unknown),
    }
}

/// Element type seen by `for` loops and comprehensions: list elements, characters of a string,
/// keys of a map.
fn element_type(iter_ty: StaticType) -> StaticType {
    match iter_ty {
        StaticType::List(inner) => *inner,
        StaticType::Str => StaticType::Str,
        // A map's keys are texts, numbers, lists of these or, by Python's rules, objects.
        _ => StaticType::Unknown,
    }
}

/// Static result type of a standard-library function call (and of one-argument `min`/`max`).
fn stdlib_call_type(name: &str, arg_tys: &[StaticType]) -> Result<StaticType, LangError> {
    if name == stdlib::UNPACK_FN {
        // Only the shape is checked; the element types (secret taint included) carry over.
        let first = arg_tys.first().cloned().unwrap_or(StaticType::Unknown);
        if first.is_secret() {
            return Err(LangError::SecretLeak("Cannot unpack a secret value".into()));
        }
        return Ok(first);
    }
    if name == stdlib::CONTRACT_FN {
        // The message shows a secret as `<secret>`, so nothing leaks.
        return Ok(StaticType::Unknown);
    }
    if arg_tys.iter().any(StaticType::contains_secret) {
        return Err(LangError::SecretLeak(format!(
            "Cannot pass a secret value to `{name}`"
        )));
    }
    let first = arg_tys.first().cloned().unwrap_or(StaticType::Unknown);
    Ok(match name {
        "len" | "int" | "gcd" | "lcm" | "floor" | "ceil" => StaticType::Int,
        "round" if arg_tys.len() == 1 => StaticType::Int,
        "round" => match first {
            StaticType::Int | StaticType::Float => first,
            _ => StaticType::Unknown,
        },
        "sqrt" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "atan2" | "exp" | "log"
        | "log2" | "log10" | "hypot" => StaticType::Float,
        "pow" | stdlib::POW_FN => {
            let second = arg_tys.get(1).cloned().unwrap_or(StaticType::Unknown);
            match (&first, &second) {
                (StaticType::Int, StaticType::Int) => StaticType::Int,
                (StaticType::Float, StaticType::Int | StaticType::Float)
                | (StaticType::Int, StaticType::Float) => StaticType::Float,
                _ => StaticType::Unknown,
            }
        }
        "any" | "all" | "even" | "odd" => StaticType::Bool,
        "digits" => StaticType::List(Box::new(StaticType::Int)),
        "csv" => StaticType::List(Box::new(StaticType::Map)),
        "matmul" => StaticType::List(Box::new(StaticType::List(Box::new(StaticType::Unknown)))),
        stdlib::PAIRS_FN => match first {
            StaticType::Map => {
                StaticType::List(Box::new(StaticType::List(Box::new(StaticType::Unknown))))
            }
            other => other,
        },
        "counts" => StaticType::Map,
        "zip" | "enumerate" => {
            StaticType::List(Box::new(StaticType::List(Box::new(StaticType::Unknown))))
        }
        "float" => StaticType::Float,
        "str" | "type" | "fmt" | stdlib::FMT_FN => StaticType::Str,
        "min" | "max" | "sum" => match first {
            StaticType::List(inner) => *inner,
            _ => StaticType::Unknown,
        },
        "sorted" => match first {
            StaticType::List(inner) => StaticType::List(inner),
            StaticType::Str => StaticType::List(Box::new(StaticType::Str)),
            _ => StaticType::List(Box::new(StaticType::Unknown)),
        },
        "reversed" => match first {
            StaticType::List(inner) => StaticType::List(inner),
            StaticType::Str => StaticType::Str,
            _ => StaticType::Unknown,
        },
        _ => first,
    })
}

/// Static type of a standard-library method call; `None` when `method` is not a library method
/// of the target type (the caller then applies the core method rules).
fn stdlib_method_type(
    target: &StaticType,
    method: &str,
    arg_tys: &[StaticType],
) -> Option<Result<StaticType, LangError>> {
    use StaticType as T;
    let list_of = |t: T| T::List(Box::new(t));
    let (arity, ty) = match (target, method) {
        (T::List(_), "join") => (1, T::Str),
        (T::List(_), "contains") => (1, T::Bool),
        (T::List(_), "index" | "binary_search") => (1, T::Int),
        (T::Str, "lines") => (0, list_of(T::Str)),
        (T::List(t), "slice") => (2, T::List(t.clone())),
        (T::List(_), "append") => (1, T::Unit),
        (T::List(t), "pop") => (arg_tys.len().min(1), (**t).clone()),
        (T::List(_), "insert") => (2, T::Unit),
        (T::List(_), stdlib::HEAP_PUSH) => (1, T::Unit),
        (T::List(t), stdlib::HEAP_POP) => (0, (**t).clone()),
        (T::List(_) | T::Map, stdlib::CLEAR) => (0, T::Unit),
        (T::Map, stdlib::MERGE | stdlib::ASSIGN) => (1, T::Unit),
        (T::List(_) | T::Map, "remove") => (1, T::Unit),
        (T::List(_) | T::Str, "count") => (1, T::Int),
        (T::List(_), "sort" | "reverse") => (0, T::Unit),
        (T::Str, "chars") => (0, list_of(T::Str)),
        (T::Str, "split") if arg_tys.is_empty() => (0, list_of(T::Str)),
        (T::Str, "replace") => (2, T::Str),
        (T::Str, "starts_with" | "startswith" | "ends_with" | "endswith") => (1, T::Bool),
        (T::Str, "find") => (1, T::Int),
        (T::Str, "join") => (1, T::Str),
        (T::Str, "slice") => (2, T::Str),
        (T::Str, "repeat") => (1, T::Str),
        (T::Map, "values") => (0, list_of(T::Unknown)),
        (T::Map, "items") => (0, list_of(list_of(T::Unknown))),
        (T::Map, "get") => (2, T::Unknown),
        (T::Unknown, m) => match m {
            "join" | "replace" | "repeat" => (if m == "replace" { 2 } else { 1 }, T::Str),
            "index" | "find" | "binary_search" => (1, T::Int),
            "lines" => (0, list_of(T::Str)),
            "slice" => (2, T::Unknown),
            "append" => (1, T::Unit),
            "pop" => (arg_tys.len().min(1), T::Unknown),
            "insert" => (2, T::Unit),
            "remove" => (1, T::Unit),
            "count" => (1, T::Int),
            "sort" | "reverse" => (0, T::Unit),
            "chars" => (0, list_of(T::Str)),
            "split" if arg_tys.is_empty() => (0, list_of(T::Str)),
            "starts_with" | "startswith" | "ends_with" | "endswith" => (1, T::Bool),
            "values" => (0, list_of(T::Unknown)),
            "items" => (0, list_of(list_of(T::Unknown))),
            "get" => (2, T::Unknown),
            _ => return None,
        },
        _ => return None,
    };
    if arg_tys.len() != arity {
        return Some(Err(LangError::RuntimeError(format!(
            "Method `.{method}()` expects {arity} argument(s), got {}",
            arg_tys.len()
        ))));
    }
    // Structural list operations may move secret elements around; anything that compares,
    // renders or searches element values would reveal them. Only `append` may take a secret
    // argument (a secret slice bound or search key would leak through the result).
    let structural = matches!(method, "append" | "pop" | "reverse" | "slice" | "insert");
    let secret_target = target.contains_secret() && !structural;
    let secret_arg = method != "append" && arg_tys.iter().any(T::contains_secret);
    if secret_target || secret_arg {
        return Some(Err(LangError::SecretLeak(format!(
            "Cannot call `.{method}()` with or on a secret value"
        ))));
    }
    Some(Ok(ty))
}

/// Maps positional model arguments `Item("pen", 3)` onto the declared field order; fields
/// left out keep their defaults.
pub(crate) fn positional_fields(
    model: &str,
    order: &[String],
    args: &[Expr],
) -> Result<Vec<(String, Expr)>, LangError> {
    check_positional_count(model, order.len(), args.len())?;
    Ok(order.iter().cloned().zip(args.iter().cloned()).collect())
}

/// A model takes at most as many positional values as it has fields.
pub(crate) fn check_positional_count(
    model: &str,
    fields: usize,
    given: usize,
) -> Result<(), LangError> {
    if given > fields {
        return Err(LangError::RuntimeError(format!(
            "Model `{model}` has {fields} field(s), got {given} positional value(s)"
        )));
    }
    Ok(())
}
