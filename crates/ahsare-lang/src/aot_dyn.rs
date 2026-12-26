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
/// The inline operations the emitter uses where it knows how a value is held.
const FAST_C: &str = include_str!("aot_fast.c");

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
    ("sin", &[1]),
    ("cos", &[1]),
    ("tan", &[1]),
    ("asin", &[1]),
    ("acos", &[1]),
    ("atan", &[1]),
    ("atan2", &[2]),
    ("exp", &[1]),
    ("log", &[1, 2]),
    ("log2", &[1]),
    ("log10", &[1]),
    ("hypot", &[2]),
    ("pow", &[2, 3]),
    (stdlib::POW_FN, &[2]),
    ("fmt", &[2]),
    (stdlib::BY_FN, &[1]),
    (stdlib::MAXBY_FN, &[1]),
    (stdlib::MINBY_FN, &[1]),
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
    (crate::par::PAR_INTS, &[2]),
    (crate::par::PAR_FORK_TRY, &[1]),
    (crate::par::PAR_FORK, &[2]),
    ("file_read", &[1]),
    ("file_write", &[2]),
    (stdlib::UNPACK_FN, &[2]),
    (stdlib::PAIRS_FN, &[1]),
    (stdlib::CONTRACT_FN, &[4]),
    (stdlib::FUEL_FN, &[0]),
    (stdlib::INT_LIST_FN, &[1]),
    (stdlib::FLAT_FN, &[1]),
    (crate::pyrt::ORDER_FN, &[0]),
    (crate::pyrt::STR_FN, &[1]),
    (crate::pyrt::FMT_FN, &[2]),
    (crate::pyrt::PCT_FN, &[2]),
    (crate::pyrt::REPR_FN, &[1]),
    (crate::pyrt::OUT_FN, &[1]),
    (crate::pyrt::ERR_FN, &[1]),
    (crate::pyrt::ORD_FN, &[1]),
    (crate::pyrt::CHR_FN, &[1]),
    (crate::pysys::LIB_FN, &[2]),
    (crate::pyrt::RANDOM_FN, &[0]),
    (crate::pyrt::BELOW_FN, &[1]),
    (crate::pyrt::APPEND_FN, &[2]),
    (crate::pyrt::EXIT_FN, &[1]),
    (crate::pyrt::NOW_FN, &[0]),
    (crate::pyrt::ARGV_FN, &[0]),
    (crate::pyrt::STDIN_FN, &[1]),
    (crate::pyrt::BOR_FN, &[2]),
    (crate::pyrt::FILL_FN, &[2]),
    (crate::pyrt::SETSLICE_FN, &[4]),
    (crate::pyrt::SETSTEP_FN, &[5]),
    (crate::pyrt::IS_FN, &[2]),
    (crate::pyrt::BAND_FN, &[2]),
    (crate::pyrt::MOD_FN, &[2]),
    (crate::pyrt::FDIV_FN, &[2]),
    (crate::pyrt::KEY2_FN, &[2]),
    (crate::pyrt::KEY3_FN, &[3]),
    (crate::pyrt::STRIP_FN, &[2]),
    (crate::pyrt::LSTRIP_FN, &[2]),
    (crate::pyrt::RSTRIP_FN, &[2]),
    (crate::pyrt::BISECTL_FN, &[2]),
    (crate::pyrt::BISECTR_FN, &[2]),
    (crate::pyrt::DIVMOD_FN, &[2]),
    (crate::pyrt::PARTITION_FN, &[2]),
    (crate::pyrt::RPARTITION_FN, &[2]),
    (crate::pyrt::REPLACEN_FN, &[4]),
    (crate::pyrt::SPLITN_FN, &[3]),
    (crate::pyrt::RSPLITN_FN, &[3]),
    (crate::pyrt::FINDFROM_FN, &[4]),
    (crate::pyrt::COUNTFROM_FN, &[4]),
    (crate::pyrt::FLOORDIV_FN, &[2]),
    (crate::pyrt::TITLE_FN, &[1]),
    (crate::pyrt::SWAPCASE_FN, &[1]),
    (crate::pyrt::CAPITALIZE_FN, &[1]),
    (crate::pyrt::ISTITLE_FN, &[1]),
    (crate::pyrt::ZFILL_FN, &[2]),
    (crate::pyrt::CENTER_FN, &[3]),
    (crate::pyrt::LJUST_FN, &[3]),
    (crate::pyrt::RJUST_FN, &[3]),
    (crate::pyrt::GENB_FN, &[0]),
    (crate::pyrt::SETGENB_FN, &[1]),
    (crate::pyrt::BXOR_FN, &[2]),
    (crate::pyrt::SHL_FN, &[2]),
    (crate::pyrt::SHR_FN, &[2]),
    (crate::pyrt::IXOR_FN, &[2]),
    (crate::pyrt::IAND_FN, &[2]),
    (crate::pyrt::FIRSTKEY_FN, &[1]),
    (crate::pyrt::SET_FN, &[1]),
    (crate::pyrt::TUPLE_FN, &[1]),
    (crate::pyrt::DICTOF_FN, &[1]),
    (crate::pyrt::ZIPDICT_FN, &[2]),
    (crate::pyrt::WHAT_FN, &[1]),
    (crate::pyrt::CATCHQ_FN, &[3]),
    (crate::pyrt::MARK_FN, &[2]),
    (stdlib::TALLY_FN, &[1]),
    (crate::pyrt::JSON_FN, &[1]),
    (crate::pyrt::RX_FIND, &[4]),
    (crate::pyrt::RX_FINDALL, &[3]),
    (crate::pyrt::RX_FINDITER, &[4]),
    (crate::pyrt::RX_SUB, &[5]),
    (crate::pyrt::RX_SUBN, &[5]),
    (crate::pyrt::RX_SPLIT, &[4]),
    (crate::pyrt::RX_COMPILE, &[2]),
    (crate::pyrt::RX_ESCAPE, &[1]),
    (crate::pyrt::RX_METHOD, &[3]),
    (crate::pyrt::RX_GROUP, &[2]),
];

/// The operations of Python's library (`__py_lib`, pysys.rs) that built programs have.
const BUILT_LIB_OPS: &[&str] = &[
    "order",
    "json",
    "keep",
    "kept",
    "kept_or",
    "holds_record",
    "asdict",
    "int",
    "inf",
    "nan",
    "csv_parse",
    "csv_line",
    "isabs",
    "fmt",
    "percent",
    "utf8len",
    "b64encode",
    "b64url",
    "b64text",
    "b64urltext",
    "quote",
    "unquote",
    "strftime",
    "strptime",
    "moment",
    "moment_text",
    "days",
    "isocalendar",
    "local_offset",
    "rnd_seed",
    "rnd_random",
    "rnd_bits",
    "rnd_below",
    "rnd_gauss",
    "rnd_shuffle",
    "rnd_sample",
    "digest",
    "digest_text",
    "copy",
    "deepcopy",
    "perm",
    "comb",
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
    /// The program runs by Python's rules: a whole number that can grow past 64 bits is an
    /// `AV` (an Int or a Big), never a plain `int64_t` (docs/DESIGN_V182.md).
    py: bool,
    /// How often each name's reach grew between two passes (see [`Reps::bits`]).
    bit_growth: HashMap<String, u8>,
    /// The name the statement being emitted assigns, while its value `x + e` is emitted.
    acc_name: Option<String>,
    /// How far the variable of the range a parallel site walks reaches.
    par_range_bits: u8,
    /// While the fast form of a statement is emitted (see [`Emitter::try_fast`]).
    fast: Option<Fast>,
    /// The bound `e` of the last `name < e` (or `<=`) emitted: how far `e` reaches.
    last_bound: Option<u8>,
    /// Running sums at the top of the body of `while name < e`, before anything else gives
    /// the name a value, by the statement's address: the name and how far `e` reaches.
    bounded: HashMap<usize, (String, u8)>,
    /// The bound of the running sum being emitted (see `bounded`).
    acc_upper: Option<u8>,
    /// The comprehension about to be emitted is `__py_dict`'s pairs: each goes straight
    /// into a map (docs/DESIGN_V107.md). Taken by the comprehension, so none inside it sees it.
    comp_into_map: bool,
    /// The comprehension about to be emitted is `__by`'s (or `__maxby`'s, `__minby`'s)
    /// pairs: each goes into one flat list as its key and then its element, `Some(0)`, or
    /// with a key written as a tuple of `w` items as those items and then the element,
    /// `Some(w)` (docs/DESIGN_V190.md). Taken by the comprehension, as `comp_into_map` is.
    comp_into_flat: Option<usize>,
    /// The comprehension being emitted is `all(..)` (`Some(true)`) or `any(..)` of a
    /// generator: it stops at the first element that settles the answer, which is the
    /// value it gives (docs/DESIGN_V196.md).
    comp_settle: Option<bool>,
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
    /// Script-level names that stay `AV`s whatever they are given (see `collect_globals`).
    untyped_globals: HashSet<String>,
    /// Script lists that only ever hold `True` and `False`, held as bytes `pk_<name>` with
    /// their length `pk_<name>_n` (`packed_bool_names`, docs/DESIGN_V199.md).
    packed: HashSet<String>,
    /// Functions whose call cannot change a variable of the caller ([`quiet_functions`]).
    quiet_fns: HashSet<String>,
    /// Functions that can run while a `try` handler is waiting ([`functions_under_try`]).
    tried_fns: HashSet<String>,
    /// The owned C slots registered on the runtime's root stack.
    rooted_slots: HashSet<String>,
    /// Field caches made so far in this pass (`AhsFieldCache fcN`).
    field_caches: usize,
    /// The C function being emitted contains a `try` (a `setjmp`). A variable changed in the
    /// `try` body and read after the error is caught must then live in memory, not in a
    /// register `longjmp` puts back: every owned slot is registered (its address is known
    /// to the runtime) and every scalar variable is `volatile`.
    fn_has_try: bool,
    /// What each function does to its arguments (`effects.rs`).
    effects: HashMap<String, std::sync::Arc<crate::effects::FnEffects>>,
    /// Lent parameters of the function being emitted that its body also gives a new value:
    /// name -> (pointer variable, the parameter it starts as, the function's own slot).
    lent_rebinds: HashMap<String, (String, String, String)>,
    /// The representations this pass emits with.
    reps: Reps,
    /// What this pass found assigned to each name; the next pass emits with it.
    found: Reps,
    /// C variable -> the name it holds, for every variable with a table entry.
    var_keys: HashMap<String, VarKey>,
    /// Declarations met so far in this pass.
    decl_seq: usize,
    /// The function being emitted.
    cur_fn: Option<String>,
    /// Nothing in the statement being emitted can change a variable before the statement's
    /// own store: no call of a program function and no method that changes its target. Reads
    /// of `AV` variables then need no reference of their own.
    calm: bool,
    /// For each function `par::aot_rewrite` made, the script names it reads besides its
    /// parameters.
    par_reads: HashMap<String, Vec<String>>,
    /// The `__par_loop_N` whose element is a value of the pairs the loop walks.
    par_values: HashMap<String, crate::par::ValuesFrom>,
    /// The `__par_loop_N` of a loop over the places of a sequence (Python's `enumerate`), and
    /// the name holding the sequence (docs/DESIGN_V150.md).
    par_over: HashMap<String, String>,
    /// The `__par_loop_N` whose body changes values in place (docs/DESIGN_V157.md).
    par_in_place: std::collections::HashSet<String>,
    /// The `__par_loop_N` whose functions take the element's place after the element
    /// (docs/DESIGN_V166.md).
    par_indexed: std::collections::HashSet<String>,
    /// For each loop function `par::aot_rewrite` made, the call it stands for.
    par_calls: HashMap<String, Expr>,
    /// The C of this pass's parallel comprehensions: a context type and a function each.
    par_fns: String,
    /// Parallel comprehensions emitted so far in this pass.
    par_sites: usize,
    /// The flags of the places of two calls side by side declared in this pass.
    fork_flags: std::collections::HashSet<String>,
    /// Loops whose calls are worked out ahead, innermost last.
    par_loops: Vec<ParLoop>,
}

/// A loop whose calls of `name` are worked out ahead, in parts kept in `pre`.
struct ParLoop {
    name: String,
    /// The part worked out ahead (an `AV` list) and where it starts.
    pre: String,
    base: String,
    /// The loop's counter and start: the pass is `k - s`.
    k: String,
    s: String,
    /// For a loop over a list: the elements the part was worked out from. A value worked
    /// out ahead is taken only while the loop's element is still the one it came from.
    snap: Option<String>,
    /// The elements are whole pairs (compared part by part).
    pairs: bool,
    /// Records may be elements: the body changes nothing in place, so a record is the same
    /// element while it is the same record (docs/DESIGN_V157.md).
    deep: bool,
}

/// A comprehension whose element work `par::aot_rewrite` moved into functions of its own.
struct ParSite<'e> {
    item: &'e str,
    cond: Option<&'e str>,
    /// The values the functions get after the element.
    caps: &'e [Expr],
    /// Script names the functions read that are held as `AV`s: each must hold a number, a
    /// boolean or a text when the comprehension starts.
    dyn_reads: Vec<String>,
    /// Whether threads may also read records of plain values: nothing runs between the work
    /// ahead and its use that could change one in place (docs/DESIGN_V157.md).
    deep: bool,
    /// The functions take the element's place after the element (docs/DESIGN_V166.md).
    indexed: bool,
    /// Threads may read lists and records of plain values to any depth (two calls side by
    /// side, which read a whole tree: docs/DESIGN_V191.md).
    whole: bool,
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

/// How a value is held in the generated C. Every Ahsare value can be an `AV` (`Dyn`); a
/// variable, parameter, result or temporary that only ever holds an Int, a Float or a Bool is
/// a plain `int64_t`, `double` or `bool` instead, and its operations are emitted inline.
///
/// `Bottom` exists only while the representations are being worked out: "nothing assigned
/// yet". The analysis starts with every name at `Bottom` and raises names until nothing
/// changes (see [`emit_dynamic_c99`]), so a recursive function whose arguments are Ints at
/// every call keeps Int parameters.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum Rep {
    Bottom,
    Int,
    Float,
    Bool,
    Dyn,
}

impl Rep {
    fn join(self, other: Rep) -> Rep {
        match (self, other) {
            (Rep::Bottom, x) | (x, Rep::Bottom) => x,
            (x, y) if x == y => x,
            _ => Rep::Dyn,
        }
    }

    fn c_type(self) -> &'static str {
        match self {
            Rep::Int => "int64_t",
            Rep::Float => "double",
            Rep::Bool => "bool",
            Rep::Bottom | Rep::Dyn => "AV",
        }
    }

    fn zero(self) -> &'static str {
        match self {
            Rep::Int => "0",
            Rep::Float => "0.0",
            Rep::Bool => "false",
            Rep::Bottom | Rep::Dyn => "ahs_unit()",
        }
    }

    fn is_scalar(self) -> bool {
        matches!(self, Rep::Int | Rep::Float | Rep::Bool)
    }
}

/// A value the emitter has produced: a C expression that stays valid until the current
/// temporary block closes, and how it is held.
#[derive(Clone, Debug)]
struct TV {
    c: String,
    rep: Rep,
    /// A `Dyn` value read straight from a variable, without a reference of its own. Whoever
    /// keeps it past a change of that variable must take a reference first ([`Emitter::own`]).
    borrowed: bool,
    /// For an Int of a Python program: its size is below 2^bits (64: nothing known). Only a
    /// sum, difference or product known to stay below 2^63 is a plain `int64_t`; the rest
    /// may grow past 64 bits and is an `AV` (docs/DESIGN_V182.md).
    bits: u8,
    /// The value of the name the statement assigns, read as an operand of `x + e` or
    /// `x - e` (or `x += e`): a sum that grows by `e` at each pass.
    acc: bool,
    /// With `acc`: how far the values given to the name by other statements reach.
    acc_base: u8,
    /// A running sum's result (see [`Reps::bits`]): kept apart from the name's other values.
    acc_res: bool,
    /// With `acc`: the sum is the body of `while name < e` and `e` is below 2^bits.
    acc_upper: Option<u8>,
    /// An Int known to be 0 or more.
    nonneg: bool,
    /// An `AV` that is always a whole number (an Int, or a Big past 64 bits).
    wide: bool,
}

impl TV {
    fn new(c: impl Into<String>, rep: Rep) -> TV {
        TV {
            c: c.into(),
            rep,
            borrowed: false,
            bits: 64,
            acc: false,
            acc_base: 64,
            acc_res: false,
            acc_upper: None,
            nonneg: false,
            wide: false,
        }
    }

    /// A whole number: a plain Int, or an `AV` that is always one.
    fn whole(&self) -> bool {
        self.rep == Rep::Int || self.wide
    }

    fn nonneg(mut self, yes: bool) -> TV {
        self.nonneg = yes;
        self
    }

    fn with_bits(mut self, bits: u8) -> TV {
        self.bits = bits.min(64);
        self
    }

    fn dynamic(c: impl Into<String>) -> TV {
        TV::new(c, Rep::Dyn)
    }

    /// The value as an `AV` expression. Boxing a scalar allocates nothing.
    fn av(&self) -> String {
        match self.rep {
            Rep::Int => format!("ahs_int({})", self.c),
            Rep::Float => format!("ahs_float({})", self.c),
            Rep::Bool => format!("ahs_bool({})", self.c),
            Rep::Bottom | Rep::Dyn => self.c.clone(),
        }
    }
}

/// What the name behind a C variable is, for the representation tables.
#[derive(Clone, Debug)]
enum VarKey {
    /// The n-th declaration the emitter meets (the order does not depend on the tables).
    Local(usize),
    /// A script-level name.
    Global(String),
}

/// The representation of every variable, parameter and function result.
#[derive(Clone, Debug, Default, PartialEq)]
struct Reps {
    /// Set once nothing is left at `Bottom`: a name without an entry is then an `AV`.
    settled: bool,
    /// Every name is an `AV`, whatever the tables say (the analysis was given up).
    all_dyn: bool,
    locals: Vec<Rep>,
    globals: HashMap<String, Rep>,
    params: HashMap<String, Vec<Rep>>,
    results: HashMap<String, Rep>,
    /// Python programs: how far each plain Int name reaches (see [`TV::bits`]), by
    /// [`bits_key`]. A name with no entry has had nothing given to it yet.
    bits: HashMap<String, u8>,
    /// Python programs: names held as `AV`s that are only ever given whole numbers, by
    /// [`bits_key_local`] or [`bits_key_global`]: while each is an Int, a statement of plain
    /// arithmetic on them runs on `int64_t`s (docs/DESIGN_V183.md).
    wide: std::collections::BTreeSet<String>,
    /// Names given anything else.
    not_wide: std::collections::BTreeSet<String>,
    /// Python programs: plain Int names (and parameters) given a value that may be below 0.
    neg: std::collections::BTreeSet<String>,
}

/// The fast form of a statement on whole-number names held as `AV`s
/// (docs/DESIGN_V183.md): those names are read as `int64_t`s, and an operation that leaves
/// 64 bits jumps to `label`, where the statement runs as written.
struct Fast {
    names: HashSet<String>,
    label: String,
    jumps: bool,
    ok: bool,
}

/// Whether `e` is plain arithmetic: whole-number literals, names, `+ - * // %`, comparisons
/// and `-`. Nothing in it has an effect, so it can be started again from the top.
fn fast_expr(e: &Expr) -> bool {
    match e {
        Expr::IntLit(..) | Expr::Var(..) => true,
        Expr::Unary { op: UnaryOp::Neg, expr, .. } => fast_expr(expr),
        Expr::Binary { op, left, right, .. } => {
            matches!(
                op,
                BinOp::Add
                    | BinOp::Sub
                    | BinOp::Mul
                    | BinOp::Div
                    | BinOp::Rem
                    | BinOp::Eq
                    | BinOp::Ne
                    | BinOp::Lt
                    | BinOp::Le
                    | BinOp::Gt
                    | BinOp::Ge
            ) && fast_expr(left)
                && fast_expr(right)
        }
        // `a + b` beside a class that takes `+` (docs/DESIGN_V205.md).
        Expr::Call { name, args, .. } => {
            number_operator(name).is_some() && args.len() == 2 && args.iter().all(fast_expr)
        }
        _ => false,
    }
}

fn fast_names<'e>(e: &'e Expr, out: &mut Vec<&'e str>) {
    match e {
        Expr::Var(n, _) => out.push(n),
        Expr::Unary { expr, .. } => fast_names(expr, out),
        Expr::Binary { left, right, .. } => {
            fast_names(left, out);
            fast_names(right, out);
        }
        Expr::Call { args, .. } => args.iter().for_each(|a| fast_names(a, out)),
        _ => {}
    }
}

/// The bits a whole number needs: `|n| < 2^bits`.
fn int_bits(n: i64) -> u8 {
    (64 - n.unsigned_abs().leading_zeros()) as u8
}

/// Steps a running sum takes: at most 2^29 (a loop stops after 10,000,000 passes), so a
/// sum that grows by below 2^b at each step stays below 2^(b + 30) from a small start
/// (docs/DESIGN_V182.md, DESIGN_V186.md). A program past it stops with `Integer overflow`
/// where Python would go on: no result is ever wrong.
const LOOP_STEP_BITS: u8 = 30;

/// How far the variable of `for k in range(a, b)` reaches: between the bounds, and no
/// further from `a` than the steps a loop takes.
fn range_var_bits(a: &TV, b: &TV) -> u8 {
    let ab = if a.rep == Rep::Int { a.bits } else { 64 };
    let bb = if b.rep == Rep::Int { b.bits } else { 64 };
    ab.max(bb).min(ab.max(LOOP_STEP_BITS) + 1).min(63)
}

/// The key of a name in [`Reps::bits`].
fn bits_key_local(seq: usize) -> String {
    format!("l{seq}")
}
fn bits_key_global(name: &str) -> String {
    format!("g{name}")
}
fn bits_key_param(name: &str, i: usize) -> String {
    format!("p{name}\u{0}{i}")
}
fn bits_key_result(name: &str) -> String {
    format!("r{name}")
}

impl Reps {
    /// How far a name reaches: its values, and the running sums kept on it (`key~`).
    fn bits_of(&self, key: &str) -> u8 {
        if self.all_dyn {
            return 64;
        }
        let acc = self.bits.get(&format!("{key}~")).copied().unwrap_or(0);
        self.bits.get(key).copied().unwrap_or(0).max(acc)
    }

    /// How far the values given to a name other than its running sums reach.
    fn base_of(&self, key: &str) -> u8 {
        if self.all_dyn {
            return 64;
        }
        self.bits.get(key).copied().unwrap_or(0)
    }

    fn raise_bits(&mut self, key: String, bits: u8) {
        let slot = self.bits.entry(key).or_insert(0);
        *slot = (*slot).max(bits.min(64));
    }

    fn missing(&self) -> Rep {
        if self.settled {
            Rep::Dyn
        } else {
            Rep::Bottom
        }
    }

    fn local(&self, seq: usize) -> Rep {
        if self.all_dyn {
            return Rep::Dyn;
        }
        self.locals.get(seq).copied().unwrap_or(self.missing())
    }

    fn global(&self, name: &str) -> Rep {
        if self.all_dyn {
            return Rep::Dyn;
        }
        self.globals.get(name).copied().unwrap_or(self.missing())
    }

    fn param(&self, name: &str, i: usize) -> Rep {
        if self.all_dyn {
            return Rep::Dyn;
        }
        self.params
            .get(name)
            .and_then(|p| p.get(i))
            .copied()
            .unwrap_or(self.missing())
    }

    fn result(&self, name: &str) -> Rep {
        if self.all_dyn {
            return Rep::Dyn;
        }
        self.results.get(name).copied().unwrap_or(self.missing())
    }

    fn raise_local(&mut self, seq: usize, rep: Rep) {
        if self.locals.len() <= seq {
            self.locals.resize(seq + 1, Rep::Bottom);
        }
        self.locals[seq] = self.locals[seq].join(rep);
    }

    fn raise_global(&mut self, name: &str, rep: Rep) {
        let slot = self.globals.entry(name.to_string()).or_insert(Rep::Bottom);
        *slot = slot.join(rep);
    }

    fn raise_param(&mut self, name: &str, i: usize, rep: Rep) {
        let slot = self.params.entry(name.to_string()).or_default();
        if slot.len() <= i {
            slot.resize(i + 1, Rep::Bottom);
        }
        slot[i] = slot[i].join(rep);
    }

    fn raise_result(&mut self, name: &str, rep: Rep) {
        let slot = self.results.entry(name.to_string()).or_insert(Rep::Bottom);
        *slot = slot.join(rep);
    }

    /// The pointwise join with `other`.
    fn join(&mut self, other: &Reps) {
        for (i, r) in other.locals.iter().enumerate() {
            self.raise_local(i, *r);
        }
        for (n, r) in &other.globals {
            self.raise_global(n, *r);
        }
        for (n, ps) in &other.params {
            for (i, r) in ps.iter().enumerate() {
                self.raise_param(n, i, *r);
            }
        }
        for (n, r) in &other.results {
            self.raise_result(n, *r);
        }
        for (k, b) in &other.bits {
            self.raise_bits(k.clone(), *b);
        }
        self.wide.extend(other.wide.iter().cloned());
        self.not_wide.extend(other.not_wide.iter().cloned());
        self.neg.extend(other.neg.iter().cloned());
    }

    /// Names nothing was ever assigned to (code that cannot run) are held as `AV`s.
    fn settle(&mut self) {
        let up = |r: &mut Rep| {
            if *r == Rep::Bottom {
                *r = Rep::Dyn;
            }
        };
        self.locals.iter_mut().for_each(up);
        self.globals.values_mut().for_each(up);
        self.params.values_mut().flatten().for_each(up);
        self.results.values_mut().for_each(up);
    }
}

/// Passes of the representation analysis before it is given up (see [`emit_dynamic_c99`]).
/// Programs settle in a handful; each pass raises at least one name, so the count is finite
/// either way, and this bound keeps the compile time of a pathological program flat.
const MAX_REP_PASSES: usize = 48;

/// Emits a complete C99 translation unit for `program` (already checked).
pub(crate) fn emit_dynamic_c99(program: &Program, filename: &str) -> Result<String, LangError> {
    let crate::par::AotRewrite {
        program: rewritten,
        reads: par_reads,
        calls: par_calls,
        values: par_values,
        over: par_over,
        in_place: par_in_place,
        indexed: par_indexed,
    } = crate::par::aot_rewrite(program);
    let program = &rewritten;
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
        py: crate::effects::reads_as_python(program),
        bit_growth: HashMap::new(),
        acc_name: None,
        par_range_bits: 64,
        fast: None,
        last_bound: None,
        bounded: HashMap::new(),
        acc_upper: None,
        comp_into_map: false,
        comp_into_flat: None,
        comp_settle: None,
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
        untyped_globals: HashSet::new(),
        quiet_fns: HashSet::new(),
        tried_fns: HashSet::new(),
        rooted_slots: HashSet::new(),
        field_caches: 0,
        fn_has_try: false,
        effects: crate::effects::analyze(program),
        lent_rebinds: HashMap::new(),
        reps: Reps::default(),
        found: Reps::default(),
        var_keys: HashMap::new(),
        decl_seq: 0,
        cur_fn: None,
        calm: false,
        par_reads,
        par_values,
        par_over,
        par_in_place,
        par_indexed,
        par_calls,
        par_fns: String::new(),
        par_sites: 0,
        fork_flags: std::collections::HashSet::new(),
        par_loops: Vec::new(),
        packed: HashSet::new(),
    };
    em.validate_program()?;
    em.collect_globals();
    em.packed = packed_bool_names(program);
    em.quiet_fns = quiet_functions(program, &em.globals, &em.models, &em.effects);
    em.tried_fns = functions_under_try(program, &em.models);

    // Work out the representations: emit with the current tables, collect what each name was
    // given, raise the tables, and repeat until a pass changes nothing. Names only move up
    // (`Bottom` -> one scalar -> `Dyn`), so this ends. Then names still at `Bottom` (code
    // that cannot run) become `Dyn` and the passes repeat once more to the same end. The last
    // pass is the program.
    let mut passes = 0;
    let (fn_protos, fn_defs, main_body) = loop {
        let parts = em.emit_pass()?;
        passes += 1;
        let mut next = em.reps.clone();
        next.join(&em.found);
        // A name whose reach keeps growing from pass to pass grows at each step of a loop
        // (`x = 3 * x + 1`): it may go past 64 bits.
        for (k, b) in next.bits.iter_mut() {
            if let Some(old) = em.reps.bits.get(k) {
                if *b > *old && *b < 64 {
                    let n = em.bit_growth.entry(k.clone()).or_insert(0);
                    *n += 1;
                    if *n >= 3 {
                        *b = 64;
                    }
                }
            }
        }
        if next == em.reps {
            if em.reps.settled {
                break parts;
            }
            next.settled = true;
            next.settle();
        }
        em.reps = next;
        if passes == MAX_REP_PASSES {
            // A program this tangled is compiled with every name as an `AV`: always right,
            // only slower. One more pass emits it.
            em.reps = Reps {
                all_dyn: true,
                settled: true,
                ..Reps::default()
            };
            break em.emit_pass()?;
        }
    };
    if std::env::var_os("AHSARE_NATIVE_PASSES").is_some() {
        eprintln!("native: {passes} passes");
    }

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

    let mut out = String::new();
    out.push_str("/* Generated by the Ahsare C99 AOT compiler (dynamic runtime) */\n");
    // Each Float operation is one IEEE operation, as in the interpreter: no fused multiply-add.
    out.push_str("#pragma STDC FP_CONTRACT OFF\n");
    // A function that always calls itself is a program the call-depth limit stops, not a
    // mistake of the generated code.
    out.push_str(
        "#if defined(__clang__)\n#pragma clang diagnostic ignored \"-Winfinite-recursion\"\n#endif\n",
    );
    out.push_str(&crate::limits::c_defines());
    // No trailing newline: a Windows checkout may store the runtime with CRLF line endings.
    let marker =
        "/* AHSARE_CASE_TABLES: the emitter inserts the Unicode case tables (case_map.rs) here. */";
    out.push_str(&RUNTIME_C.replacen(marker, &crate::case_map::c_tables(), 1));
    out.push_str(FAST_C);
    out.push_str(
        "\n/* ---------------------------------------------------------------- program */\n",
    );
    out.push_str(&model_tables);
    let mut global_names: Vec<(&String, &String)> =
        em.globals.iter().map(|(name, c)| (c, name)).collect();
    global_names.sort();
    for (g, name) in global_names {
        if em.packed.contains(name) {
            let n = c_safe(name);
            let _ = writeln!(out, "static uint8_t *pk_{n};\nstatic size_t pk_{n}_n;");
            continue;
        }
        // As `var_rep` holds it: a declared global of a program whose initialisers run
        // program code stays an `AV` whatever was inferred for it.
        let rep = if em.untyped_globals.contains(name) {
            Rep::Dyn
        } else {
            em.reps.global(name)
        };
        let _ = writeln!(out, "static {} {g};", rep.c_type());
    }
    let mut flags: Vec<&String> = em.script_flags.values().collect();
    flags.sort();
    for f in flags {
        let _ = writeln!(out, "static bool {f};");
    }
    for (id, _) in &em.literals {
        let _ = writeln!(out, "static AV {id};");
    }
    for k in 0..em.field_caches {
        let _ = writeln!(out, "static AHS_FC AhsFieldCache fc{k};");
    }
    out.push_str(&fn_protos);
    out.push('\n');
    out.push_str(&em.par_fns);
    out.push_str(&fn_defs);
    out.push_str("static int ahs_program(void) {\n    ahs_start();\n");
    if em.rooting {
        // A script-level name changed in a `try` body is read from memory after the error
        // is caught: its address is made known, so no value of it is kept across `setjmp`.
        let mut names: Vec<&String> = em
            .globals
            .iter()
            .filter(|(name, _)| !em.packed.contains(*name))
            .map(|(_, c)| c)
            .collect();
        names.sort();
        for g in names {
            let _ = writeln!(out, "    ahs_q_keep(&{g});");
        }
    }
    for (id, text) in &em.literals {
        let _ = writeln!(
            out,
            "    {id} = ahs_str_lit(\"{}\", {});",
            escape_c(text),
            text.len()
        );
    }
    out.push_str(&main_body);
    // The script's names keep their values to the end: the process is about to end, and
    // taking a large map or list apart value by value would only cost time (a leak checker
    // still finds every value through them).
    out.push_str("    fflush(stdout);\n    return 0;\n}\n");
    out.push_str(crate::native_run::PARENT_WATCH_C);
    out.push_str(
        "int main(int argc, char **argv) {\n    ahs_argc = argc;\n    ahs_argv = argv;\n    ahs_watch_parent();\n    return ahs_run_on_big_stack(ahs_program);\n}\n",
    );
    Ok(out)
}

/// Whether `s` may give `name` a value: an assignment to it anywhere inside, or a loop
/// over it.
fn stmt_may_set(s: &Stmt, name: &str) -> bool {
    match s {
        Stmt::Let { name: n, .. }
        | Stmt::Assign { name: n, .. }
        | Stmt::CompoundAssign { name: n, .. } => n == name,
        Stmt::For { var, body, .. } => var == name || body.iter().any(|b| stmt_may_set(b, name)),
        Stmt::If {
            then_body,
            else_body,
            ..
        } => then_body.iter().chain(else_body).any(|b| stmt_may_set(b, name)),
        Stmt::While { body, .. } => body.iter().any(|b| stmt_may_set(b, name)),
        Stmt::IndexAssign { .. } | Stmt::FieldAssign { .. } | Stmt::Expr { .. } => false,
        _ => true,
    }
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

/// A Float literal as a C `double` expression.
fn c_double_expr(f: f64) -> String {
    if f.is_nan() {
        "(0.0 / 0.0)".to_string()
    } else if f.is_infinite() {
        if f > 0.0 {
            "(1.0 / 0.0)"
        } else {
            "(-1.0 / 0.0)"
        }
        .to_string()
    } else {
        format!("({})", c_double(f))
    }
}

impl<'p> Emitter<'p> {
    /// One pass over the program with the current representation tables: the prototypes, the
    /// functions and the body of `main`. What each name was given is left in `found`.
    fn emit_pass(&mut self) -> Result<(String, String, String), LangError> {
        self.found = Reps::default();
        self.rooted_slots.clear();
        self.field_caches = 0;
        self.par_fns.clear();
        self.par_sites = 0;
        self.fork_flags.clear();
        self.par_loops.clear();
        self.var_keys.clear();
        self.decl_seq = 0;
        self.next_id = 0;
        self.literals.clear();
        self.literal_ids.clear();
        self.out.clear();
        for (name, c) in &self.globals {
            self.var_keys
                .insert(c.clone(), VarKey::Global(name.clone()));
        }
        let program = self.program;
        let mut fn_protos = String::new();
        let mut fn_defs = String::new();
        for f in &program.functions {
            let lent = self.effects.get(&f.name).map(|e| e.lent.clone());
            let params = if f.params.is_empty() {
                "void".to_string()
            } else {
                (0..f.params.len())
                    .map(|i| match &lent {
                        Some(lent) if lent[i] => format!("AV *a{i}"),
                        _ => format!("{} a{i}", self.param_rep(&f.name, i).c_type()),
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let ret = self.result_rep(&f.name).c_type();
            let sig = format!("static {ret} {}({params})", fn_ident(&f.name));
            // A function may be called by nothing: the generated functions of contract lines
            // are called only by `ahsare test`, and `main` is not the entry beside `ana`.
            let proto = sig.replacen("static ", "AHS_FN ", 1);
            let _ = writeln!(fn_protos, "{proto};");
            self.emit_function(f, &sig)?;
            fn_defs.push_str(&std::mem::take(&mut self.out));
        }

        self.emit_main()?;
        let main_body = std::mem::take(&mut self.out);
        Ok((fn_protos, fn_defs, main_body))
    }

    /// How parameter `i` of `name` is passed (a lent parameter is always a place).
    fn param_rep(&self, name: &str, i: usize) -> Rep {
        if crate::desugar::generated_fn(name) {
            return Rep::Dyn;
        }
        self.reps.param(name, i)
    }

    /// How `name` returns its result.
    fn result_rep(&self, name: &str) -> Rep {
        if crate::desugar::generated_fn(name) {
            return Rep::Dyn;
        }
        self.reps.result(name)
    }

    // ------------------------------------------------------------------ validation

    fn unsupported(&self, what: &str) -> LangError {
        unsupported_at(self.cur_line.get(), what)
    }

    fn validate_program(&self) -> Result<(), LangError> {
        for m in &self.program.models {
            if m.name.starts_with("__pl_decimal_") {
                return Err(self.unsupported("`decimal`"));
            }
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
                    // Of Python's library only the operations on values alone are built in.
                    if name == crate::pysys::LIB_FN
                        && !matches!(args.first(), Some(Expr::StrLit(op, _)) if BUILT_LIB_OPS.contains(&op.as_str()))
                    {
                        let op = match args.first() {
                            Some(Expr::StrLit(op, _)) => op.as_str(),
                            _ => "?",
                        };
                        return Err(self.unsupported(&format!("Python's library call `{op}`")));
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
        // A declared global holds Unit until its initialiser has run, and a function called
        // by an earlier initialiser can read it then. Such programs keep their declared
        // globals as `AV`s; a scalar would read as zero there.
        let runs_program_code = |e: &Expr| match e {
            Expr::Call { name, .. } => {
                self.user_fns.contains(name.as_str())
                    || model_has_computed_default(&self.models, name)
            }
            Expr::ModelInit { name, .. } => model_has_computed_default(&self.models, name),
            _ => false,
        };
        if self
            .program
            .globals
            .iter()
            .any(|g| expr_any(&g.init, &runs_program_code))
        {
            for g in &self.program.globals {
                self.untyped_globals.insert(g.name.clone());
                // And the function that reads one before its initialiser ran stops with the
                // interpreter's `unknown symbol`, as for a name the script binds later.
                self.script_flags
                    .entry(g.name.clone())
                    .or_insert_with(|| format!("gs_{}", c_safe(&g.name)));
            }
        }
    }

    // ------------------------------------------------------------------ output helpers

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

    /// Whether a caught error could unwind past the code being emitted or come back into its
    /// function: the function has a `try` of its own, or a `try` body somewhere can reach it.
    fn under_try(&self) -> bool {
        self.rooting
            && (self.fn_has_try
                || self
                    .cur_fn
                    .as_ref()
                    .is_some_and(|f| self.tried_fns.contains(f)))
    }

    /// Registers the owned C slot `c` on the root stack, where a caught error could unwind
    /// past it.
    fn root(&mut self, c: &str) {
        if self.under_try() {
            self.line(&format!("ahs_root(&{c});"));
            self.rooted_slots.insert(c.to_string());
        }
    }

    /// Releases an owned slot at the end of its C block (unregistering it when rooted).
    fn release_slot(&mut self, c: &str) {
        if self.rooted_slots.contains(c) {
            self.line(&format!("ahs_unroot(&{c});"));
        } else {
            self.line(&format!("ahs_q_release({c});"));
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

    /// Whether `x += v` on the name goes through `ahs_append_place`: the name holds a whole
    /// value (not a plain number) in a C variable of its own (not a caller's, lent).
    fn appends_in_place(&self, name: &str) -> bool {
        match self.lookup(name) {
            // Not while the name's kind is still unknown (`Bottom`): taking this way then
            // would make it a whole value for good, though it only ever holds numbers.
            Ok(c) => !c.starts_with('(') && self.var_rep(&c) == Rep::Dyn,
            Err(_) => false,
        }
    }

    /// Releases, at once, the temporaries of the innermost block from position `from` on that
    /// none of `keep` names. In a statement that is not calm every value is owned, so what
    /// is not kept is no longer needed. Each is left holding Unit, so the release when the
    /// block closes does nothing. Rooted slots (under `try`) keep their place on the root
    /// stack and are left as they are.
    fn drop_temps_since(&mut self, from: usize, keep: &[String]) {
        let Some(scope) = self.temps.last() else {
            return;
        };
        let names_a_kept = |t: &str| {
            keep.iter().any(|k| {
                k.match_indices(t).any(|(at, _)| {
                    let before = k[..at].chars().next_back();
                    let after = k[at + t.len()..].chars().next();
                    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
                    !word(before) && !word(after)
                })
            })
        };
        let drop: Vec<String> = scope
            .iter()
            .skip(from)
            .filter(|t| !self.rooted_slots.contains(*t))
            .filter(|t| !names_a_kept(t))
            .cloned()
            .collect();
        for t in drop {
            self.line(&format!("ahs_q_release({t}); {t} = ahs_unit();"));
        }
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

    /// How the C variable `c` is held. A lent parameter (`(*a0)`) has no entry: it is the
    /// caller's `AV`.
    fn var_rep(&self, c: &str) -> Rep {
        match self.var_keys.get(c) {
            Some(VarKey::Local(seq)) => self.reps.local(*seq),
            Some(VarKey::Global(name)) => {
                if self.untyped_globals.contains(name) {
                    Rep::Dyn
                } else {
                    self.reps.global(name)
                }
            }
            None => Rep::Dyn,
        }
    }

    /// Records that the C variable `c` is given a value held as `rep`.
    fn note_assign(&mut self, c: &str, rep: Rep) {
        self.note_assign_bits(c, rep, 64);
    }

    /// The same for an Int below 2^bits.
    fn note_assign_bits(&mut self, c: &str, rep: Rep, bits: u8) {
        self.note_assign_parts(c, rep, bits, 0);
    }

    /// The same where `acc` is the reach of running sums given to it (kept apart, so a sum
    /// is bounded by the name's other values and not by itself).
    fn note_sign(&mut self, c: &str, v: &TV) {
        if self.py && v.rep == Rep::Int && !v.nonneg {
            if let Some(key) = self.var_key(c) {
                self.found.neg.insert(key);
            }
        }
    }

    fn var_nonneg(&self, c: &str) -> bool {
        self.py && self.var_key(c).is_some_and(|k| !self.reps.neg.contains(&k))
    }

    fn note_assign_parts(&mut self, c: &str, rep: Rep, bits: u8, acc: u8) {
        if self.py && rep == Rep::Int && acc > 0 {
            if let Some(key) = self.var_key(c) {
                self.found.raise_bits(format!("{key}~"), acc);
            }
        }
        match self.var_keys.get(c) {
            Some(VarKey::Local(seq)) => {
                let seq = *seq;
                self.found.raise_local(seq, rep);
                if self.py && rep == Rep::Int {
                    self.found.raise_bits(bits_key_local(seq), bits);
                }
            }
            Some(VarKey::Global(name)) => {
                let name = name.clone();
                self.found.raise_global(&name, rep);
                if self.py && rep == Rep::Int {
                    self.found.raise_bits(bits_key_global(&name), bits);
                }
            }
            None => {}
        }
    }

    /// Records whether the name `c` is given a whole number (see [`Reps::wide`]).
    fn note_wide(&mut self, c: &str, v: &TV) {
        if !self.py {
            return;
        }
        let key = match self.var_keys.get(c) {
            Some(VarKey::Local(seq)) => bits_key_local(*seq),
            Some(VarKey::Global(name)) => bits_key_global(name),
            None => return,
        };
        if v.wide {
            self.found.wide.insert(key);
        } else if !matches!(v.rep, Rep::Int | Rep::Bottom) {
            self.found.not_wide.insert(key);
        }
    }

    /// Whether the `AV` name `c` only ever holds whole numbers, one of them past 62 bits.
    fn var_wide(&self, c: &str) -> bool {
        if !self.py || self.var_rep(c) != Rep::Dyn {
            return false;
        }
        let key = match self.var_keys.get(c) {
            Some(VarKey::Local(seq)) => bits_key_local(*seq),
            Some(VarKey::Global(name)) => bits_key_global(name),
            None => return false,
        };
        self.reps.wide.contains(&key) && !self.reps.not_wide.contains(&key)
    }

    fn var_key(&self, c: &str) -> Option<String> {
        match self.var_keys.get(c) {
            Some(VarKey::Local(seq)) => Some(bits_key_local(*seq)),
            Some(VarKey::Global(name)) => Some(bits_key_global(name)),
            None => None,
        }
    }

    /// How far the values given to the plain Int name `c`, running sums aside, reach.
    fn var_base_bits(&self, c: &str) -> u8 {
        if !self.py {
            return 64;
        }
        self.var_key(c).map_or(64, |k| self.reps.base_of(&k))
    }

    /// How far the plain Int name `c` reaches (64 when nothing is known).
    fn var_bits(&self, c: &str) -> u8 {
        if !self.py {
            return 64;
        }
        match self.var_keys.get(c) {
            Some(VarKey::Local(seq)) => self.reps.bits_of(&bits_key_local(*seq)),
            Some(VarKey::Global(name)) => self.reps.bits_of(&bits_key_global(name)),
            None => 64,
        }
    }

    fn raise_param_tv(&mut self, name: &str, i: usize, v: &TV) {
        self.found.raise_param(name, i, v.rep);
        if self.py && v.rep == Rep::Int {
            let key = bits_key_param(name, i);
            if !v.nonneg {
                self.found.neg.insert(key.clone());
            }
            if v.acc_res {
                self.found.raise_bits(format!("{key}~"), v.bits);
            } else {
                self.found.raise_bits(key, v.bits);
            }
        }
    }

    /// The value of the C variable `c`, read for use in the statement being emitted.
    fn read_var(&mut self, c: &str) -> TV {
        if let Some(fast) = &self.fast {
            if fast.names.contains(c) {
                return TV::new(format!("{c}.u.i"), Rep::Int);
            }
        }
        let rep = self.var_rep(c);
        if rep.is_scalar() {
            let bits = if rep == Rep::Int { self.var_bits(c) } else { 64 };
            let nonneg = rep == Rep::Int && self.var_nonneg(c);
            // A script-level scalar is copied: a function called later in the statement may
            // give the name a new value, and this read is the value before that.
            if matches!(self.var_keys.get(c), Some(VarKey::Global(_))) && !self.calm {
                let t = self.fresh("t");
                self.line(&format!("const {} {t} = {c}; (void){t};", rep.c_type()));
                return TV::new(t, rep).with_bits(bits).nonneg(nonneg);
            }
            return TV::new(c, rep).with_bits(bits).nonneg(nonneg);
        }
        let wide = self.var_wide(c);
        if self.calm {
            return TV {
                c: c.to_string(),
                rep,
                borrowed: true,
                bits: 64,
                acc: false,
                acc_base: 64,
                acc_res: false,
                acc_upper: None,
                nonneg: false,
                wide,
            };
        }
        let mut v = TV::new(self.owned(&format!("ahs_q_retain({c})")), rep);
        v.wide = wide;
        v
    }

    /// Gives the C variable `c` the value `v` (which stays the caller's to release).
    fn assign_var(&mut self, c: &str, v: &TV) {
        self.note_sign(c, v);
        if v.acc_res {
            self.note_assign_parts(c, v.rep, 0, v.bits);
        } else {
            self.note_assign_bits(c, v.rep, v.bits);
        }
        self.note_wide(c, v);
        let rep = self.var_rep(c);
        if rep.is_scalar() {
            self.line(&format!("{c} = {};", self.coerce(v, rep)));
        } else {
            self.line(&format!("ahs_q_store(&{c}, {});", v.av()));
        }
    }

    /// `v` as a C expression of the representation `to`. The tables only ever give a name a
    /// scalar representation when every value it is given has that one, so a mismatch is code
    /// that cannot run (a pass before the tables settled, or a value that never arrives).
    fn coerce(&self, v: &TV, to: Rep) -> String {
        if v.rep == to || !to.is_scalar() {
            return if to.is_scalar() { v.c.clone() } else { v.av() };
        }
        let field = match to {
            Rep::Int => "i",
            Rep::Float => "f",
            _ => "b",
        };
        format!("({}).u.{field}", v.av())
    }

    /// A reference of its own for a value read straight from a variable.
    fn own(&mut self, v: TV) -> TV {
        if !v.borrowed {
            return v;
        }
        TV::new(self.owned(&format!("ahs_q_retain({})", v.c)), v.rep)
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

    /// Declares a new local for `name` in the innermost frame (C name returned). A scalar
    /// local is a plain C variable: nothing to release, nothing to register.
    fn declare_local(&mut self, name: &str) -> String {
        let c = format!("v_{}_{}", c_safe(name), {
            self.next_id += 1;
            self.next_id
        });
        let rep = self.new_var_key(&c);
        self.declare_c(&c, rep);
        if let Some(frame) = self.frames.last_mut() {
            frame.vars.insert(name.to_string(), c.clone());
        }
        if !rep.is_scalar() {
            self.root(&c);
            if let Some(frame) = self.frames.last_mut() {
                frame.owned.push(c.clone());
            }
        }
        c
    }

    /// The C declaration of a variable held as `rep`, with its first value (a scalar may
    /// stay unread, which is not worth a compiler warning).
    fn declare_c(&mut self, c: &str, rep: Rep) {
        if rep.is_scalar() {
            let keep = if self.fn_has_try { "volatile " } else { "" };
            self.line(&format!(
                "{keep}{} {c} = {}; (void){c};",
                rep.c_type(),
                rep.zero()
            ));
        } else {
            self.line(&format!("AV {c} = ahs_unit();"));
        }
    }

    /// Enters the next declaration in the tables under the C name `c`; answers how it is held.
    fn new_var_key(&mut self, c: &str) -> Rep {
        let seq = self.decl_seq;
        self.decl_seq += 1;
        self.var_keys.insert(c.to_string(), VarKey::Local(seq));
        self.reps.local(seq)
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
        self.cur_fn = Some(f.name.clone());
        self.fn_has_try = stmts_use_try(&f.body);
        for (i, p) in f.params.iter().enumerate() {
            let lent = effects.as_ref().is_some_and(|e| e.lent[i]);
            if !lent {
                let c = self.declare_local(&p.name);
                let mut arg = TV::new(format!("a{i}"), self.param_rep(&f.name, i));
                let mut base = arg.bits;
                if self.py && arg.rep == Rep::Int && !crate::desugar::generated_fn(&f.name) {
                    let key = bits_key_param(&f.name, i);
                    arg.bits = self.reps.bits_of(&key);
                    base = self.reps.base_of(&key);
                }
                // The parameter's running sums (`f(n - 1)` inside `f`) stay apart here too.
                let acc = if arg.bits > base { arg.bits } else { 0 };
                if self.py && arg.rep == Rep::Int {
                    arg.nonneg = !self.reps.neg.contains(&bits_key_param(&f.name, i));
                }
                self.note_sign(&c, &arg);
                self.note_assign_parts(&c, arg.rep, base, acc);
                let rep = self.var_rep(&c);
                if rep.is_scalar() {
                    self.line(&format!("{c} = {};", self.coerce(&arg, rep)));
                } else {
                    self.line(&format!("{c} = ahs_q_retain({});", arg.av()));
                }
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
        // A body that can run off its end answers Unit, so its result is an `AV`. With a
        // scalar result every way through the body has returned by here.
        if !always_returns(&f.body) {
            self.found.raise_result(&f.name, Rep::Dyn);
        }
        let ret = self.result_rep(&f.name);
        self.line(&format!("return {};", ret.zero()));
        self.cur_fn = None;
        self.indent = 0;
        self.line("}");
        self.line("");
        Ok(())
    }

    fn emit_main(&mut self) -> Result<(), LangError> {
        self.in_function = false;
        self.cur_fn = None;
        self.fn_has_try = stmts_use_try(&self.program.top_stmts);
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
            self.calm = !expr_is_volatile(&g.init, self);
            self.open();
            let v = self.emit_tv(&g.init)?;
            self.assign_var(&cname, &v);
            self.close();
            if let Some(flag) = self.script_flags.get(&g.name).cloned() {
                self.line(&format!("{flag} = true;"));
            }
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
            let call = TV::new(format!("{}()", fn_ident(&name)), self.result_rep(&name));
            self.line(&format!("ahs_entry_result({});", call.av()));
        } else if let Some(first) = self.program.functions.first() {
            if first.params.is_empty() && !crate::desugar::generated_fn(&first.name) {
                let call = TV::new(
                    format!("{}()", fn_ident(&first.name)),
                    self.result_rep(&first.name),
                );
                self.line(&format!(
                    "if (!ahs_any_output) ahs_entry_result({});",
                    call.av()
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

    fn emit_return_value(&mut self, value: &TV) {
        let ret = match (&self.cur_fn, self.in_function) {
            (Some(name), true) => {
                let name = name.clone();
                self.found.raise_result(&name, value.rep);
                if self.py && value.rep == Rep::Int {
                    self.found.raise_bits(bits_key_result(&name), value.bits);
                }
                self.result_rep(&name)
            }
            _ => Rep::Dyn,
        };
        let r = self.fresh("r");
        if ret.is_scalar() {
            self.line(&format!(
                "{} {r} = {};",
                ret.c_type(),
                self.coerce(value, ret)
            ));
        } else {
            self.line(&format!("AV {r} = ahs_q_retain({});", value.av()));
        }
        // Release this statement's temporaries and every local of the function.
        let temps: Vec<String> = self.temps.iter().flatten().cloned().collect();
        for t in temps.iter().rev() {
            self.line(&format!("ahs_q_release({t});"));
        }
        let locals: Vec<String> = self
            .frames
            .iter()
            .flat_map(|f| f.owned.iter().cloned())
            .collect();
        for c in locals.iter().rev() {
            self.line(&format!("ahs_q_release({c});"));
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
            // The script's names are left to the end of the process, as at the last line.
            self.line(&format!("ahs_q_release({r});"));
            self.line("fflush(stdout);");
            self.line("return 0;");
        }
    }

    fn emit_stmt(&mut self, stmt: &Stmt, tail: bool) -> Result<(), LangError> {
        self.cur_line.set(stmt_line(stmt));
        self.line_directive(stmt_line(stmt));
        self.calm = !stmt_is_volatile(stmt, self);
        let fast = match stmt {
            Stmt::Assign { name, value, .. } => self.try_fast(Some((name, None)), value)?,
            Stmt::CompoundAssign {
                name, op, value, ..
            } => self.try_fast(Some((name, Some(op.bin_op()))), value)?,
            _ => None,
        };
        let r = self.emit_stmt_as_written(stmt, tail);
        if let Some(done) = fast {
            self.line(&format!("{done}:;"));
        }
        r
    }

    /// The fast form of `name = value` (`name op= value` with `op`), or of a condition
    /// (`target` None, its truth kept in `cond`), on whole-number names held as `AV`s while
    /// each is an Int (docs/DESIGN_V183.md). Emits `if (all Ints) { fast form; goto done; }`
    /// and the label the fast form jumps to when a step leaves 64 bits; the caller emits
    /// the statement as written after it, then `done:`. Answers the label `done`, or None
    /// (nothing emitted) when the statement has no such form.
    fn try_fast(
        &mut self,
        target: Option<(&str, Option<BinOp>)>,
        value: &Expr,
    ) -> Result<Option<String>, LangError> {
        self.try_fast_into(target, value, None)
    }

    fn try_fast_into(
        &mut self,
        target: Option<(&str, Option<BinOp>)>,
        value: &Expr,
        cond: Option<&str>,
    ) -> Result<Option<String>, LangError> {
        if !self.py || self.fast.is_some() || !fast_expr(value) {
            return Ok(None);
        }
        let mut names = Vec::new();
        fast_names(value, &mut names);
        if let Some((t, _)) = target {
            names.push(t);
        }
        let start = self.out.len();
        let mut wide = Vec::new();
        for n in names {
            let c = self.lookup_bound(n)?;
            if self.var_wide(&c) {
                if !wide.contains(&c) {
                    wide.push(c);
                }
            } else if self.var_rep(&c) != Rep::Int {
                self.out.truncate(start);
                return Ok(None);
            }
        }
        let tc = match target {
            Some((t, _)) => {
                let c = self.lookup_bound(t)?;
                if !wide.contains(&c) {
                    // A plain `int64_t` target: the statement as written is fast already.
                    self.out.truncate(start);
                    return Ok(None);
                }
                Some(c)
            }
            None => None,
        };
        if wide.is_empty() {
            self.out.truncate(start);
            return Ok(None);
        }
        let slow = self.fresh("ahs_slow");
        let done = self.fresh("ahs_done");
        let guard = wide
            .iter()
            .map(|c| format!("{c}.tag == AT_INT"))
            .collect::<Vec<_>>()
            .join(" && ");
        self.line(&format!("if (AHS_LIKELY({guard})) {{"));
        self.indent += 1;
        self.fast = Some(Fast {
            names: wide.iter().cloned().collect(),
            label: slow.clone(),
            jumps: false,
            ok: true,
        });
        let temps_before: usize = self.temps.iter().map(Vec::len).sum();
        self.open();
        let r = (|| -> Result<TV, LangError> {
            let v = self.emit_tv(value)?;
            Ok(match target {
                Some((_, Some(op))) => {
                    let cur = TV::new(format!("{}.u.i", tc.clone().unwrap_or_default()), Rep::Int);
                    self.emit_arith(op, &cur, &v)
                }
                _ => v,
            })
        })();
        let temps_after: usize = self.temps.iter().map(Vec::len).sum();
        let fast = self.fast.take();
        let fine = matches!(&r, Ok(v) if v.rep == Rep::Int || (cond.is_some() && v.rep == Rep::Bool))
            && temps_after == temps_before
            && fast.as_ref().is_some_and(|f| f.ok);
        if !fine {
            // Not plain arithmetic after all: the statement as written alone.
            self.temps.pop();
            self.indent -= 2;
            self.out.truncate(start);
            return Ok(None);
        }
        let v = r?;
        match (&tc, cond) {
            (Some(c), _) => self.line(&format!("{c}.u.i = {};", v.c)),
            (None, Some(b)) => {
                let t = self.truth(&v);
                self.line(&format!("{b} = {t};"));
            }
            (None, None) => {}
        }
        self.close();
        self.line(&format!("goto {done};"));
        self.indent -= 1;
        self.line("}");
        if fast.is_some_and(|f| f.jumps) {
            self.line(&format!("{slow}:;"));
        }
        Ok(Some(done))
    }

    fn emit_stmt_as_written(&mut self, stmt: &Stmt, tail: bool) -> Result<(), LangError> {
        let key = stmt as *const Stmt as usize;
        self.acc_upper = self.bounded.get(&key).map(|(_, b)| *b);
        let r = self.emit_stmt_inner(stmt, tail);
        self.acc_upper = None;
        r
    }

    /// Marks the running sums `name += e` (and `name = name + e`) at the top of the body of
    /// `while name < bound`, before any statement that may give `name` another value.
    fn mark_bounded_sums(&mut self, name: &str, bits: u8, body: &[Stmt]) {
        let global = !self.frames.iter().any(|f| f.vars.contains_key(name));
        for s in body {
            let sum = match s {
                Stmt::CompoundAssign {
                    name: n,
                    op: CompoundOp::AddAssign,
                    ..
                } => n == name,
                Stmt::Assign {
                    name: n,
                    value: Expr::Binary { op: BinOp::Add, left, right, .. },
                    ..
                } => {
                    n == name
                        && (matches!(&**left, Expr::Var(v, _) if v == name)
                            || matches!(&**right, Expr::Var(v, _) if v == name))
                }
                _ => false,
            };
            if sum {
                self.bounded
                    .insert(s as *const Stmt as usize, (name.to_string(), bits));
                return;
            }
            if stmt_may_set(s, name) || (global && stmt_is_volatile(s, self)) {
                return;
            }
        }
    }

    fn emit_stmt_inner(&mut self, stmt: &Stmt, tail: bool) -> Result<(), LangError> {
        if self.emit_packed_stmt(stmt)? {
            return Ok(());
        }
        match stmt {
            Stmt::Let { name, value, .. } => {
                if self.at_global_level() {
                    let cname = self.lookup(name)?;
                    self.open();
                    let v = self.emit_tv(value)?;
                    self.assign_var(&cname, &v);
                    self.close();
                    if let Some(flag) = self.script_flags.get(name).cloned() {
                        self.line(&format!("{flag} = true;"));
                    }
                } else {
                    // The value is computed before the new name becomes visible.
                    let next = self.next_id + 1;
                    let cname = format!("v_{}_{next}", c_safe(name));
                    self.next_id = next;
                    let rep = self.new_var_key(&cname);
                    self.declare_c(&cname, rep);
                    if !rep.is_scalar() {
                        self.root(&cname);
                    }
                    self.open();
                    let v = self.emit_tv(value)?;
                    self.assign_var(&cname, &v);
                    self.close();
                    if let Some(frame) = self.frames.last_mut() {
                        frame.vars.insert(name.clone(), cname.clone());
                        if !rep.is_scalar() {
                            frame.owned.push(cname);
                        }
                    }
                }
            }
            // `x = x + v` with a `v` that cannot change `x`: as `x += v`, so a text built piece
            // by piece grows in place.
            Stmt::Assign { name, value, .. }
                if matches!(value, Expr::Binary { op: BinOp::Add, left, right, .. }
                    if matches!(&**left, Expr::Var(n, _) if n == name)
                        && !expr_is_volatile(right, self))
                    && self.appends_in_place(name) =>
            {
                let Expr::Binary { right, .. } = value else {
                    unreachable!("matched above")
                };
                self.open();
                let v = self.emit_tv(right)?;
                let cname = self.lookup_bound(name)?;
                self.emit_detach(name, &cname);
                self.line(&format!("ahs_append_place(&{cname}, {});", v.av()));
                self.note_assign(&cname, Rep::Dyn);
                let sum = TV {
                    wide: v.whole() && self.var_wide(&cname),
                    ..TV::dynamic("")
                };
                self.note_wide(&cname, &sum);
                self.close();
            }
            // `x = "{x}..."`: the rest of the text added to `x`, in place when it can be.
            Stmt::Assign {
                name,
                value: Expr::StrInterp(parts, line),
                ..
            } if matches!(parts.first(), Some(InterpPart::Expr(Expr::Var(n, _))) if n == name)
                && parts[1..].iter().all(|p| match p {
                    InterpPart::Expr(e) => !expr_is_volatile(e, self),
                    InterpPart::Lit(_) => true,
                })
                && self.appends_in_place(name) =>
            {
                self.open();
                let rest = Expr::StrInterp(parts[1..].to_vec(), *line);
                let v = self.emit_tv(&rest)?;
                let cname = self.lookup_bound(name)?;
                self.emit_detach(name, &cname);
                self.line(&format!("ahs_text_append_place(&{cname}, {});", v.av()));
                self.note_assign(&cname, Rep::Dyn);
                self.close();
            }
            Stmt::Assign { name, value, .. } => {
                self.open();
                // `x = x + e`: a running sum (see [`TV::acc`]).
                let by_call = matches!(value, Expr::Call { name: f, args, .. }
                    if matches!(number_operator(f), Some(BinOp::Add | BinOp::Sub))
                        && args.iter().any(|a| matches!(a, Expr::Var(n, _) if n == name)));
                if self.py
                    && (by_call
                        || matches!(value, Expr::Binary { op: BinOp::Add | BinOp::Sub, left, right, .. }
                        if matches!(&**left, Expr::Var(n, _) if n == name)
                            || matches!(&**right, Expr::Var(n, _) if n == name)))
                {
                    self.acc_name = Some(name.clone());
                }
                let v = self.emit_tv(value);
                self.acc_name = None;
                let v = v?;
                let cname = self.lookup_bound(name)?;
                if !crate::effects::is_method_store_back(name, value) {
                    self.emit_detach(name, &cname);
                }
                self.assign_var(&cname, &v);
                self.close();
            }
            Stmt::CompoundAssign {
                name,
                op: CompoundOp::AddAssign,
                value,
                ..
            } if self.appends_in_place(name) => {
                self.open();
                let v = self.emit_tv(value)?;
                let cname = self.lookup_bound(name)?;
                self.emit_detach(name, &cname);
                self.line(&format!("ahs_append_place(&{cname}, {});", v.av()));
                self.note_assign(&cname, Rep::Dyn);
                let sum = TV {
                    wide: v.whole() && self.var_wide(&cname),
                    ..TV::dynamic("")
                };
                self.note_wide(&cname, &sum);
                self.close();
            }
            Stmt::CompoundAssign {
                name, op, value, ..
            } => {
                self.open();
                let v = self.emit_tv(value)?;
                let cname = self.lookup_bound(name)?;
                self.emit_detach(name, &cname);
                let mut cur = TV::new(cname.clone(), self.var_rep(&cname));
                if self.py && cur.rep == Rep::Int {
                    cur.bits = self.var_bits(&cname);
                    cur.acc = matches!(op.bin_op(), BinOp::Add | BinOp::Sub);
                    cur.acc_base = self.var_base_bits(&cname);
                    cur.nonneg = self.var_nonneg(&cname);
                    cur.acc_upper = self.acc_upper;
                }
                let r = self.emit_arith(op.bin_op(), &cur, &v);
                self.assign_var(&cname, &r);
                self.close();
            }
            Stmt::IndexAssign {
                target,
                index,
                op: None,
                value,
                ..
            } if map_bump(target, index, value).is_some() => {
                // `d[k] = d.get(k, 0) + 1`: one search of the map (docs/DESIGN_V203.md).
                let Some((dflt, add)) = map_bump(target, index, value) else {
                    unreachable!()
                };
                self.open();
                let i = self.emit_tv(index)?;
                let dv = self.emit_tv(dflt)?;
                let a = self.emit_tv(add)?;
                let place = self.emit_place(target)?;
                self.line(&format!(
                    "ahs_map_bump({place}, {}, {}, {});",
                    i.av(),
                    dv.av(),
                    a.av()
                ));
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
                // The stored value keeps a reference of its own: `xs[0] = xs` stores the list
                // as it was, and the write then works on a copy.
                let v = self.emit_tv(value)?;
                let v = self.own(v);
                let i = self.emit_tv(index)?;
                let place = self.emit_place(target)?;
                let p = self.fresh("p");
                let insert = if op.is_none() { "true" } else { "false" };
                if i.rep == Rep::Int {
                    self.line(&format!(
                        "AV *{p} = ahs_q_place_index({place}, {}, {insert});",
                        i.c
                    ));
                } else {
                    self.line(&format!(
                        "AV *{p} = ahs_place_index({place}, {}, {insert});",
                        i.av()
                    ));
                }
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
                let v = self.emit_tv(value)?;
                let v = self.own(v);
                let place = self.emit_place(target)?;
                let p = self.fresh("p");
                let f = self.literal(field);
                let cache = self.field_cache();
                self.line(&format!(
                    "AV *{p} = ahs_q_place_field({place}, {f}.u.s->data, &{cache});"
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
                let c = self.emit_cond(cond)?;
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
                self.last_bound = None;
                let c = self.emit_cond(cond)?;
                if let (true, Some(b), Expr::Binary { op: BinOp::Lt | BinOp::Le, left, .. }) =
                    (self.py, self.last_bound, cond)
                {
                    if let Expr::Var(name, _) = &**left {
                        self.mark_bounded_sums(name, b, body);
                    }
                }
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
                    Some(e) => self.emit_tv(e)?,
                    None => TV::dynamic("ahs_unit()"),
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
                // `xs[i] else v` and `m[k] else v`: the element is looked up first without a
                // handler. Found, it is the result; a missing key or position goes straight
                // to the fallback; anything else takes the ordinary way below.
                let missing = match self.else_probe(body, err_name, *recover_only)? {
                    Some((target, index)) => {
                        let (pr, pv, label) =
                            (self.fresh("pr"), self.fresh("pv"), self.fresh("miss"));
                        self.line(&format!("{h}.err = ahs_unit();"));
                        self.line(&format!("AV {pv} = ahs_unit();"));
                        self.line(&format!(
                            "const int {pr} = ahs_q_probe_index({target}, {index}, &{pv});"
                        ));
                        self.line(&format!("if ({pr} == 1) {{"));
                        self.indent += 1;
                        self.temps.push(vec![pv.clone()]);
                        self.emit_return_value(&TV::dynamic(pv));
                        self.temps.pop();
                        self.indent -= 1;
                        self.line("}");
                        self.line(&format!("if ({pr} == 2) goto {label};"));
                        Some(label)
                    }
                    None => None,
                };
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
                if let Some(label) = missing {
                    self.line(&format!("{label}:;"));
                }
                self.push_frame();
                match err_name {
                    Some(name) => {
                        let c = self.declare_local(name);
                        self.note_assign(&c, Rep::Dyn);
                        self.line(&format!("{c} = {h}.err;"));
                    }
                    None => self.line(&format!("ahs_q_release({h}.err);")),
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
                let v = self.emit_tv(expr)?;
                if tail && self.in_function {
                    self.emit_return_value(&v);
                }
                self.close();
            }
        }
        Ok(())
    }

    /// For the body of a lifted `a else b` whose `a` is one element read (`x[i]` with `x` a
    /// local and `i` a local or a literal): the `AV` expressions of `x` and `i`. Reading them
    /// has no effect and cannot fail, so the lookup may be tried before the handler exists.
    fn else_probe(
        &mut self,
        body: &[Stmt],
        err_name: &Option<String>,
        recover_only: bool,
    ) -> Result<Option<(String, String)>, LangError> {
        if !recover_only || err_name.is_some() || !self.in_function {
            return Ok(None);
        }
        let [Stmt::Return {
            value: Some(Expr::Index { target, index, .. }),
            ..
        }] = body
        else {
            return Ok(None);
        };
        let local = |name: &str| self.frames.iter().any(|f| f.vars.contains_key(name));
        let Expr::Var(t, _) = target.as_ref() else {
            return Ok(None);
        };
        let index_ok = match index.as_ref() {
            Expr::Var(i, _) => local(i),
            Expr::StrLit(..) | Expr::IntLit(..) => true,
            _ => false,
        };
        if !local(t) || !index_ok {
            return Ok(None);
        }
        let tc = self.lookup(t)?;
        let target = TV::new(tc.clone(), self.var_rep(&tc)).av();
        let index = match index.as_ref() {
            Expr::Var(i, _) => {
                let ic = self.lookup(i)?;
                TV::new(ic.clone(), self.var_rep(&ic)).av()
            }
            Expr::StrLit(text, _) => self.literal(text),
            Expr::IntLit(n, _) if *n != i64::MIN => format!("ahs_int({n}LL)"),
            _ => return Ok(None),
        };
        Ok(Some((target, index)))
    }

    /// Evaluates a condition into a C `bool` variable declared in the current block.
    fn emit_cond(&mut self, cond: &Expr) -> Result<String, LangError> {
        let c = self.fresh("c");
        self.line(&format!("bool {c};"));
        let fast = self.try_fast_into(None, cond, Some(&c))?;
        self.open();
        let v = self.emit_tv(cond)?;
        let t = self.truth(&v);
        self.line(&format!("{c} = {t};"));
        self.close();
        if let Some(done) = fast {
            self.line(&format!("{done}:;"));
        }
        Ok(c)
    }

    /// The truth of `v` as a C expression (the runtime's `ahs_truth` rules).
    fn truth(&self, v: &TV) -> String {
        match v.rep {
            Rep::Bool => v.c.clone(),
            Rep::Int => format!("({} != 0)", v.c),
            Rep::Float => format!("({} != 0.0)", v.c),
            Rep::Bottom | Rep::Dyn => format!("ahs_q_truth({})", v.c),
        }
    }

    /// A new C temporary holding the scalar expression `init`.
    fn scalar(&mut self, rep: Rep, init: &str) -> TV {
        let t = self.fresh("t");
        self.line(&format!("const {} {t} = {init}; (void){t};", rep.c_type()));
        TV::new(t, rep)
    }

    /// `l op r` for an arithmetic operator, both operands already evaluated.
    fn emit_arith(&mut self, op: BinOp, l: &TV, r: &TV) -> TV {
        let ch = match op {
            BinOp::Add => '+',
            BinOp::Sub => '-',
            BinOp::Mul => '*',
            BinOp::Div => '/',
            _ => '%',
        };
        let name = match op {
            BinOp::Add => "add",
            BinOp::Sub => "sub",
            BinOp::Mul => "mul",
            BinOp::Div => "div",
            _ => "rem",
        };
        if let (Some(fast), Rep::Int, Rep::Int) = (&mut self.fast, l.rep, r.rep) {
            let label = fast.label.clone();
            fast.jumps = true;
            let t = self.fresh("t");
            match op {
                BinOp::Add | BinOp::Sub | BinOp::Mul => {
                    self.line(&format!("int64_t {t};"));
                    self.line(&format!(
                        "if (AHS_RARE(__builtin_{name}_overflow({}, {}, &{t}))) goto {label};",
                        l.c, r.c
                    ));
                }
                _ => {
                    self.line(&format!(
                        "if (AHS_RARE({b} == 0 || {b} == -1)) goto {label};",
                        b = r.c
                    ));
                    self.line(&format!("const int64_t {t} = {} {ch} {};", l.c, r.c));
                }
            }
            return TV::new(t, Rep::Int);
        }
        match (l.rep, r.rep) {
            (Rep::Int, Rep::Int) if self.py => {
                // A running sum: `x + e` assigned to `x` grows by `e` at each pass, from
                // where the name's other values leave it.
                // At most 2^29 passes add below 2^step each: below 2^(step + 29), and with a
                // start below 2^(step + 28) the whole stays below 2^(step + 30).
                let sum_of = |base: u8, step: u8| {
                    let step = step.max(1);
                    if base <= step.saturating_add(LOOP_STEP_BITS - 2) {
                        step.saturating_add(LOOP_STEP_BITS)
                    } else {
                        base.max(step.saturating_add(LOOP_STEP_BITS - 1)).saturating_add(1)
                    }
                };
                let acc_res = (l.acc && !r.acc && matches!(op, BinOp::Add | BinOp::Sub))
                    || (r.acc && !l.acc && op == BinOp::Add);
                // A sum in `while name < e` that adds a step of 0 or more to a name that is
                // never below 0: below `e` before the step, so below `e` + step after it.
                let upper = |acc: &TV, step: &TV| match acc.acc_upper {
                    Some(b) if acc.nonneg && step.nonneg && op == BinOp::Add => {
                        Some(b.max(step.bits).saturating_add(1))
                    }
                    _ => None,
                };
                let bits = match op {
                    BinOp::Add | BinOp::Sub if l.acc && !r.acc => {
                        upper(l, r).unwrap_or_else(|| sum_of(l.acc_base, r.bits))
                    }
                    BinOp::Add if r.acc && !l.acc => {
                        upper(r, l).unwrap_or_else(|| sum_of(r.acc_base, l.bits))
                    }
                    BinOp::Add | BinOp::Sub => l.bits.max(r.bits).saturating_add(1),
                    BinOp::Mul => l.bits.saturating_add(r.bits),
                    BinOp::Div => l.bits,
                    _ => r.bits,
                };
                if bits <= 62 || matches!(op, BinOp::Div | BinOp::Rem) {
                    let nonneg = l.nonneg
                        && r.nonneg
                        && matches!(op, BinOp::Add | BinOp::Mul | BinOp::Div | BinOp::Rem);
                    let mut t = self
                        .scalar(Rep::Int, &format!("ahs_i_{name}({}, {})", l.c, r.c))
                        .with_bits(bits.min(64))
                        .nonneg(nonneg);
                    t.acc_res = acc_res;
                    t
                } else {
                    let mut t = TV::dynamic(self.owned(&format!("ahs_w_{name}({}, {})", l.c, r.c)));
                    t.wide = true;
                    t
                }
            }
            (Rep::Int, Rep::Int) => {
                self.scalar(Rep::Int, &format!("ahs_i_{name}({}, {})", l.c, r.c))
            }
            (Rep::Float | Rep::Int, Rep::Float | Rep::Int) => {
                // The runtime converts an Int operand of a Float operation the same way.
                let (a, b) = (format!("(double)({})", l.c), format!("(double)({})", r.c));
                let init = match op {
                    BinOp::Add | BinOp::Sub | BinOp::Mul => format!("{a} {ch} {b}"),
                    // A whole number divided by zero has its own words (docs/DESIGN_V187.md).
                    BinOp::Div if l.rep == Rep::Int => format!("ahs_d_divi({a}, {b})"),
                    _ => format!("ahs_d_{name}({a}, {b})"),
                };
                self.scalar(Rep::Float, &init)
            }
            (Rep::Bottom, _) | (_, Rep::Bottom) => {
                let t = self.owned(&format!("ahs_arith('{ch}', {}, {})", l.av(), r.av()));
                TV::new(t, Rep::Bottom)
            }
            // A Bool operand, or an `AV` whose kind is known only when the program runs.
            _ => {
                let mut t = TV::dynamic(self.owned(&format!("ahs_q_{name}({}, {})", l.av(), r.av())));
                t.wide = self.py && l.whole() && r.whole();
                t
            }
        }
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

    fn store_into(&mut self, p: &str, op: Option<CompoundOp>, v: &TV) {
        match op {
            None => self.line(&format!("ahs_q_store({p}, {});", v.av())),
            // A text or a list grows where it is, as `x += v` does.
            Some(CompoundOp::AddAssign) => {
                self.line(&format!("ahs_append_place({p}, {});", v.av()))
            }
            Some(cop) => {
                let cur = TV::dynamic(format!("(*{p})"));
                let r = self.emit_arith(cop.bin_op(), &cur, v);
                self.line(&format!("ahs_q_store({p}, {});", r.av()));
            }
        }
    }

    fn emit_for(&mut self, var: &str, iter: &Expr, body: &[Stmt]) -> Result<(), LangError> {
        if let Expr::Var(v, _) = iter {
            if self.packed.contains(v) {
                return self.emit_packed_for(var, v, body);
            }
        }
        let mut pushed_loop = false;
        self.line("{");
        self.indent += 1;
        self.push_frame();
        if let Expr::Range { start, end, .. } = iter {
            let (s, e) = (self.fresh("s"), self.fresh("e"));
            self.line(&format!("int64_t {s}, {e};"));
            self.open();
            let a = self.emit_tv(start)?;
            let b = self.emit_tv(end)?;
            self.line(&format!("{s} = {};", self.range_bound(&a)));
            self.line(&format!("{e} = {};", self.range_bound(&b)));
            self.close();
            let k = self.fresh("k");
            // Over the places of a sequence from 0 (Python's `enumerate`): the elements are the
            // sequence's values, checked as a list loop's are (docs/DESIGN_V150.md).
            let over = find_par_loop(body).and_then(|(n, _)| self.par_over.get(n).cloned());
            let ahead = match over {
                Some(seq) => {
                    // As far as the sequence reaches and its elements are fit for threads
                    // at each refill: the body may change a list it walks the places of
                    // (docs/DESIGN_V156.md).
                    let sv = self.emit_tv(&Expr::Var(seq, 0))?.av();
                    let n = format!("ahs_par_upto((size_t)({e} - {s}), {sv}, (size_t)({k} - {s}))");
                    self.par_loop_setup(body, ParElems::List(&sv), &n, &k)?
                }
                None => {
                    self.par_range_bits = range_var_bits(&a, &b);
                    let r = self.par_loop_setup(body, ParElems::Range(&s), &format!("(size_t)({e} - {s})"), &k);
                    self.par_range_bits = 64;
                    r?
                }
            };
            self.line(&format!("for (int64_t {k} = {s}; {k} < {e}; {k}++) {{"));
            self.indent += 1;
            self.line(&format!(
                "if ((uint64_t)({k} - {s}) >= AHS_MAX_LOOP_ITERATIONS) ahs_loop_limit();"
            ));
            if let Some((refill, lp)) = ahead {
                self.line(&refill);
                self.par_loops.push(lp);
                pushed_loop = true;
            }
            self.loop_stack
                .push((self.frames.len(), self.try_stack.len()));
            self.push_frame();
            let c = self.declare_local(var);
            let bits = range_var_bits(&a, &b);
            let nonneg = a.rep == Rep::Int && a.nonneg;
            self.assign_var(&c, &TV::new(k, Rep::Int).with_bits(bits).nonneg(nonneg));
        } else if let Some(target) = lazy_split(iter).filter(|_| find_par_loop(body).is_none()) {
            // `for w in text.split():` takes its words one at a time from the text, made as the
            // pass reaches them: no list of every word, and each word the pass drops is gone
            // before the next is made (docs/DESIGN_V203.md). A text never changes, so the words
            // are the ones the whole split would give.
            let it = self.fresh("it");
            self.line(&format!("AV {it} = ahs_unit();"));
            self.root(&it);
            if let Some(frame) = self.frames.last_mut() {
                frame.owned.push(it.clone());
            }
            self.open();
            let t = self.emit_expr(target)?;
            self.line(&format!("{it} = ahs_split_src({t});"));
            self.close();
            let (k, pos, w) = (self.fresh("k"), self.fresh("pos"), self.fresh("w"));
            self.line(&format!("size_t {pos} = 0;"));
            self.line(&format!("for (size_t {k} = 0;; {k}++) {{"));
            self.indent += 1;
            self.line(&format!("AV {w};"));
            self.line(&format!("if (!ahs_split_next({it}.u.s, &{pos}, &{w})) break;"));
            self.line(&format!(
                "if ({k} >= AHS_MAX_LOOP_ITERATIONS) {{ ahs_release({w}); ahs_loop_limit(); }}"
            ));
            self.loop_stack
                .push((self.frames.len(), self.try_stack.len()));
            self.push_frame();
            let c = self.declare_local(var);
            self.note_assign(&c, Rep::Dyn);
            self.line(&format!("{c} = {w};"));
        } else {
            let it = self.fresh("it");
            self.line(&format!("AV {it} = ahs_unit();"));
            self.root(&it);
            if let Some(frame) = self.frames.last_mut() {
                frame.owned.push(it.clone());
            }
            // `for k, v in m.items()` whose call works on `v`: the map's values, listed
            // beside its keys in the same order (docs/DESIGN_V128.md).
            let vals = match find_par_loop(body).and_then(|(n, _)| self.par_values.get(n)) {
                // Whole pairs are the loop's own elements.
                Some(&from) if from != crate::par::ValuesFrom::Pair => {
                    let vals = self.fresh("vals");
                    self.line(&format!("AV {vals} = ahs_unit();"));
                    self.root(&vals);
                    if let Some(frame) = self.frames.last_mut() {
                        frame.owned.push(vals.clone());
                    }
                    Some((vals, from))
                }
                _ => None,
            };
            self.open();
            let v = self.emit_expr(iter)?;
            self.line(&format!("{it} = ahs_iter({v});"));
            match &vals {
                Some((vals, crate::par::ValuesFrom::Map)) => self.line(&format!(
                    "{vals} = {v}.tag == AT_MAP ? ahs_m_values({v}) : ahs_list_new(0);"
                )),
                Some((vals, crate::par::ValuesFrom::PairSecond)) => {
                    self.line(&format!("{vals} = ahs_par_seconds({it});"))
                }
                Some((_, crate::par::ValuesFrom::Pair)) | None => {}
            }
            let vals = vals.map(|(v, _)| v);
            self.close();
            let k = self.fresh("k");
            let elems = vals.as_deref().unwrap_or(&it);
            let ahead =
                self.par_loop_setup(body, ParElems::List(elems), &format!("{elems}.u.l->len"), &k)?;
            self.line(&format!(
                "for (size_t {k} = 0; {k} < {it}.u.l->len; {k}++) {{"
            ));
            self.indent += 1;
            self.line(&format!(
                "if ({k} >= AHS_MAX_LOOP_ITERATIONS) ahs_loop_limit();"
            ));
            if let Some((refill, lp)) = ahead {
                self.line(&refill);
                self.par_loops.push(lp);
                pushed_loop = true;
            }
            self.loop_stack
                .push((self.frames.len(), self.try_stack.len()));
            self.push_frame();
            let c = self.declare_local(var);
            self.note_assign(&c, Rep::Dyn);
            self.line(&format!("{c} = ahs_q_retain({it}.u.l->items[{k}]);"));
        }
        let r = self.emit_block_stmts(body, false);
        self.loop_stack.pop();
        if pushed_loop {
            self.par_loops.pop();
        }
        r?;
        self.pop_frame();
        self.indent -= 1;
        self.line("}");
        self.pop_frame();
        self.indent -= 1;
        self.line("}");
        Ok(())
    }

    /// For a range loop whose calls `par::aot_rewrite` marked: the context, the part worked
    /// out ahead and the line that works out the next part, put at the top of each pass.
    fn par_loop_setup(
        &mut self,
        body: &[Stmt],
        elems: ParElems<'_>,
        n: &str,
        k: &str,
    ) -> Result<Option<(String, ParLoop)>, LangError> {
        let s = match elems {
            ParElems::Range(s) => s.to_string(),
            ParElems::List(_) => "0".to_string(),
        };
        let Some((name, args)) = find_par_loop(body) else {
            return Ok(None);
        };
        // Whole pairs (docs/DESIGN_V133.md): pairs of plain values, copied for the check.
        let pairs = self.par_values.get(name) == Some(&crate::par::ValuesFrom::Pair);
        if !self.user_fns.contains(name) {
            return Ok(None);
        }
        let Some(reads) = self.par_reads.get(name).cloned() else {
            return Ok(None);
        };
        let mut dyn_reads = Vec::new();
        for read in &reads {
            let Some(c) = self.globals.get(read) else {
                return Ok(None);
            };
            let plain = !self.untyped_globals.contains(read) && self.reps.global(read).is_scalar();
            if !plain && !dyn_reads.contains(c) {
                dyn_reads.push(c.clone());
            }
        }
        let cond_name = name.replacen("__par_loop_", "__par_lcond_", 1);
        let cond = self
            .user_fns
            .contains(cond_name.as_str())
            .then_some(cond_name.as_str());
        // Records of plain values too, where the body changes nothing in place
        // (docs/DESIGN_V157.md).
        let deep = !pairs && !self.par_in_place.contains(name);
        let indexed = self.par_indexed.contains(name);
        let site = ParSite {
            item: name,
            cond,
            caps: &args[if indexed { 2 } else { 1 }..],
            dyn_reads,
            deep,
            indexed,
            whole: false,
        };
        let (id, px, guard) = self.emit_par_context(&site, elems)?;
        // As for a comprehension: threads read only numbers, booleans and texts, and an
        // element the body could change in place is never worked out ahead.
        let guard = match elems {
            ParElems::List(l) if pairs => format!("{guard} && ahs_par_ready_pairs({l})"),
            ParElems::List(l) if deep => format!("{guard} && ahs_par_ready_items_deep({l})"),
            ParElems::List(l) => format!("{guard} && ahs_par_ready_items({l})"),
            ParElems::Range(_) => guard,
        };
        let (use_, pre, base) = (self.fresh("use"), self.fresh("pre"), self.fresh("base"));
        self.line(&format!("int {use_} = {guard};"));
        self.line(&format!("AV {pre} = ahs_list_new(0);"));
        self.root(&pre);
        if let Some(frame) = self.frames.last_mut() {
            frame.owned.push(pre.clone());
        }
        self.line(&format!("size_t {base} = 0;"));
        let at = format!("(size_t)({k} - {s})");
        let snap = match elems {
            ParElems::List(_) => {
                let snap = self.fresh("snap");
                self.line(&format!("AV {snap} = ahs_list_new(0);"));
                self.root(&snap);
                if let Some(frame) = self.frames.last_mut() {
                    frame.owned.push(snap.clone());
                }
                Some(snap)
            }
            ParElems::Range(_) => None,
        };
        let keep_snap = match (&snap, elems) {
            (Some(snap), ParElems::List(l)) => format!(
                " ahs_q_release({snap}); {snap} = {}({l}, {at}, {pre}.u.l->len);",
                if pairs { "ahs_par_snap_pairs" } else { "ahs_par_snap" }
            ),
            _ => String::new(),
        };
        let refill = format!(
            "if ({use_} && {at} - {base} >= {pre}.u.l->len) {{ AV w_ = ahs_par_window({n}, {at}, ahs_pw_{id}, &{px}, &{use_}); ahs_q_release({pre}); {pre} = w_; {base} = {at};{keep_snap} }}"
        );
        Ok(Some((
            refill,
            ParLoop {
                name: name.to_string(),
                pre,
                base,
                k: k.to_string(),
                s,
                snap,
                pairs,
                deep,
            },
        )))
    }

    /// A call of a loop's marked function: from the part worked out ahead while it reaches,
    /// else the call itself.
    fn emit_par_loop_call(
        &mut self,
        at: usize,
        name: &str,
        args: &[Expr],
    ) -> Result<TV, LangError> {
        let (pre, base, k, s, snap, pairs, deep) = {
            let lp = &self.par_loops[at];
            (
                lp.pre.clone(),
                lp.base.clone(),
                lp.k.clone(),
                lp.s.clone(),
                lp.snap.clone(),
                lp.pairs,
                lp.deep,
            )
        };
        let rep = self.result_rep(name);
        let pos = format!("((size_t)({k} - {s}) - {base})");
        // The element the call is made on (the first argument) against the one the part was
        // worked out from: the body may have put another value in the list's slot.
        let same = match (&snap, args.first()) {
            (Some(snap), Some(first)) => {
                let e = self.emit_tv(first)?;
                let same = match (pairs, deep) {
                    (true, _) => "ahs_par_same_pair",
                    (false, true) => "ahs_par_same_deep",
                    (false, false) => "ahs_par_same",
                };
                format!(" && {same}({}, {snap}.u.l->items[{pos}])", e.av())
            }
            _ => String::new(),
        };
        let t = if rep.is_scalar() {
            let t = self.fresh("t");
            self.line(&format!("{} {t};", rep.c_type()));
            t
        } else {
            self.owned("ahs_unit()")
        };
        let item = format!("{pre}.u.l->items[{pos}]");
        self.line(&format!("if ({pos} < {pre}.u.l->len{same}) {{"));
        self.indent += 1;
        if rep.is_scalar() {
            let v = self.coerce(&TV::new(item, Rep::Dyn), rep);
            self.line(&format!("{t} = {v};"));
        } else {
            self.line(&format!("{t} = ahs_q_retain({item});"));
        }
        self.indent -= 1;
        self.line("} else");
        self.open();
        let v = match self.par_calls.get(name).cloned() {
            Some(call) => self.emit_tv(&call)?,
            None => self.emit_user_call(name, args)?,
        };
        if rep.is_scalar() {
            let c = self.coerce(&v, rep);
            self.line(&format!("{t} = {c};"));
        } else {
            self.line(&format!("{t} = ahs_q_retain({});", v.av()));
        }
        self.close();
        Ok(TV::new(t, rep))
    }

    /// A C expression of type `AV *` for an assignable place (`x`, `x[i]`, `x.f`, nested).
    /// Index expressions inside the place are evaluated first, innermost first.
    fn emit_place(&mut self, expr: &Expr) -> Result<String, LangError> {
        match expr {
            Expr::Var(name, _) => {
                let c = self.lookup_bound(name)?;
                let rep = self.var_rep(&c);
                if rep.is_scalar() {
                    // A number has no places; the runtime says so when the write is tried.
                    let boxed = TV::new(c, rep).av();
                    let t = self.owned(&boxed);
                    return Ok(format!("&{t}"));
                }
                Ok(format!("&{c}"))
            }
            Expr::Index { target, index, .. } => {
                let inner = self.emit_place(target)?;
                let i = self.emit_tv(index)?;
                if i.rep == Rep::Int {
                    return Ok(format!("ahs_q_place_index({inner}, {}, false)", i.c));
                }
                Ok(format!("ahs_place_index({inner}, {}, false)", i.av()))
            }
            Expr::FieldAccess { target, field, .. } => {
                let inner = self.emit_place(target)?;
                let f = self.literal(field);
                let cache = self.field_cache();
                Ok(format!(
                    "ahs_q_place_field({inner}, {f}.u.s->data, &{cache})"
                ))
            }
            _ => Err(LangError::RuntimeError(
                "Target expression is not a mutable place".into(),
            )),
        }
    }

    /// A place whose variable is held as a plain C scalar cannot be lent or changed in place.
    fn place_is_scalar(&self, expr: &Expr) -> bool {
        match expr {
            Expr::Var(name, _) => self
                .lookup(name)
                .map(|c| self.var_rep(&c).is_scalar())
                .unwrap_or(false),
            Expr::Index { target, .. } | Expr::FieldAccess { target, .. } => {
                self.place_is_scalar(target)
            }
            _ => false,
        }
    }

    // ------------------------------------------------------------------ expressions

    /// Emits `expr`; returns a C expression of type `AV` that stays valid until the current
    /// temporary block closes. Owned results are registered for release.
    fn emit_expr(&mut self, expr: &Expr) -> Result<String, LangError> {
        Ok(self.emit_tv(expr)?.av())
    }

    /// `v` as an Int range bound.
    fn range_bound(&self, v: &TV) -> String {
        if v.rep == Rep::Int {
            v.c.clone()
        } else {
            format!("ahs_range_bound({})", v.av())
        }
    }

    /// Emits `expr`; returns its value and how it is held. The C expression stays valid until
    /// the current temporary block closes.
    fn emit_tv(&mut self, expr: &Expr) -> Result<TV, LangError> {
        if let Some(tv) = self.emit_packed_read(expr)? {
            return Ok(tv);
        }
        // What two calls side by side gave (`[worked, first, second]`, docs/DESIGN_V184.md),
        // read as the calls give it: a number stays a number.
        if let Expr::Index { target, index, .. } = expr {
            if let (Expr::Var(v, _), Expr::IntLit(i @ 0..=2, _)) = (&**target, &**index) {
                if let Some(n) = v.strip_prefix("__par_fk_") {
                    let rep = if *i == 0 {
                        Rep::Bool
                    } else {
                        self.result_rep(&format!("__par_fork_{n}"))
                    };
                    if rep.is_scalar() {
                        let list = self.emit_tv(target)?;
                        let item = TV::dynamic(format!("({}).u.l->items[{i}]", list.av()));
                        return Ok(TV::new(self.coerce(&item, rep), rep));
                    }
                    // Not known yet in this pass: known later, as a call's result is.
                    if rep == Rep::Bottom {
                        let list = self.emit_tv(target)?;
                        let t = self.owned(&format!("ahs_q_retain(({}).u.l->items[{i}])", list.av()));
                        return Ok(TV::new(t, Rep::Bottom));
                    }
                }
            }
        }
        match expr {
            Expr::IntLit(n, _) => Ok(TV::new(
                if *n == i64::MIN {
                    "INT64_MIN".to_string()
                } else {
                    format!("{n}LL")
                },
                Rep::Int,
            )
            .with_bits(int_bits(*n))
            .nonneg(*n >= 0)),
            Expr::FloatLit(f, _) => Ok(TV::new(c_double_expr(*f), Rep::Float)),
            Expr::BoolLit(b, _) => Ok(TV::new(b.to_string(), Rep::Bool)),
            Expr::UnitLit(_) => Ok(TV::dynamic("ahs_unit()")),
            Expr::StrLit(s, _) => Ok(TV::dynamic(self.literal(s))),
            Expr::StrInterp(parts, _) => {
                // Every embedded expression is evaluated (into owned, rooted temporaries)
                // before the builder exists, so an error caught by `try` cannot leak it.
                let mut values = Vec::new();
                for part in parts {
                    if let InterpPart::Expr(e) = part {
                        values.push(self.emit_tv(e)?);
                    }
                }
                let sb = self.fresh("sb");
                self.line(&format!("QB {sb};"));
                self.line(&format!("ahs_qb_init(&{sb});"));
                let mut values = values.into_iter();
                for part in parts {
                    match part {
                        InterpPart::Lit(s) => {
                            let lit = self.literal(s);
                            self.line(&format!(
                                "ahs_qb_put(&{sb}, {lit}.u.s->data, {lit}.u.s->len);"
                            ));
                        }
                        InterpPart::Expr(_) => match values.next() {
                            Some(v) if v.rep == Rep::Int => {
                                self.line(&format!("ahs_qb_int(&{sb}, {});", v.c));
                            }
                            Some(v) => self.line(&format!("ahs_qb_value(&{sb}, {});", v.av())),
                            None => {}
                        },
                    }
                }
                Ok(TV::dynamic(self.owned(&format!("ahs_qb_finish(&{sb})"))))
            }
            Expr::Var(name, _) => {
                let c = self.lookup_bound(name)?;
                let mut v = self.read_var(&c);
                if self.acc_name.as_deref() == Some(name.as_str()) {
                    v.acc = true;
                    v.acc_base = self.var_base_bits(&c);
                    v.acc_upper = self.acc_upper;
                }
                Ok(v)
            }
            Expr::Unary { op, expr, .. } => {
                let v = self.emit_tv(expr)?;
                Ok(match (op, v.rep) {
                    (UnaryOp::Neg, Rep::Int) if self.py && v.bits <= 63 => {
                        let bits = v.bits;
                        self.scalar(Rep::Int, &format!("ahs_i_neg({})", v.c)).with_bits(bits)
                    }
                    (UnaryOp::Neg, Rep::Int) if self.fast.is_some() => {
                        let label = self.fast.as_ref().map(|f| f.label.clone()).unwrap_or_default();
                        if let Some(f) = &mut self.fast {
                            f.jumps = true;
                        }
                        self.line(&format!("if (AHS_RARE({} == INT64_MIN)) goto {label};", v.c));
                        self.scalar(Rep::Int, &format!("-{}", v.c))
                    }
                    (UnaryOp::Neg, Rep::Int) if self.py => {
                        let mut t = TV::dynamic(self.owned(&format!("ahs_w_neg({})", v.c)));
                        t.wide = true;
                        t
                    }
                    (UnaryOp::Neg, Rep::Int) => {
                        self.scalar(Rep::Int, &format!("ahs_i_neg({})", v.c))
                    }
                    (UnaryOp::Neg, Rep::Float) => self.scalar(Rep::Float, &format!("-{}", v.c)),
                    (UnaryOp::Not, Rep::Bool | Rep::Int | Rep::Float) => {
                        let t = self.truth(&v);
                        self.scalar(Rep::Bool, &format!("!{t}"))
                    }
                    // `ahs_not` answers a Bool or stops the program.
                    (UnaryOp::Not, _) => {
                        self.scalar(Rep::Bool, &format!("ahs_not({}).u.b", v.av()))
                    }
                    (UnaryOp::Neg, rep) => {
                        let t = self.owned(&format!("ahs_neg({})", v.av()));
                        let wide = v.wide;
                        TV {
                            wide,
                            ..TV::new(
                                t,
                                if rep == Rep::Bottom {
                                    Rep::Bottom
                                } else {
                                    Rep::Dyn
                                },
                            )
                        }
                    }
                })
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
                // The result's place comes before the branches, and how it is held depends
                // on both of them: the table entry of this declaration carries that from
                // one pass to the next, as for a variable.
                let r = self.fresh("r");
                let rep = self.new_var_key(&r);
                self.declare_c(&r, rep);
                if !rep.is_scalar() {
                    self.root(&r);
                    if let Some(scope) = self.temps.last_mut() {
                        scope.push(r.clone());
                    }
                }
                let c = self.emit_cond(cond)?;
                self.line(&format!("if ({c})"));
                self.open();
                let t = self.emit_tv(then_expr)?;
                self.cond_store(&r, rep, &t);
                self.close();
                self.line("else");
                self.open();
                let e = self.emit_tv(else_expr)?;
                self.cond_store(&r, rep, &e);
                self.close();
                // Until the tables settle the result is as high as its branches so far.
                let seen = t.rep.join(e.rep);
                Ok(TV::new(
                    r,
                    if rep.is_scalar() { rep } else { seen.join(rep) },
                ))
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
                Ok(TV::dynamic("ahs_unit()"))
            }
            Expr::ListLit(items, line) => {
                let l = self.owned(&format!("ahs_list_new({})", items.len()));
                if crate::ast::is_tuple_line(*line) {
                    self.line(&format!("{l}.u.l->tuple = 1;"));
                }
                for item in items {
                    let v = self.emit_expr(item)?;
                    self.line(&format!("ahs_list_push_move({l}, ahs_q_retain({v}));"));
                }
                Ok(TV::dynamic(l))
            }
            Expr::ListComp {
                item,
                vars,
                iter,
                cond,
                ..
            } => Ok(TV::dynamic(self.emit_list_comp(
                item,
                vars,
                iter,
                cond.as_deref(),
            )?)),
            Expr::MapLit(entries, _) => {
                let m = self.owned("ahs_map_new()");
                for (k, v) in entries {
                    let kv = self.emit_expr(k)?;
                    let vv = self.emit_expr(v)?;
                    self.line(&format!("ahs_map_insert({m}, {kv}, {vv});"));
                }
                Ok(TV::dynamic(m))
            }
            Expr::Range { start, end, .. } => {
                let a = self.emit_expr(start)?;
                let b = self.emit_expr(end)?;
                Ok(TV::dynamic(self.owned(&format!("ahs_range({a}, {b})"))))
            }
            Expr::Index { target, index, .. } => {
                let t = self.emit_tv(target)?;
                let i = self.emit_tv(index)?;
                if self.calm {
                    // Nothing changes a variable before this statement has used the
                    // element, so the collection's own value serves.
                    let own = self.owned("ahs_unit()");
                    let call = if i.rep == Rep::Int {
                        format!("ahs_q_peek_index({}, {}, &{own})", t.av(), i.c)
                    } else {
                        format!("ahs_q_peek_at({}, {}, &{own})", t.av(), i.av())
                    };
                    return Ok(self.peeked(&call));
                }
                let call = if i.rep == Rep::Int {
                    format!("ahs_q_index({}, {})", t.av(), i.c)
                } else {
                    format!("ahs_index({}, {})", t.av(), i.av())
                };
                Ok(TV::dynamic(self.owned(&call)))
            }
            Expr::FieldAccess { target, field, .. } => {
                let t = self.emit_expr(target)?;
                let f = self.literal(field);
                let cache = self.field_cache();
                if self.calm {
                    let own = self.owned("ahs_unit()");
                    return Ok(self.peeked(&format!(
                        "ahs_q_peek_field({t}, {f}.u.s->data, &{cache}, &{own})"
                    )));
                }
                Ok(TV::dynamic(self.owned(&format!(
                    "ahs_q_field({t}, {f}.u.s->data, &{cache})"
                ))))
            }
            Expr::MethodCall {
                target,
                method,
                args,
                ..
            } => self.emit_method(target, method, args),
            Expr::ModelInit { name, fields, .. } => {
                Ok(TV::dynamic(self.emit_model_init(name, fields)?))
            }
            Expr::QtyLit {
                raw, dim, label, ..
            } => {
                let d = dim.0.map(|e| e.to_string()).join(", ");
                Ok(TV::dynamic(self.owned(&format!(
                    "ahs_qty_lit({}, {d}, \"{}\")",
                    c_double(*raw),
                    escape_c(label)
                ))))
            }
            Expr::Secret { .. } => Err(self.unsupported("`secret` values")),
        }
    }

    /// A value read from inside a collection without a reference of its own.
    fn peeked(&mut self, call: &str) -> TV {
        let t = self.fresh("t");
        // `(void)`: a statement of its own (`d[k]` to see that the key is there) uses it no more.
        self.line(&format!("const AV {t} = {call}; (void){t};"));
        TV {
            c: t,
            rep: Rep::Dyn,
            borrowed: true,
            bits: 64,
            acc: false,
            acc_base: 64,
            acc_res: false,
            acc_upper: None,
            nonneg: false,
            wide: false,
        }
    }

    /// A new place that remembers where one field is in the records of a model.
    fn field_cache(&mut self) -> String {
        let c = format!("fc{}", self.field_caches);
        self.field_caches += 1;
        c
    }

    /// Stores a branch's value in the result place of a conditional expression.
    fn cond_store(&mut self, r: &str, rep: Rep, v: &TV) {
        self.note_assign(r, v.rep);
        if rep.is_scalar() {
            self.line(&format!("{r} = {};", self.coerce(v, rep)));
        } else {
            self.line(&format!("{r} = ahs_q_retain({});", v.av()));
        }
    }

    fn emit_binary(&mut self, op: BinOp, left: &Expr, right: &Expr) -> Result<TV, LangError> {
        let cmp = match op {
            BinOp::Eq => Some(("EQ", "==")),
            BinOp::Ne => Some(("NE", "!=")),
            BinOp::Lt => Some(("LT", "<")),
            BinOp::Le => Some(("LE", "<=")),
            BinOp::Gt => Some(("GT", ">")),
            BinOp::Ge => Some(("GE", ">=")),
            _ => None,
        };
        if let Some((code, sym)) = cmp {
            let l = self.emit_tv(left)?;
            let r = self.emit_tv(right)?;
            self.last_bound = (r.rep == Rep::Int).then_some(r.bits);
            return Ok(match (l.rep, r.rep) {
                (Rep::Int, Rep::Int) | (Rep::Float, Rep::Float) => {
                    self.scalar(Rep::Bool, &format!("{} {sym} {}", l.c, r.c))
                }
                // An Int and a Float compare exactly, as in the runtime (`ahs_cmp_if`).
                (Rep::Int, Rep::Float) => self.scalar(
                    Rep::Bool,
                    &format!("ahs_cmp_if(AHS_{code}, {}, {})", l.c, r.c),
                ),
                (Rep::Float, Rep::Int) => self.scalar(
                    Rep::Bool,
                    &format!("ahs_cmp_fi(AHS_{code}, {}, {})", l.c, r.c),
                ),
                // `ahs_cmp` answers a Bool or stops the program.
                _ => self.scalar(
                    Rep::Bool,
                    &format!("ahs_q_cmp(AHS_{code}, {}, {})", l.av(), r.av()),
                ),
            });
        }
        // Python's `a // k`, read as `(a - ((a % k) + k) % k) / k`: one step, CPython's
        // quotient for a `Float` too (docs/DESIGN_V152.md).
        if op == BinOp::Div {
            if let Some((a, k)) = floored_div_parts(left, right) {
                let av = self.emit_tv(a)?;
                match av.rep {
                    Rep::Int => {
                        let (bits, nonneg) = (av.bits, av.nonneg);
                        return Ok(self
                            .scalar(Rep::Int, &format!("ahs_i_floordivk({}, {k})", av.c))
                            .with_bits(bits)
                            .nonneg(nonneg));
                    }
                    Rep::Float => {
                        let init = format!("ahs_d_floordiv({}, {k}.0)", av.c);
                        return Ok(self.scalar(Rep::Float, &init));
                    }
                    Rep::Bottom => {}
                    _ => {
                        let call = format!("ahs_q_floordivk({}, {k})", av.av());
                        let mut t = TV::dynamic(self.owned(&call));
                        t.wide = av.wide;
                        return Ok(t);
                    }
                }
            }
        }
        // Python's `a % b`, read as `((a % b) + b) % b`: on two whole numbers one division,
        // with the same errors (division by zero, and an overflow of `+ b`).
        if op == BinOp::Rem {
            if let Some((a, b)) = floored_rem_parts(left, right) {
                let av = self.emit_tv(a)?;
                let bv = self.emit_tv(b)?;
                if av.rep == Rep::Int && bv.rep == Rep::Int {
                    let (bits, nonneg) = (bv.bits, bv.nonneg);
                    return Ok(self
                        .scalar(Rep::Int, &format!("ahs_i_floormod({}, {})", av.c, bv.c))
                        .with_bits(bits)
                        .nonneg(nonneg));
                }
                // A `Float`: Python's remainder in one step, where `+ b` would lose the low
                // digits (docs/DESIGN_V152.md).
                if matches!(av.rep, Rep::Float | Rep::Int)
                    && matches!(bv.rep, Rep::Float | Rep::Int)
                {
                    let init = format!("ahs_d_floormod((double)({}), (double)({}))", av.c, bv.c);
                    return Ok(self.scalar(Rep::Float, &init));
                }
                if !matches!(av.rep, Rep::Bottom) && !matches!(bv.rep, Rep::Bottom) {
                    let call = format!("ahs_q_floormod({}, {})", av.av(), bv.av());
                    let mut t = TV::dynamic(self.owned(&call));
                    t.wide = av.whole() && bv.whole();
                    return Ok(t);
                }
                let r1 = self.emit_arith(BinOp::Rem, &av, &bv);
                let r2 = self.emit_arith(BinOp::Add, &r1, &bv);
                return Ok(self.emit_arith(BinOp::Rem, &r2, &bv));
            }
        }
        if !matches!(op, BinOp::And | BinOp::Or) {
            let l = self.emit_tv(left)?;
            let r = self.emit_tv(right)?;
            return Ok(self.emit_arith(op, &l, &r));
        }
        // `and` / `or` short-circuit; both operands must be conditions.
        let is_and = op == BinOp::And;
        let res = self.fresh("b");
        self.line(&format!("bool {res};"));
        self.open();
        let l = self.emit_tv(left)?;
        let t = self.truth(&l);
        self.line(&format!("{res} = {t};"));
        self.close();
        self.line(&format!("if ({}{res})", if is_and { "" } else { "!" }));
        self.open();
        let r = self.emit_tv(right)?;
        let t = self.truth(&r);
        self.line(&format!("{res} = {t};"));
        self.close();
        Ok(TV::new(res, Rep::Bool))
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
                let i = self.owned(&format!("ahs_q_retain({i})"));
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
    ) -> Result<TV, LangError> {
        let mut vals = Vec::with_capacity(args.len());
        let mut lends: Vec<Lend> = Vec::new();
        for (pos, arg) in args.iter().enumerate() {
            let lent = effects.lent.get(pos).copied().unwrap_or(false);
            if lent && is_place(arg) && !self.place_is_scalar(arg) && !self.packed_root(arg) {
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
            let v = self.emit_tv(arg)?;
            if !lent {
                self.raise_param_tv(name, pos, &v);
                let rep = self.param_rep(name, pos);
                if rep.is_scalar() {
                    vals.push(self.coerce(&v, rep));
                    continue;
                }
            }
            let own = self.owned(&format!("ahs_q_retain({})", v.av()));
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
                    self.line(&format!("ahs_q_store(&{t}, ahs_unit());"));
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
                let kept = self.owned(&format!("ahs_q_retain({now})"));
                let copy = self.owned(&format!("ahs_q_retain({now})"));
                let root = self.literal(&lend.root);
                let callee = self.literal(name);
                after.push(format!(
                    "if ({ok}ahs_lend_changed({kept}, {copy})) ahs_lend_back({place}, {kept}, {copy}, {root}.u.s->data, {callee}.u.s->data);"
                ));
                vals[lend.pos] = format!("&{copy}");
            }
        }
        let result = self.call_result(name, &vals.join(", "));
        for line in after {
            self.line(&line);
        }
        Ok(result)
    }

    /// The call `name(args)` of a program function, as a value held the way the function
    /// returns it.
    fn call_result(&mut self, name: &str, args: &str) -> TV {
        let ret = self.result_rep(name);
        let call = format!("{}({args})", fn_ident(name));
        if ret.is_scalar() {
            let bits = if self.py && ret == Rep::Int && !crate::desugar::generated_fn(name) {
                self.reps.bits_of(&bits_key_result(name))
            } else {
                64
            };
            self.scalar(ret, &call).with_bits(bits)
        } else {
            TV::new(self.owned(&call), ret)
        }
    }

    fn emit_args(&mut self, args: &[Expr]) -> Result<Vec<String>, LangError> {
        let mut vals = Vec::with_capacity(args.len());
        for a in args {
            vals.push(self.emit_expr(a)?);
        }
        Ok(vals)
    }

    /// A call of a program function.
    fn emit_user_call(&mut self, name: &str, args: &[Expr]) -> Result<TV, LangError> {
        if let Some(effects) = self.effects.get(name).filter(|e| e.lends_any()).cloned() {
            return self.emit_lending_call(name, args, &effects);
        }
        let mut vals = Vec::with_capacity(args.len());
        let own: Vec<String> = if self.py && self.cur_fn.as_deref() == Some(name) {
            self.program
                .functions
                .iter()
                .find(|f| f.name == name)
                .map(|f| f.params.iter().map(|p| p.name.clone()).collect())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        for (i, a) in args.iter().enumerate() {
            // `f(n - 1)` inside `f`: the parameter moves by `1` at each call, and calls go
            // no deeper than a loop goes round (docs/DESIGN_V186.md).
            let before = self.acc_name.take();
            if let Some(p) = own.get(i) {
                if matches!(a, Expr::Binary { op: BinOp::Add | BinOp::Sub, left, right, .. }
                    if matches!(&**left, Expr::Var(n, _) if n == p)
                        || matches!(&**right, Expr::Var(n, _) if n == p))
                {
                    self.acc_name = Some(p.clone());
                }
            }
            let v = self.emit_tv(a);
            self.acc_name = before;
            let v = v?;
            self.raise_param_tv(name, i, &v);
            let rep = self.param_rep(name, i);
            vals.push(self.coerce(&v, rep));
        }
        Ok(self.call_result(name, &vals.join(", ")))
    }

    fn emit_call(&mut self, name: &str, args: &[Expr]) -> Result<TV, LangError> {
        // `a + b` in a program whose classes take `+` is `__py_o_add(a, b)`; two numbers add
        // as numbers, with no call (docs/DESIGN_V205.md).
        if let (Some(op), [a, b]) = (number_operator(name), args) {
            let numeric = |r: Option<Rep>| matches!(r, Some(Rep::Int | Rep::Float | Rep::Dyn));
            if self.user_fns.contains(name)
                && numeric(self.number_rep(a))
                && numeric(self.number_rep(b))
            {
                let x = self.emit_tv(a)?;
                let y = self.emit_tv(b)?;
                return Ok(self.emit_arith(op, &x, &y));
            }
        }
        if let ("len", [Expr::Var(v, _)]) = (name, args) {
            if self.packed.contains(v) && !self.user_fns.contains(name) {
                self.packed_bound(v);
                return Ok(TV::new(format!("(int64_t)pk_{}_n", c_safe(v)), Rep::Int).nonneg(true));
            }
        }
        // `{k: v for ...}`, which the parser writes `__py_dict([[k, v] for ...])`: no pairs.
        if let (
            crate::habit_calls::DICT_FN,
            [Expr::ListComp {
                item,
                vars,
                iter,
                cond,
                ..
            }],
        ) = (name, args)
        {
            if matches!(&**item, Expr::ListLit(pair, _) if pair.len() == 2) {
                self.comp_into_map = true;
                let out = self.emit_list_comp(item, vars, iter, cond.as_deref())?;
                return Ok(TV::dynamic(out));
            }
        }
        // `sorted(xs, key=f)`, `max(xs, key=f)`, `min(xs, key=f)`: the pairs `[f(x), x]` of
        // the comprehension go into one flat list, with no list for each pair.
        if let (
            stdlib::BY_FN | stdlib::MAXBY_FN | stdlib::MINBY_FN,
            [Expr::ListComp {
                item,
                vars,
                iter,
                cond,
                ..
            }],
        ) = (name, args)
        {
            if let (Expr::ListLit(pair, _), false) = (&**item, self.user_fns.contains(name)) {
                if pair.len() == 2 {
                    let w = match &pair[0] {
                        Expr::ListLit(row, _) if (1..=8).contains(&row.len()) => row.len(),
                        _ => 0,
                    };
                    self.comp_into_flat = Some(w);
                    let flat = self.emit_list_comp(item, vars, iter, cond.as_deref())?;
                    let call = match name {
                        stdlib::BY_FN => format!("ahs_by_rows({flat}, {w})"),
                        stdlib::MAXBY_FN => format!("ahs_best_by_rows({flat}, {w}, 0)"),
                        _ => format!("ahs_best_by_rows({flat}, {w}, 1)"),
                    };
                    return Ok(TV::dynamic(self.owned(&call)));
                }
            }
        }
        // `all(x for x in xs)`, `any(...)`: a loop that stops at the first element that
        // settles the answer (docs/DESIGN_V196.md).
        if let (
            crate::parser::ALL_GEN | crate::parser::ANY_GEN,
            [Expr::ListComp {
                item,
                vars,
                iter,
                cond,
                ..
            }],
        ) = (name, args)
        {
            self.comp_settle = Some(name == crate::parser::ALL_GEN);
            let out = self.emit_list_comp(item, vars, iter, cond.as_deref())?;
            return Ok(TV::dynamic(out));
        }
        let is_user = self.user_fns.contains(name);
        if !is_user {
            if let Some(model) = self.models.get(name) {
                let order: Vec<String> = model.fields.iter().map(|f| f.name.clone()).collect();
                let named = crate::checker::positional_fields(name, &order, args)?;
                return Ok(TV::dynamic(self.emit_model_init(name, &named)?));
            }
        }
        if name == stdlib::UNPACK_FN && !is_user {
            let v = self.emit_expr(&args[0])?;
            let width = match &args[1] {
                Expr::IntLit(n, _) => *n,
                _ => return Err(self.unsupported("`__unpack` with a computed width")),
            };
            return Ok(TV::dynamic(
                self.owned(&format!("ahs_f_unpack({v}, {width}LL)")),
            ));
        }
        // `random.random()` and a draw below a bound: plain C numbers.
        if name == crate::pyrt::RANDOM_FN && !is_user && args.is_empty() {
            return Ok(TV::new("ahs_py_rnd_random()", Rep::Float));
        }
        // A built program asks `__py_caught` as written (docs/DESIGN_V131.md): its
        // arguments are a name and two texts, so nothing is left out.
        if name == crate::pyrt::CATCHQ_FN && !is_user {
            return Ok(TV::new("2LL", Rep::Int).with_bits(2));
        }
        if name == crate::pyrt::BELOW_FN && !is_user && args.len() == 1 {
            let n = self.emit_tv(&args[0])?;
            let bits = if n.rep == Rep::Int { n.bits } else { 64 };
            let c = if n.rep == Rep::Int {
                format!("ahs_py_rnd_below_i({})", n.c)
            } else {
                format!("ahs_py_rnd_below({})", n.av())
            };
            return Ok(TV::new(c, Rep::Int).with_bits(bits));
        }
        // `format(x, spec)` and `"%.1f" % x` of Python's library: straight to the runtime,
        // without a list of the two arguments.
        if name == crate::pysys::LIB_FN && !is_user {
            if let (Some(Expr::StrLit(op, _)), Some(Expr::ListLit(two, _))) =
                (args.first(), args.get(1))
            {
                if two.len() == 2 && (op == "fmt" || op == "percent") {
                    let v = self.emit_expr(&two[0])?;
                    let spec = self.emit_expr(&two[1])?;
                    let f = if op == "fmt" {
                        "ahs_py_fmt"
                    } else {
                        "ahs_py_percent"
                    };
                    return Ok(TV::dynamic(self.owned(&format!("{f}({v}, {spec})"))));
                }
                // `random.random()` and a draw below a bound: plain C numbers.
                if two.is_empty() && op == "rnd_random" {
                    return Ok(TV::new("ahs_py_rnd_random()", Rep::Float));
                }
                if two.len() == 1 && op == "rnd_below" {
                    let n = self.emit_tv(&two[0])?;
                    let bits = if n.rep == Rep::Int { n.bits } else { 64 };
                    let c = if n.rep == Rep::Int {
                        format!("ahs_py_rnd_below_i({})", n.c)
                    } else {
                        format!("ahs_py_rnd_below({})", n.av())
                    };
                    return Ok(TV::new(c, Rep::Int).with_bits(bits));
                }
            }
        }
        if is_user {
            if let Some(at) = self.par_loops.iter().rposition(|lp| lp.name == name) {
                return self.emit_par_loop_call(at, name, args);
            }
            return self.emit_user_call(name, args);
        }
        // Two calls of a function that calls itself, side by side (docs/DESIGN_V184.md).
        if name == crate::par::PAR_FORK_TRY {
            return Ok(self.emit_fork_try(args));
        }
        if name == crate::par::PAR_FORK {
            return self.emit_fork(args);
        }
        let tvs = {
            let mut tvs = Vec::with_capacity(args.len());
            for a in args {
                tvs.push(self.emit_tv(a)?);
            }
            tvs
        };
        if let Some(v) = self.emit_scalar_builtin(name, &tvs) {
            return Ok(v);
        }
        let vals: Vec<String> = tvs.iter().map(TV::av).collect();
        let joined = vals.join(", ");
        let call = match (name, vals.len()) {
            ("any", 1) => format!("ahs_f_any_all({joined}, 0)"),
            ("all", 1) => format!("ahs_f_any_all({joined}, 1)"),
            ("gcd", 2) => format!("ahs_f_gcd_lcm({joined}, 0)"),
            ("round", 1) => format!("ahs_f_whole({joined}, 0)"),
            ("floor", 1) => format!("ahs_f_whole({joined}, 1)"),
            ("ceil", 1) => format!("ahs_f_whole({joined}, 2)"),
            ("round", 2) => format!("ahs_f_round_places({joined})"),
            ("log", 2) => format!("ahs_f_log_base({joined})"),
            ("pow" | stdlib::POW_FN, 2) => format!("ahs_f_pow({joined})"),
            ("pow", 3) => format!("ahs_f_pow_mod({joined})"),
            ("fmt" | stdlib::FMT_FN, 2) => format!("ahs_f_fmt({joined})"),
            (crate::pyrt::FMT_FN, 2) => format!("ahs_py_fmt({joined})"),
            (crate::pyrt::PCT_FN, 2) => format!("ahs_py_percent({joined})"),
            (stdlib::BY_FN, 1) => format!("ahs_f_by({joined})"),
            (stdlib::CONTRACT_FN, 4) => format!("ahs_f_contract({joined})"),
            // Only `ahsare test` weaves it, and that command runs on the interpreter.
            (stdlib::FUEL_FN, 0) => "ahs_unit()".to_string(),
            (stdlib::INT_LIST_FN, 1) => format!("ahs_f_int_list({joined})"),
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
        Ok(TV::dynamic(self.owned(&call)))
    }

    /// Built-ins whose result is a plain scalar for the arguments at hand. Each line gives
    /// what the runtime function of the same name gives for those kinds of argument.
    fn emit_scalar_builtin(&mut self, name: &str, args: &[TV]) -> Option<TV> {
        let reps: Vec<Rep> = args.iter().map(|a| a.rep).collect();
        match (name, reps.as_slice()) {
            // `ahs_f_len`, `ahs_f_int` and `ahs_f_float` answer an Int, an Int and a Float,
            // or stop the program.
            ("len", [_]) => Some(
                self.scalar(Rep::Int, &format!("ahs_f_len({}).u.i", args[0].av()))
                    .with_bits(40)
                    .nonneg(true),
            ),
            ("int", [Rep::Int]) | ("float", [Rep::Float]) => Some(args[0].clone()),
            ("int", [Rep::Dyn | Rep::Float]) if self.py => None,
            ("int", [Rep::Dyn | Rep::Float | Rep::Bool]) => {
                Some(self.scalar(Rep::Int, &format!("ahs_f_int({}).u.i", args[0].av())))
            }
            ("float", [Rep::Dyn]) => {
                Some(self.scalar(Rep::Float, &format!("ahs_f_float({}).u.f", args[0].av())))
            }
            ("float", [Rep::Int]) => {
                Some(self.scalar(Rep::Float, &format!("(double)({})", args[0].c)))
            }
            ("abs", [Rep::Int]) if self.py && args[0].bits <= 63 => {
                let bits = args[0].bits;
                Some(self.scalar(Rep::Int, &format!("ahs_i_abs({})", args[0].c)).with_bits(bits))
            }
            ("abs", [Rep::Int]) if self.py => {
                Some(TV::dynamic(self.owned(&format!("ahs_w_abs({})", args[0].c))))
            }
            ("abs", [Rep::Int]) => {
                Some(self.scalar(Rep::Int, &format!("ahs_i_abs({})", args[0].c)))
            }
            ("abs", [Rep::Float]) => Some(self.scalar(Rep::Float, &format!("fabs({})", args[0].c))),
            ("min", [Rep::Int, Rep::Int]) => Some(
                self.scalar(
                    Rep::Int,
                    &format!("({a} <= {b} ? {a} : {b})", a = args[0].c, b = args[1].c),
                )
                .with_bits(args[0].bits.max(args[1].bits)),
            ),
            ("max", [Rep::Int, Rep::Int]) => Some(
                self.scalar(
                    Rep::Int,
                    &format!("({a} >= {b} ? {a} : {b})", a = args[0].c, b = args[1].c),
                )
                .with_bits(args[0].bits.max(args[1].bits)),
            ),
            // Whether both counts of a `while` are whole numbers (docs/DESIGN_V179.md).
            (crate::par::PAR_INTS, [_, _]) => {
                let tests: Vec<String> = args
                    .iter()
                    .map(|a| match a.rep {
                        Rep::Int => "1".to_string(),
                        Rep::Dyn => format!("({}.tag == AT_INT)", a.av()),
                        _ => "0".to_string(),
                    })
                    .collect();
                Some(self.scalar(Rep::Bool, &format!("({})", tests.join(" && "))))
            }
            ("even", [Rep::Int]) => {
                Some(self.scalar(Rep::Bool, &format!("({} % 2 == 0)", args[0].c)))
            }
            ("odd", [Rep::Int]) => {
                Some(self.scalar(Rep::Bool, &format!("({} % 2 != 0)", args[0].c)))
            }
            _ => None,
        }
    }

    fn emit_method(&mut self, target: &Expr, method: &str, args: &[Expr]) -> Result<TV, LangError> {
        if stdlib::is_mutating_list_method(method) {
            // The statement is never calm here, so every argument has a reference of its own.
            let before = self.temps.last().map_or(0, Vec::len);
            let vals = self.emit_args(args)?;
            // The references taken on the way to the arguments (`ys.push(ys[i - 1] + 2)`
            // holds `ys` while it reads it) are let go before the change: a list still held
            // by one of them would be copied whole on every call.
            self.drop_temps_since(before, &vals);
            let slot = if is_place(target) && !self.packed_root(target) {
                self.emit_place(target)?
            } else {
                let t = self.emit_expr(target)?;
                let own = self.owned(&format!("ahs_q_retain({t})"));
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
                (stdlib::HEAP_PUSH, 1) => format!("ahs_mm_heappush({slot}, {})", vals[0]),
                (stdlib::HEAP_POP, 0) => format!("ahs_mm_heappop({slot})"),
                (stdlib::CLEAR, 0) => format!("ahs_mm_clear({slot})"),
                (stdlib::MERGE, 1) => format!("ahs_mm_merge({slot}, {}, 0)", vals[0]),
                (stdlib::ASSIGN, 1) => format!("ahs_mm_merge({slot}, {}, 1)", vals[0]),
                _ => {
                    return Err(LangError::RuntimeError(format!(
                        "Method `.{method}()` expects a different number of arguments"
                    )))
                }
            };
            return Ok(TV::dynamic(self.owned(&call)));
        }
        let t = self.emit_expr(target)?;
        let vals = self.emit_args(args)?;
        if method == "len" && vals.is_empty() {
            // `ahs_m_len` answers an Int or stops the program.
            return Ok(self
                .scalar(Rep::Int, &format!("ahs_m_len({t}).u.i"))
                .with_bits(40)
                .nonneg(true));
        }
        let mut all = vec![t.clone()];
        all.extend(vals.iter().cloned());
        let joined = all.join(", ");
        let func = match (method, vals.len()) {
            ("keys" | "values" | "items" | "chars" | "upper" | "lower" | "trim" | "lines", 0) => {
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
                return Ok(TV::dynamic(format!(
                    "(ahs_no_method({t}, {lit}.u.s->data), ahs_unit())"
                )));
            }
        };
        Ok(TV::dynamic(self.owned(&format!("{func}({joined})"))))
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
        if let Expr::Range { start, end, .. } = iter {
            return self.emit_range_comp(item, vars, start, end, cond);
        }
        let into_map = std::mem::take(&mut self.comp_into_map);
        let into_flat = self.comp_into_flat.take();
        let settle = self.comp_settle.take();
        let out = self.owned(match (settle, into_map) {
            (Some(_), _) => "ahs_bool(false)",
            (None, true) => "ahs_map_new()",
            (None, false) => "ahs_list_new(0)",
        });
        let stop = self.settle_flag(settle);
        let src = self.emit_expr(iter)?;
        let it = self.owned(&format!("ahs_iter({src})"));
        self.line(&format!(
            "if ({it}.u.l->len > AHS_MAX_LOOP_ITERATIONS) ahs_loop_limit();"
        ));
        let par = if into_map || into_flat.is_some() || settle.is_some() {
            None
        } else {
            self.par_site(item, vars, cond)
        };
        if let Some(site) = &par {
            let n = format!("{it}.u.l->len");
            self.emit_par_comp(site, &out, &n, ParElems::List(&it))?;
        }
        let k = self.fresh("k");
        self.line(&format!(
            "for (size_t {k} = 0; {k} < {it}.u.l->len{}; {k}++) {{",
            stop.as_ref().map_or(String::new(), |f| format!(" && !{f}"))
        ));
        self.indent += 1;
        self.push_frame();
        self.temps.push(Vec::new());
        if vars.len() == 1 {
            let c = self.declare_local(&vars[0]);
            self.note_assign(&c, Rep::Dyn);
            self.line(&format!("{c} = ahs_q_retain({it}.u.l->items[{k}]);"));
        } else {
            let u = self.owned(&format!(
                "ahs_f_unpack({it}.u.l->items[{k}], {}LL)",
                vars.len()
            ));
            for (i, name) in vars.iter().enumerate() {
                let c = self.declare_local(name);
                self.note_assign(&c, Rep::Dyn);
                self.line(&format!("{c} = ahs_q_retain({u}.u.l->items[{i}]);"));
            }
        }
        let keep = self.fresh("c");
        self.line(&format!("bool {keep} = true;"));
        if let Some(cond) = cond {
            self.open();
            let v = self.emit_tv(cond)?;
            let t = self.truth(&v);
            self.line(&format!("{keep} = {t};"));
            self.close();
        }
        self.line(&format!("if ({keep})"));
        self.open();
        self.emit_comp_step(item, &out, (into_map, into_flat), settle, stop.as_deref())?;
        self.close();
        // The names come after the unpacked item (rooted first), so they leave first.
        self.pop_frame();
        if let Some(temps) = self.temps.pop() {
            for t in temps.iter().rev() {
                self.release_slot(t);
            }
        }
        self.indent -= 1;
        self.line("}");
        if par.is_some() {
            self.indent -= 1;
            self.line("}");
        }
        self.settle_end(&out, settle, stop.as_deref());
        Ok(out)
    }
}

impl<'p> Emitter<'p> {
    /// `[item for v in a..b if cond]` without the list of the range: the loop counts from `a`
    /// to `b` with an Int variable. The checks `ahs_range` and the general comprehension
    /// make come first, in their order (`ahs_q_range_len`).
    fn emit_range_comp(
        &mut self,
        item: &Expr,
        vars: &[String],
        start: &Expr,
        end: &Expr,
        cond: Option<&Expr>,
    ) -> Result<String, LangError> {
        let into_map = std::mem::take(&mut self.comp_into_map);
        let into_flat = self.comp_into_flat.take();
        let settle = self.comp_settle.take();
        let out = self.owned(match (settle, into_map) {
            (Some(_), _) => "ahs_bool(false)",
            (None, true) => "ahs_map_new()",
            (None, false) => "ahs_list_new(0)",
        });
        let stop = self.settle_flag(settle);
        let a = self.emit_tv(start)?;
        let b = self.emit_tv(end)?;
        let (s, e) = (self.fresh("s"), self.fresh("e"));
        self.line(&format!("const int64_t {s} = {};", self.range_bound(&a)));
        self.line(&format!("const int64_t {e} = {};", self.range_bound(&b)));
        let n = self.fresh("n");
        self.line(&format!("const size_t {n} = ahs_q_range_len({s}, {e});"));
        if cond.is_none() && !into_map && settle.is_none() {
            let room = match into_flat {
                Some(w) => format!("{} * {n}", w.max(1) + 1),
                None => n.clone(),
            };
            self.line(&format!("ahs_q_list_reserve({out}, {room});"));
        } else {
            self.line(&format!("(void){n};"));
        }
        let par = if into_map || into_flat.is_some() || settle.is_some() {
            None
        } else {
            self.par_site(item, vars, cond)
        };
        if let Some(site) = &par {
            self.par_range_bits = range_var_bits(&a, &b);
            let r = self.emit_par_comp(site, &out, &n, ParElems::Range(&s));
            self.par_range_bits = 64;
            r?;
        }
        let k = self.fresh("k");
        self.line(&format!(
            "for (int64_t {k} = {s}; {k} < {e}{}; {k}++) {{",
            stop.as_ref().map_or(String::new(), |f| format!(" && !{f}"))
        ));
        self.indent += 1;
        self.push_frame();
        self.temps.push(Vec::new());
        if vars.len() == 1 {
            let c = self.declare_local(&vars[0]);
            let bits = range_var_bits(&a, &b);
            let nonneg = a.rep == Rep::Int && a.nonneg;
            self.assign_var(&c, &TV::new(k, Rep::Int).with_bits(bits).nonneg(nonneg));
        } else {
            // An Int cannot be unpacked: the runtime says so.
            let u = self.owned(&format!("ahs_f_unpack(ahs_int({k}), {}LL)", vars.len()));
            for (i, name) in vars.iter().enumerate() {
                let c = self.declare_local(name);
                self.note_assign(&c, Rep::Dyn);
                self.line(&format!("{c} = ahs_q_retain({u}.u.l->items[{i}]);"));
            }
        }
        let keep = self.fresh("c");
        self.line(&format!("bool {keep} = true;"));
        if let Some(cond) = cond {
            self.open();
            let v = self.emit_tv(cond)?;
            let t = self.truth(&v);
            self.line(&format!("{keep} = {t};"));
            self.close();
        }
        self.line(&format!("if ({keep})"));
        self.open();
        self.emit_comp_step(item, &out, (into_map, into_flat), settle, stop.as_deref())?;
        self.close();
        // The names come after the unpacked item (rooted first), so they leave first.
        self.pop_frame();
        if let Some(temps) = self.temps.pop() {
            for t in temps.iter().rev() {
                self.release_slot(t);
            }
        }
        self.indent -= 1;
        self.line("}");
        if par.is_some() {
            self.indent -= 1;
            self.line("}");
        }
        self.settle_end(&out, settle, stop.as_deref());
        Ok(out)
    }
}

impl<'p> Emitter<'p> {
    /// One element of a comprehension into `out`: pushed onto the list, or with `into_map`
    /// the pair `[k, v]` stored as `m[k] = v` stores it.
    /// The flag that ends a settling comprehension's loop (`comp_settle`).
    fn settle_flag(&mut self, settle: Option<bool>) -> Option<String> {
        settle.map(|_| {
            let stop = self.fresh("stop");
            self.line(&format!("bool {stop} = false;"));
            stop
        })
    }

    /// A settling comprehension's answer, once its loop is over.
    fn settle_end(&mut self, out: &str, settle: Option<bool>, stop: Option<&str>) {
        if let (Some(all), Some(stop)) = (settle, stop) {
            self.line(&format!("{out} = ahs_bool({stop} ? {} : {all});", !all));
        }
    }

    /// The element of a comprehension: as [`Self::emit_comp_item`] puts it, or for `all`
    /// and `any` tested, the loop ending at the first that settles the answer.
    fn emit_comp_step(
        &mut self,
        item: &Expr,
        out: &str,
        (into_map, into_flat): (bool, Option<usize>),
        settle: Option<bool>,
        stop: Option<&str>,
    ) -> Result<(), LangError> {
        let (Some(all), Some(stop)) = (settle, stop) else {
            return self.emit_comp_item(item, out, into_map, into_flat);
        };
        let v = self.emit_tv(item)?;
        let t = self.truth(&v);
        let not = if all { "!" } else { "" };
        self.line(&format!("if ({not}({t})) {stop} = true;"));
        Ok(())
    }

    fn emit_comp_item(
        &mut self,
        item: &Expr,
        out: &str,
        into_map: bool,
        into_flat: Option<usize>,
    ) -> Result<(), LangError> {
        if let (true, Expr::ListLit(pair, _)) = (into_map, item) {
            let k = self.emit_expr(&pair[0])?;
            let v = self.emit_expr(&pair[1])?;
            self.line(&format!("ahs_map_insert({out}, {k}, {v});"));
            return Ok(());
        }
        if let (Some(w), Expr::ListLit(pair, _)) = (into_flat, item) {
            if let (true, Expr::ListLit(row, _)) = (w > 0, &pair[0]) {
                for part in row {
                    let k = self.emit_tv(part)?;
                    self.line(&format!("ahs_q_push_move({out}, ahs_q_retain({}));", k.av()));
                }
                let v = self.emit_tv(&pair[1])?;
                self.line(&format!("ahs_q_push_move({out}, ahs_q_retain({}));", v.av()));
                return Ok(());
            }
            let k = self.emit_tv(&pair[0])?;
            let v = self.emit_tv(&pair[1])?;
            self.line(&format!("ahs_q_push_move({out}, ahs_q_retain({}));", k.av()));
            self.line(&format!("ahs_q_push_move({out}, ahs_q_retain({}));", v.av()));
            return Ok(());
        }
        let v = self.emit_tv(item)?;
        self.line(&format!(
            "ahs_q_push_move({out}, ahs_q_retain({}));",
            v.av()
        ));
        Ok(())
    }
}

/// Script lists of `True` and `False` held as bytes (docs/DESIGN_V199.md).
impl<'p> Emitter<'p> {
    /// How `e` is held when that is a plain number known before emitting it: a literal, a
    /// name held as a number, or `+`, `-`, `*` and `-x` of such values.
    fn number_rep(&self, e: &Expr) -> Option<Rep> {
        match e {
            Expr::IntLit(..) => Some(Rep::Int),
            Expr::FloatLit(..) => Some(Rep::Float),
            Expr::Var(name, _) => {
                // Nothing given yet (an early pass): taken as a number, as the passes
                // take every name until a value says otherwise.
                let c = self.lookup(name).ok()?;
                // A whole number held as a value, read as a number inside the fast form.
                if self.fast.as_ref().is_some_and(|f| f.names.contains(&c)) {
                    return Some(Rep::Int);
                }
                match self.var_rep(&c) {
                    Rep::Bottom => Some(Rep::Int),
                    rep @ (Rep::Int | Rep::Float) => Some(rep),
                    // A value that is only ever a whole number (docs/DESIGN_V183.md).
                    Rep::Dyn if self.var_wide(&c) => Some(Rep::Dyn),
                    _ => None,
                }
            }
            Expr::Unary {
                op: UnaryOp::Neg,
                expr,
                ..
            } => self.number_rep(expr),
            Expr::Binary {
                op: BinOp::Add | BinOp::Sub | BinOp::Mul,
                left,
                right,
                ..
            } => Some(number_join(self.number_rep(left)?, self.number_rep(right)?)),
            Expr::Call { name, args, .. } if number_operator(name).is_some() => {
                match args.as_slice() {
                    [a, b] => Some(number_join(self.number_rep(a)?, self.number_rep(b)?)),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Whether the place `e` stands in a byte list (`xs[i]`, whose root is one).
    fn packed_root(&self, e: &Expr) -> bool {
        match e {
            Expr::Var(v, _) => self.packed.contains(v),
            Expr::Index { target, .. } | Expr::FieldAccess { target, .. } => self.packed_root(target),
            _ => false,
        }
    }

    /// Inside a function, the check that the script has bound the list (`lookup_bound`).
    fn packed_bound(&mut self, name: &str) {
        let local = self.frames.iter().any(|f| f.vars.contains_key(name));
        if self.in_function && !local {
            if let Some(flag) = self.script_flags.get(name).cloned() {
                let lit = self.literal(name);
                self.line(&format!("if (!{flag}) ahs_unknown_symbol({lit}.u.s->data);"));
            }
        }
    }

    /// The position `index` names in the list `name`, checked as a list's index is.
    fn packed_at(&mut self, name: &str, index: &Expr, write: bool) -> Result<String, LangError> {
        let i = self.emit_tv(index)?;
        let n = c_safe(name);
        let w = i32::from(write);
        let at = self.fresh("at");
        if i.rep == Rep::Int {
            self.line(&format!("const size_t {at} = ahs_pk_at({}, pk_{n}_n, {w});", i.c));
        } else {
            self.line(&format!("const size_t {at} = ahs_pk_at_v({}, pk_{n}_n, {w});", i.av()));
        }
        Ok(at)
    }

    /// `xs[i]` of a byte list: a `Bool`.
    fn emit_packed_read(&mut self, expr: &Expr) -> Result<Option<TV>, LangError> {
        let Expr::Index { target, index, .. } = expr else {
            return Ok(None);
        };
        let Expr::Var(v, _) = &**target else {
            return Ok(None);
        };
        if !self.packed.contains(v) {
            return Ok(None);
        }
        self.packed_bound(v);
        let at = self.packed_at(v, index, false)?;
        let b = self.fresh("b");
        self.line(&format!("const bool {b} = pk_{}[{at}] != 0;", c_safe(v)));
        Ok(Some(TV::new(b, Rep::Bool)))
    }

    /// `xs = [True for i in range(n)]`, `xs = [False] * n` and `xs[i] = v` of a byte list.
    fn emit_packed_stmt(&mut self, stmt: &Stmt) -> Result<bool, LangError> {
        match stmt {
            Stmt::Let { name, value, .. } | Stmt::Assign { name, value, .. }
                if self.packed.contains(name) =>
            {
                let n = c_safe(name);
                self.open();
                match bool_fill(value) {
                    Some(BoolFill::Range { value: b, start, end }) => {
                        let a = self.emit_tv(start)?;
                        let e = self.emit_tv(end)?;
                        let len = self.fresh("n");
                        self.line(&format!(
                            "const size_t {len} = ahs_q_range_len({}, {});",
                            self.range_bound(&a),
                            self.range_bound(&e)
                        ));
                        self.line(&format!("ahs_pk_fill(&pk_{n}, &pk_{n}_n, {len}, {});", i32::from(b)));
                    }
                    Some(BoolFill::Repeat { value: b, count }) => {
                        let c = self.emit_tv(count)?;
                        if c.rep == Rep::Int {
                            self.line(&format!(
                                "ahs_pk_fill(&pk_{n}, &pk_{n}_n, ahs_pk_count({}), {});",
                                c.c,
                                i32::from(b)
                            ));
                        } else {
                            // Python's own rules for the count: the list as it would be.
                            let v = self.emit_tv(value)?;
                            self.line(&format!("ahs_pk_from(&pk_{n}, &pk_{n}_n, {});", v.av()));
                        }
                    }
                    None => unreachable!("packed_bool_names takes only fills"),
                }
                self.close();
                if let Some(flag) = self.script_flags.get(name).cloned() {
                    self.line(&format!("{flag} = true;"));
                }
                Ok(true)
            }
            Stmt::IndexAssign {
                target,
                index,
                op: None,
                value,
                ..
            } if matches!(target, Expr::Var(v, _) if self.packed.contains(v)) => {
                let Expr::Var(name, _) = target else {
                    unreachable!("matched above")
                };
                self.open();
                let v = self.emit_tv(value)?;
                let b = self.truth(&v);
                let bv = self.fresh("b");
                self.line(&format!("const bool {bv} = {b};"));
                self.packed_bound(name);
                let at = self.packed_at(name, index, true)?;
                self.line(&format!("pk_{}[{at}] = {bv};", c_safe(name)));
                self.close();
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// `for x in xs:` over a byte list: `x` a `Bool`. Nothing gives `xs` another list while
    /// the loop runs (`packed_bool_names`).
    fn emit_packed_for(&mut self, var: &str, name: &str, body: &[Stmt]) -> Result<(), LangError> {
        let n = c_safe(name);
        self.line("{");
        self.indent += 1;
        self.push_frame();
        self.packed_bound(name);
        let k = self.fresh("k");
        self.line(&format!("for (size_t {k} = 0; {k} < pk_{n}_n; {k}++) {{"));
        self.indent += 1;
        self.line(&format!("if ({k} >= AHS_MAX_LOOP_ITERATIONS) ahs_loop_limit();"));
        self.loop_stack.push((self.frames.len(), self.try_stack.len()));
        self.push_frame();
        let c = self.declare_local(var);
        self.assign_var(&c, &TV::new(format!("(pk_{n}[{k}] != 0)"), Rep::Bool));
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
}

/// The operator behind one of `habit_ops`'s functions for `+`, `-` and `*`.
fn number_operator(name: &str) -> Option<BinOp> {
    match name {
        "__py_o_add" => Some(BinOp::Add),
        "__py_o_sub" => Some(BinOp::Sub),
        "__py_o_mul" => Some(BinOp::Mul),
        _ => None,
    }
}

/// How the result of `+`, `-` or `*` of two numbers held so is held, for `number_rep`: a
/// whole-number value (`Dyn`) stays one with a whole number, and is a `Float` with a `Float`.
fn number_join(a: Rep, b: Rep) -> Rep {
    match (a, b) {
        (Rep::Int, Rep::Int) => Rep::Int,
        (Rep::Float, _) | (_, Rep::Float) => Rep::Float,
        _ => Rep::Dyn,
    }
}

/// What a byte list is made from.
enum BoolFill<'e> {
    /// `[b for i in range(s, e)]`
    Range { value: bool, start: &'e Expr, end: &'e Expr },
    /// `[b] * n`
    Repeat { value: bool, count: &'e Expr },
}

fn bool_fill(e: &Expr) -> Option<BoolFill<'_>> {
    match e {
        Expr::ListComp {
            item,
            vars,
            iter,
            cond: None,
            ..
        } if vars.len() == 1 => match (&**item, &**iter) {
            (Expr::BoolLit(b, _), Expr::Range { start, end, .. }) => Some(BoolFill::Range {
                value: *b,
                start,
                end,
            }),
            _ => None,
        },
        Expr::Binary {
            op: BinOp::Mul,
            left,
            right,
            ..
        } => match (&**left, &**right) {
            (Expr::ListLit(items, line), count) | (count, Expr::ListLit(items, line))
                if !crate::ast::is_tuple_line(*line) =>
            {
                match items.as_slice() {
                    [Expr::BoolLit(b, _)] => Some(BoolFill::Repeat { value: *b, count }),
                    _ => None,
                }
            }
            _ => None,
        },
        _ => None,
    }
}

/// Script names that can be held as bytes: every value given them is a fill of `True` or
/// `False` given at the script's top level, and every use reads or sets an element with a
/// value that is `True` or `False`, takes `len`, or walks it with `for`. No function gives
/// them a value or has a name of that spelling; none of `par`'s functions reads them.
fn packed_bool_names(program: &Program) -> HashSet<String> {
    let declared: HashSet<&str> = program.globals.iter().map(|g| g.name.as_str()).collect();
    let mut names: HashSet<String> = program
        .top_stmts
        .iter()
        .filter_map(|s| match s {
            Stmt::Let { name, value, .. } | Stmt::Assign { name, value, .. }
                if bool_fill(value).is_some() && !declared.contains(name.as_str()) =>
            {
                Some(name.clone())
            }
            _ => None,
        })
        .collect();
    // Anything else that gives a value under the name.
    let mut gone: HashSet<String> = HashSet::new();
    for s in &program.top_stmts {
        if let Stmt::Let { name, value, .. } | Stmt::Assign { name, value, .. } = s {
            if bool_fill(value).is_none() {
                gone.insert(name.clone());
            }
        }
        for b in stmt_blocks(s) {
            names_set(b, &mut gone);
        }
    }
    for f in &program.functions {
        for p in &f.params {
            gone.insert(p.name.clone());
        }
        names_set(&f.body, &mut gone);
        if f.name.starts_with("__par") {
            stmts_names_read(&f.body, &mut gone);
        }
    }
    names.retain(|n| !gone.contains(n));
    // Every use is one of the allowed ones; reads count as `True`/`False` values only for
    // names that stay.
    loop {
        let before = names.len();
        let snapshot = names.clone();
        names.retain(|x| {
            let mut ok = true;
            let mut seen = 0usize;
            let mut allowed = 0usize;
            let mut visit = |stmts: &[Stmt]| {
                uses_in_stmts(stmts, x, &snapshot, &mut seen, &mut allowed, &mut ok)
            };
            visit(&program.top_stmts);
            for f in &program.functions {
                visit(&f.body);
            }
            for g in &program.globals {
                count_uses(&g.init, x, &mut seen, &mut allowed, &mut ok);
            }
            ok && seen == allowed
        });
        if names.len() == before {
            break;
        }
    }
    names
}

/// The names `stmts` give values to, at any depth.
fn names_set(stmts: &[Stmt], out: &mut HashSet<String>) {
    for s in stmts {
        match s {
            Stmt::Let { name, .. } | Stmt::Assign { name, .. } | Stmt::CompoundAssign { name, .. } => {
                out.insert(name.clone());
            }
            Stmt::For { var, .. } => {
                out.insert(var.clone());
            }
            Stmt::Try { err_name: Some(n), .. } => {
                out.insert(n.clone());
            }
            _ => {}
        }
        for b in stmt_blocks(s) {
            names_set(b, out);
        }
    }
}

/// The names `stmts` read, at any depth.
fn stmts_names_read(stmts: &[Stmt], out: &mut HashSet<String>) {
    for s in stmts {
        for e in stmt_exprs(s) {
            collect_vars(e, out);
        }
        for b in stmt_blocks(s) {
            stmts_names_read(b, out);
        }
    }
}

fn collect_vars(e: &Expr, out: &mut HashSet<String>) {
    if let Expr::Var(v, _) = e {
        out.insert(v.clone());
    }
    for c in expr_children(e) {
        collect_vars(c, out);
    }
}

/// Whether `e` is always `True` or `False` when it runs.
fn boolish(e: &Expr, packed: &HashSet<String>) -> bool {
    match e {
        Expr::BoolLit(..) => true,
        Expr::Unary { op: UnaryOp::Not, .. } => true,
        Expr::Binary { op, left, right, .. } => match op {
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => true,
            BinOp::And | BinOp::Or => boolish(left, packed) && boolish(right, packed),
            _ => false,
        },
        Expr::Cond {
            then_expr,
            else_expr,
            ..
        } => boolish(then_expr, packed) && boolish(else_expr, packed),
        Expr::Index { target, .. } => matches!(&**target, Expr::Var(v, _) if packed.contains(v)),
        _ => false,
    }
}

fn uses_in_stmts(
    stmts: &[Stmt],
    x: &str,
    packed: &HashSet<String>,
    seen: &mut usize,
    allowed: &mut usize,
    ok: &mut bool,
) {
    for s in stmts {
        match s {
            Stmt::IndexAssign {
                target,
                index,
                op,
                value,
                ..
            } => {
                if matches!(target, Expr::Var(v, _) if v == x) {
                    *seen += 1;
                    if op.is_none() && boolish(value, packed) {
                        *allowed += 1;
                    }
                } else if expr_mentions(target, x) {
                    // `xs[i][j] = v`, a place inside an element.
                    *ok = false;
                }
                count_uses(index, x, seen, allowed, ok);
                count_uses(value, x, seen, allowed, ok);
            }
            Stmt::FieldAssign { target, value, .. } => {
                if expr_mentions(target, x) {
                    *ok = false;
                }
                count_uses(value, x, seen, allowed, ok);
            }
            Stmt::For {
                iter: Expr::Var(v, _),
                ..
            } if v == x => {
                *seen += 1;
                *allowed += 1;
            }
            _ => {
                for e in stmt_exprs(s) {
                    count_uses(e, x, seen, allowed, ok);
                }
            }
        }
        for b in stmt_blocks(s) {
            uses_in_stmts(b, x, packed, seen, allowed, ok);
        }
    }
}

fn expr_mentions(e: &Expr, x: &str) -> bool {
    expr_any(e, &|e| matches!(e, Expr::Var(v, _) if v == x))
}

fn count_uses(e: &Expr, x: &str, seen: &mut usize, allowed: &mut usize, ok: &mut bool) {
    match e {
        Expr::Var(v, _) if v == x => *seen += 1,
        Expr::Index { target, index, .. } if matches!(&**target, Expr::Var(v, _) if v == x) => {
            *seen += 1;
            *allowed += 1;
            count_uses(index, x, seen, allowed, ok);
        }
        Expr::Call { name, args, .. } if name == "len" && matches!(args.as_slice(), [Expr::Var(v, _)] if v == x) => {
            *seen += 1;
            *allowed += 1;
        }
        Expr::MethodCall { target, args, .. } => {
            if expr_mentions(target, x) && !matches!(&**target, Expr::Var(..)) {
                // A method of an element: the element is no place of its own here.
                *ok = false;
            }
            count_uses(target, x, seen, allowed, ok);
            for a in args {
                count_uses(a, x, seen, allowed, ok);
            }
        }
        Expr::ListComp { vars, .. } if vars.iter().any(|v| v == x) => *ok = false,
        _ => {
            for c in expr_children(e) {
                count_uses(c, x, seen, allowed, ok);
            }
        }
    }
}

/// Where the elements of a parallel comprehension come from.
#[derive(Clone, Copy)]
enum ParElems<'a> {
    /// `a..b`: the element is the start plus its position.
    Range(&'a str),
    /// The list `ahs_iter` made.
    List(&'a str),
}

impl<'p> Emitter<'p> {
    /// The parallel form of a comprehension, when `par::aot_rewrite` made one and every
    /// script name its functions read is held as a plain number.
    fn par_site<'e>(
        &self,
        item: &'e Expr,
        vars: &[String],
        cond: Option<&'e Expr>,
    ) -> Option<ParSite<'e>> {
        if vars.len() != 1 {
            return None;
        }
        let Expr::Call { name, args, .. } = item else {
            return None;
        };
        if !name.starts_with("__par_item_") || !self.user_fns.contains(name.as_str()) {
            return None;
        }
        if !matches!(args.first(), Some(Expr::Var(v, _)) if *v == vars[0]) {
            return None;
        }
        let cond_name = match cond {
            None => None,
            Some(Expr::Call {
                name: c, args: ca, ..
            }) if c.starts_with("__par_cond_") && ca == args => Some(c.as_str()),
            Some(_) => return None,
        };
        let mut dyn_reads = Vec::new();
        for f in std::iter::once(name.as_str()).chain(cond_name) {
            for read in self.par_reads.get(f)? {
                let c = self.globals.get(read)?;
                let plain =
                    !self.untyped_globals.contains(read) && self.reps.global(read).is_scalar();
                if !plain && !dyn_reads.contains(c) {
                    dyn_reads.push(c.clone());
                }
            }
        }
        Some(ParSite {
            item: name,
            cond: cond_name,
            caps: &args[1..],
            dyn_reads,
            // Nothing runs between a comprehension's work ahead and its use.
            deep: true,
            indexed: false,
            whole: false,
        })
    }

    /// Opens `if (the values are fit for threads) { out = ahs_par_list(..); } else {`: the
    /// caller emits the comprehension's own loop next and closes the block.
    fn emit_par_comp(
        &mut self,
        site: &ParSite<'_>,
        out: &str,
        n: &str,
        elems: ParElems<'_>,
    ) -> Result<(), LangError> {
        let list = match elems {
            ParElems::List(l) => Some(l.to_string()),
            ParElems::Range(_) => None,
        };
        let (id, px, guard) = self.emit_par_context(site, elems)?;
        let guard = match list {
            Some(l) if site.deep => format!("{guard} && ahs_par_ready_items_deep({l})"),
            Some(l) => format!("{guard} && ahs_par_ready_items({l})"),
            None => guard,
        };
        self.line(&format!("if ({guard}) {{"));
        self.indent += 1;
        let made = self.fresh("pl");
        self.line(&format!(
            "AV {made} = ahs_par_list({n}, ahs_pw_{id}, &{px});"
        ));
        self.line(&format!("ahs_q_release({out});"));
        self.line(&format!("{out} = {made};"));
        self.indent -= 1;
        self.line("} else {");
        self.indent += 1;
        Ok(())
    }

    /// The context type and worker of a parallel site, and the context filled in here: its
    /// id, the context variable and the C condition under which threads may read what it
    /// holds.
    /// The flags of the levels where the two calls of `__par_fork_N` proved short, one
    /// array per place, kept for the whole run.
    fn fork_small(&mut self, args: &[Expr]) -> String {
        let n = match args.first() {
            Some(Expr::StrLit(f, _)) => f.trim_start_matches("__par_fork_").to_string(),
            _ => "x".to_string(),
        };
        let name = format!("ahs_fks_{n}");
        if self.fork_flags.insert(name.clone()) {
            let _ = writeln!(self.par_fns, "static unsigned char {name}[32];");
        }
        name
    }

    /// `__par_fork_try("__par_fork_N")`: whether the two calls may go side by side here.
    fn emit_fork_try(&mut self, args: &[Expr]) -> TV {
        let small = self.fork_small(args);
        self.scalar(Rep::Bool, &format!("ahs_fork_try({small})"))
    }

    /// `__par_fork("__par_fork_N", [captured..])`: `[true, first, second]`, or `[false]` when
    /// the calls could not go side by side or one failed; the statement then runs as written.
    fn emit_fork(&mut self, args: &[Expr]) -> Result<TV, LangError> {
        let (Some(Expr::StrLit(f, _)), Some(Expr::ListLit(caps, _))) = (args.first(), args.get(1))
        else {
            return Err(self.unsupported("a call made side by side"));
        };
        let small = self.fork_small(args);
        let out = self.owned("ahs_list_new(3)");
        // What the function reads besides its parameters: names of the script, read as a
        // comprehension's functions read them.
        let mut dyn_reads = Vec::new();
        let mut fits = self.user_fns.contains(f.as_str());
        match self.par_reads.get(f).cloned() {
            Some(reads) => {
                for read in &reads {
                    match self.globals.get(read) {
                        Some(c) => {
                            let plain =
                                !self.untyped_globals.contains(read) && self.reps.global(read).is_scalar();
                            if !plain && !dyn_reads.contains(c) {
                                dyn_reads.push(c.clone());
                            }
                        }
                        None => fits = false,
                    }
                }
            }
            None => fits = false,
        }
        if !fits {
            self.line(&format!("ahs_list_push_move({out}, ahs_bool(false));"));
            return Ok(TV::dynamic(out));
        }
        let site = ParSite {
            item: f,
            cond: None,
            caps,
            dyn_reads,
            deep: true,
            indexed: false,
            whole: true,
        };
        let (id, px, guard) = self.emit_par_context(&site, ParElems::Range("0"))?;
        let two = self.fresh("fk");
        self.line(&format!("AV {two}[2];"));
        self.line(&format!(
            "if (({guard}) && ahs_fork_two(ahs_pw_{id}, &{px}, {two}, {small})) {{ ahs_list_push_move({out}, ahs_bool(true)); ahs_list_push_move({out}, {two}[0]); ahs_list_push_move({out}, {two}[1]); }}"
        ));
        self.line(&format!("else ahs_list_push_move({out}, ahs_bool(false));"));
        Ok(TV::dynamic(out))
    }

    fn emit_par_context(
        &mut self,
        site: &ParSite<'_>,
        elems: ParElems<'_>,
    ) -> Result<(usize, String, String), LangError> {
        let mut caps = Vec::with_capacity(site.caps.len());
        for c in site.caps {
            caps.push(self.emit_tv(c)?);
        }
        let elem_rep = match elems {
            ParElems::Range(_) => Rep::Int,
            ParElems::List(_) => Rep::Dyn,
        };
        let fns: Vec<&str> = std::iter::once(site.item).chain(site.cond).collect();
        // The captured values follow the element, and its place when the functions take it.
        let skip = if site.indexed { 2 } else { 1 };
        let elem = TV::new("", elem_rep).with_bits(self.par_range_bits);
        let place = TV::new("", Rep::Int).with_bits(40);
        for f in &fns {
            self.raise_param_tv(f, 0, &elem);
            if site.indexed {
                self.raise_param_tv(f, 1, &place);
            }
            for (i, c) in caps.iter().enumerate() {
                self.raise_param_tv(f, i + skip, c);
            }
        }
        let id = self.par_sites;
        self.par_sites += 1;
        // The context: where the elements are, then each value in the form it is held.
        let mut ctx = format!("struct ahs_pc_{id} {{\n");
        match elems {
            ParElems::Range(_) => ctx.push_str("    int64_t from;\n"),
            ParElems::List(_) => ctx.push_str("    AV items;\n"),
        }
        for (i, c) in caps.iter().enumerate() {
            let _ = writeln!(ctx, "    {} c{i};", c.rep.c_type());
        }
        ctx.push_str("};\n");
        // The worker: one element, its condition, then its item.
        let elem = match elems {
            ParElems::Range(_) => "p->from + (int64_t)i".to_string(),
            ParElems::List(_) => "p->items.u.l->items[i]".to_string(),
        };
        let call = |em: &Self, f: &str| -> String {
            let mut args = vec![em.coerce(&TV::new(elem.clone(), elem_rep), em.param_rep(f, 0))];
            if site.indexed {
                args.push(em.coerce(&TV::new("(int64_t)i", Rep::Int), em.param_rep(f, 1)));
            }
            for (i, c) in caps.iter().enumerate() {
                args.push(em.coerce(&TV::new(format!("p->c{i}"), c.rep), em.param_rep(f, i + skip)));
            }
            format!("{}({})", fn_ident(f), args.join(", "))
        };
        let mut w = format!(
            "static int ahs_pw_{id}(void *vp, size_t i, AV *out) {{\n    struct ahs_pc_{id} *p = (struct ahs_pc_{id} *)vp;\n"
        );
        if let Some(cf) = site.cond {
            let rep = self.result_rep(cf);
            let _ = writeln!(w, "    {} r = {};", rep.c_type(), call(self, cf));
            let tv = TV::new("r", rep);
            let t = self.truth(&tv);
            let _ = writeln!(w, "    int keep = {t};");
            if !rep.is_scalar() {
                w.push_str("    ahs_q_release(r);\n");
            }
            w.push_str("    if (!keep) return 0;\n");
        }
        let rep = self.result_rep(site.item);
        let _ = writeln!(w, "    {} v = {};", rep.c_type(), call(self, site.item));
        let tv = TV::new("v", rep);
        if rep.is_scalar() {
            let _ = writeln!(w, "    *out = {};", tv.av());
        } else {
            w.push_str("    *out = v;\n");
        }
        w.push_str("    return 1;\n}\n");
        self.par_fns.push_str(&ctx);
        self.par_fns.push_str(&w);
        // Only values a thread may read: numbers, booleans and texts, and records of them
        // where nothing can change one in place meanwhile (docs/DESIGN_V157.md).
        let ready = |v: &str| {
            if site.whole {
                format!("ahs_par_ready_all({v})")
            } else if site.deep {
                format!("ahs_par_ready_deep({v}, 3)")
            } else {
                format!("ahs_par_ready({v})")
            }
        };
        let mut fit: Vec<String> = Vec::new();
        for (c, e) in caps.iter().zip(site.caps) {
            // `zip`'s own lists, which nothing changes: every element a thread may read
            // (docs/DESIGN_V151.md).
            if matches!(e, Expr::Var(n, _) if n.starts_with("__zip_")) {
                fit.push(format!("{}.tag == AT_LIST && ahs_par_ready_items({})", c.av(), c.av()));
            } else if !c.rep.is_scalar() {
                fit.push(ready(&c.av()));
            }
        }
        for g in &site.dyn_reads {
            fit.push(ready(g));
        }
        let guard = if fit.is_empty() {
            "1".to_string()
        } else {
            fit.join(" && ")
        };
        let px = self.fresh("px");
        self.line(&format!("struct ahs_pc_{id} {px};"));
        match elems {
            ParElems::Range(s) => self.line(&format!("{px}.from = {s};")),
            ParElems::List(l) => self.line(&format!("{px}.items = {l};")),
        }
        for (i, c) in caps.iter().enumerate() {
            let v = if c.rep.is_scalar() {
                c.c.clone()
            } else {
                c.av()
            };
            self.line(&format!("{px}.c{i} = {v};"));
        }
        Ok((id, px, guard))
    }
}

/// The expressions directly inside `expr`.
fn expr_children(expr: &Expr) -> Vec<&Expr> {
    match expr {
        Expr::IntLit(..)
        | Expr::FloatLit(..)
        | Expr::BoolLit(..)
        | Expr::StrLit(..)
        | Expr::UnitLit(..)
        | Expr::QtyLit { .. }
        | Expr::Var(..) => Vec::new(),
        Expr::StrInterp(parts, _) => parts
            .iter()
            .filter_map(|p| match p {
                InterpPart::Expr(e) => Some(e),
                InterpPart::Lit(_) => None,
            })
            .collect(),
        Expr::Unary { expr, .. } | Expr::Secret { expr, .. } => vec![expr],
        Expr::Binary { left, right, .. } => vec![left, right],
        Expr::Call { args, .. } | Expr::Print { args, .. } | Expr::ListLit(args, _) => {
            args.iter().collect()
        }
        Expr::Cond {
            cond,
            then_expr,
            else_expr,
            ..
        } => vec![cond, then_expr, else_expr],
        Expr::ListComp {
            item, iter, cond, ..
        } => {
            let mut out: Vec<&Expr> = vec![item, iter];
            out.extend(cond.as_deref());
            out
        }
        Expr::MapLit(entries, _) => entries.iter().flat_map(|(k, v)| [k, v]).collect(),
        Expr::Range { start, end, .. } => vec![start, end],
        Expr::Index { target, index, .. } => vec![target, index],
        Expr::FieldAccess { target, .. } => vec![target],
        Expr::MethodCall { target, args, .. } => {
            let mut out: Vec<&Expr> = vec![target];
            out.extend(args.iter());
            out
        }
        Expr::ModelInit { fields, .. } => fields.iter().map(|(_, e)| e).collect(),
    }
}

/// Whether `test` holds for `expr` or anything inside it.
fn expr_any(expr: &Expr, test: &dyn Fn(&Expr) -> bool) -> bool {
    test(expr) || expr_children(expr).into_iter().any(|e| expr_any(e, test))
}

/// The expressions a statement evaluates itself (not those of the statements in its blocks).
fn stmt_exprs(stmt: &Stmt) -> Vec<&Expr> {
    match stmt {
        Stmt::Let { value, .. }
        | Stmt::Assign { value, .. }
        | Stmt::CompoundAssign { value, .. }
        | Stmt::Raise { value, .. } => vec![value],
        Stmt::IndexAssign {
            target,
            index,
            value,
            ..
        } => vec![target, index, value],
        Stmt::FieldAssign { target, value, .. } => vec![target, value],
        Stmt::If { cond, .. } | Stmt::While { cond, .. } => vec![cond],
        Stmt::For { iter, .. } => vec![iter],
        Stmt::Return { value, .. } => value.iter().collect(),
        Stmt::Expr { expr, .. } => vec![expr],
        Stmt::Try { .. } | Stmt::Break { .. } | Stmt::Continue { .. } => Vec::new(),
    }
}

/// The statement lists directly inside a statement.
fn stmt_blocks(stmt: &Stmt) -> Vec<&[Stmt]> {
    match stmt {
        Stmt::If {
            then_body,
            else_body,
            ..
        } => vec![then_body, else_body],
        Stmt::While { body, .. } | Stmt::For { body, .. } => vec![body],
        Stmt::Try { body, handler, .. } => vec![body, handler],
        _ => Vec::new(),
    }
}

/// Whether `test` holds for any expression anywhere in `stmts`.
fn stmts_any_expr(stmts: &[Stmt], test: &dyn Fn(&Expr) -> bool) -> bool {
    stmts.iter().any(|s| {
        stmt_exprs(s).into_iter().any(|e| expr_any(e, test))
            || stmt_blocks(s).into_iter().any(|b| stmts_any_expr(b, test))
    })
}

/// A model one of whose defaults is more than a literal: building it runs that expression.
fn model_has_computed_default(models: &HashMap<&str, &ModelDecl>, name: &str) -> bool {
    models.get(name).is_some_and(|m| {
        m.fields.iter().any(|f| {
            f.default.as_ref().is_some_and(|d| {
                !matches!(
                    d,
                    Expr::IntLit(..) | Expr::FloatLit(..) | Expr::BoolLit(..) | Expr::StrLit(..)
                )
            })
        })
    })
}

/// The program functions whose call cannot change a variable of the caller: they lend no
/// parameter, give no script-level name a new value, change none in place, and call only
/// functions of the same kind.
fn quiet_functions(
    program: &Program,
    globals: &HashMap<String, String>,
    models: &HashMap<&str, &ModelDecl>,
    effects: &HashMap<String, std::sync::Arc<crate::effects::FnEffects>>,
) -> HashSet<String> {
    let user: HashSet<&str> = program.functions.iter().map(|f| f.name.as_str()).collect();
    let mut quiet: HashSet<String> = program
        .functions
        .iter()
        .filter(|f| !effects.get(&f.name).is_some_and(|e| e.lends_any()))
        .map(|f| f.name.clone())
        .collect();
    fn writes_script_name(stmts: &[Stmt], globals: &HashMap<String, String>) -> bool {
        stmts.iter().any(|s| {
            let own = match s {
                Stmt::Assign { name, .. } | Stmt::CompoundAssign { name, .. } => {
                    globals.contains_key(name)
                }
                Stmt::IndexAssign { target, .. } | Stmt::FieldAssign { target, .. } => {
                    crate::effects::place_root(target).is_some_and(|r| globals.contains_key(r))
                }
                _ => false,
            };
            own || stmt_blocks(s)
                .into_iter()
                .any(|b| writes_script_name(b, globals))
        })
    }
    loop {
        let before = quiet.len();
        for f in &program.functions {
            if !quiet.contains(&f.name) {
                continue;
            }
            let disturbs = writes_script_name(&f.body, globals)
                || stmts_any_expr(&f.body, &|e| match e {
                    Expr::Call { name, .. } => {
                        (user.contains(name.as_str()) && !quiet.contains(name))
                            || (!user.contains(name.as_str())
                                && model_has_computed_default(models, name))
                    }
                    Expr::ModelInit { name, .. } => model_has_computed_default(models, name),
                    Expr::MethodCall { target, method, .. } => {
                        stdlib::is_mutating_list_method(method)
                            && crate::effects::place_root(target)
                                .is_some_and(|r| globals.contains_key(r))
                    }
                    _ => false,
                });
            if disturbs {
                quiet.remove(&f.name);
            }
        }
        if quiet.len() == before {
            return quiet;
        }
    }
}

/// The program functions that can run while a `try` handler is waiting: those called from
/// inside a `try` body, and everything they call. Only their slots (and the slots inside a
/// `try` body itself) have to be registered for release by a caught error.
fn functions_under_try(program: &Program, models: &HashMap<&str, &ModelDecl>) -> HashSet<String> {
    let user: HashSet<&str> = program.functions.iter().map(|f| f.name.as_str()).collect();
    fn calls_of(e: &Expr, user: &HashSet<&str>, out: &mut Vec<String>) {
        if let Expr::Call { name, .. } = e {
            if user.contains(name.as_str()) {
                out.push(name.clone());
            }
        }
        for c in expr_children(e) {
            calls_of(c, user, out);
        }
    }
    fn walk(
        stmts: &[Stmt],
        inside: bool,
        user: &HashSet<&str>,
        all: &mut Vec<String>,
        tried: &mut Vec<String>,
    ) {
        for s in stmts {
            for e in stmt_exprs(s) {
                calls_of(e, user, all);
                if inside {
                    calls_of(e, user, tried);
                }
            }
            match s {
                Stmt::Try { body, handler, .. } => {
                    walk(body, true, user, all, tried);
                    walk(handler, inside, user, all, tried);
                }
                _ => {
                    for b in stmt_blocks(s) {
                        walk(b, inside, user, all, tried);
                    }
                }
            }
        }
    }
    let mut seeds = Vec::new();
    let mut callees: HashMap<&str, Vec<String>> = HashMap::new();
    for f in &program.functions {
        let mut all = Vec::new();
        walk(&f.body, false, &user, &mut all, &mut seeds);
        callees.entry(f.name.as_str()).or_insert(all);
    }
    let mut top = Vec::new();
    walk(&program.top_stmts, false, &user, &mut top, &mut seeds);
    // Two calls side by side run under a handler of their own (docs/DESIGN_V184.md).
    seeds.extend(
        program
            .functions
            .iter()
            .filter(|f| f.name.starts_with("__par_fork_"))
            .map(|f| f.name.clone()),
    );
    // A default of a model runs wherever the model is built.
    for m in models.values() {
        for f in &m.fields {
            if let Some(d) = &f.default {
                calls_of(d, &user, &mut seeds);
            }
        }
    }
    let mut under: HashSet<String> = HashSet::new();
    while let Some(name) = seeds.pop() {
        if under.insert(name.clone()) {
            if let Some(next) = callees.get(name.as_str()) {
                seeds.extend(next.iter().cloned());
            }
        }
    }
    under
}

/// Whether evaluating `expr` can change a variable the statement around it reads: a call of
/// a program function that is not quiet, a method that changes its target, or a model built
/// with a default that is more than a literal.
fn expr_is_volatile(expr: &Expr, em: &Emitter) -> bool {
    expr_any(expr, &|e| match e {
        Expr::Call { name, .. } => {
            if em.user_fns.contains(name.as_str()) {
                !em.quiet_fns.contains(name)
            } else {
                model_has_computed_default(&em.models, name)
            }
        }
        Expr::ModelInit { name, .. } => model_has_computed_default(&em.models, name),
        Expr::MethodCall { method, .. } => stdlib::is_mutating_list_method(method),
        _ => false,
    })
}

/// [`expr_is_volatile`] for the expressions a statement evaluates itself (not the statements
/// of its blocks, which are emitted one by one).
fn stmt_is_volatile(stmt: &Stmt, em: &Emitter) -> bool {
    stmt_exprs(stmt)
        .into_iter()
        .any(|e| expr_is_volatile(e, em))
}

/// Whether every way through a function body ends in a `return`, a `raise` or the value of
/// its last statement, so that control never runs off the end (which answers Unit).
fn always_returns(stmts: &[Stmt]) -> bool {
    match stmts.last() {
        Some(Stmt::Return { .. } | Stmt::Raise { .. } | Stmt::Expr { .. }) => true,
        Some(Stmt::If {
            then_body,
            else_body,
            ..
        }) => always_returns(then_body) && always_returns(else_body),
        Some(Stmt::Try { body, handler, .. }) => always_returns(body) && always_returns(handler),
        _ => false,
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

/// For `d[k] = d.get(k, dflt) + add` with a name `d`, a name or a literal `k`, and a name or a
/// literal for `dflt` and `add`: `dflt` and `add`.
fn map_bump<'e>(target: &Expr, index: &Expr, value: &'e Expr) -> Option<(&'e Expr, &'e Expr)> {
    let simple = |e: &Expr| {
        matches!(
            e,
            Expr::Var(..) | Expr::IntLit(..) | Expr::FloatLit(..) | Expr::StrLit(..)
        )
    };
    let same = |a: &Expr, b: &Expr| match (a, b) {
        (Expr::Var(x, _), Expr::Var(y, _)) => x == y,
        (Expr::IntLit(x, _), Expr::IntLit(y, _)) => x == y,
        (Expr::StrLit(x, _), Expr::StrLit(y, _)) => x == y,
        _ => false,
    };
    let Expr::Var(d, _) = target else {
        return None;
    };
    let Expr::Binary {
        op: BinOp::Add,
        left,
        right,
        ..
    } = value
    else {
        return None;
    };
    let Expr::MethodCall {
        target: got,
        method,
        args,
        ..
    } = &**left
    else {
        return None;
    };
    match (&**got, method.as_str(), args.as_slice()) {
        (Expr::Var(d2, _), "get", [k, dflt])
            if d2 == d && same(k, index) && simple(index) && simple(dflt) && simple(right) =>
        {
            Some((dflt, right))
        }
        _ => None,
    }
}

/// The text of `text.split()` with no separator, when that is what a loop walks.
fn lazy_split(iter: &Expr) -> Option<&Expr> {
    match iter {
        Expr::MethodCall { target, method, args, .. } if method == "split" && args.is_empty() => {
            Some(target)
        }
        _ => None,
    }
}

/// The call `par::aot_rewrite` marked in a loop's body (`__par_loop_N(..)`), outside the bodies
/// of loops inside it, with its arguments.
fn find_par_loop(body: &[Stmt]) -> Option<(&str, &[Expr])> {
    fn in_expr(e: &Expr) -> Option<(&str, &[Expr])> {
        if let Expr::Call { name, args, .. } = e {
            if name.starts_with("__par_loop_") {
                return Some((name.as_str(), args.as_slice()));
            }
        }
        expr_children(e).into_iter().find_map(in_expr)
    }
    for st in body {
        let found = stmt_exprs(st)
            .into_iter()
            .find_map(in_expr)
            .or_else(|| match st {
                Stmt::For { .. } | Stmt::While { .. } => None,
                _ => stmt_blocks(st).into_iter().find_map(find_par_loop),
            });
        if found.is_some() {
            return found;
        }
    }
    None
}

/// `((a % b) + b) % b` with the same name or whole-number literal `b` in all three places:
/// `a` and `b`.
/// `(a - ((a % k) + k) % k) / k` with one literal `k` from 1 to 2^30 and the same `a` in both
/// places (`habit_lift::floor_div`): `a` and `k`.
fn floored_div_parts<'e>(left: &'e Expr, right: &'e Expr) -> Option<(&'e Expr, i64)> {
    let Expr::IntLit(k, _) = right else {
        return None;
    };
    let Expr::Binary {
        op: BinOp::Sub,
        left: x,
        right: m,
        ..
    } = left
    else {
        return None;
    };
    let Expr::Binary {
        op: BinOp::Rem,
        left: ml,
        right: mr,
        ..
    } = &**m
    else {
        return None;
    };
    let (a, b) = floored_rem_parts(ml, mr)?;
    let same_k = matches!(b, Expr::IntLit(k2, _) if k2 == k);
    (same_k && (1..=1 << 30).contains(k) && **x == *a).then_some((a, *k))
}

fn floored_rem_parts<'e>(left: &'e Expr, right: &'e Expr) -> Option<(&'e Expr, &'e Expr)> {
    let plain = |e: &Expr| match e {
        Expr::Var(..) | Expr::IntLit(..) | Expr::FloatLit(..) => true,
        Expr::Unary {
            op: crate::ast::UnaryOp::Neg,
            expr,
            ..
        } => matches!(**expr, Expr::IntLit(..) | Expr::FloatLit(..)),
        _ => false,
    };
    let Expr::Binary {
        op: BinOp::Add,
        left: sum_l,
        right: sum_r,
        ..
    } = left
    else {
        return None;
    };
    let Expr::Binary {
        op: BinOp::Rem,
        left: a,
        right: b,
        ..
    } = &**sum_l
    else {
        return None;
    };
    let same = |x: &Expr, y: &Expr| match (x, y) {
        (Expr::Var(m, _), Expr::Var(n, _)) => m == n,
        (Expr::IntLit(m, _), Expr::IntLit(n, _)) => m == n,
        _ => x == y,
    };
    (plain(b) && same(b, sum_r) && same(b, right)).then_some((&**a, &**b))
}
