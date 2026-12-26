//! The program as the interpreter runs it: every name resolved before the first statement.
//!
//! The parser's tree names things by text: a variable, a function, a model. Walking that tree
//! meant comparing or hashing a name on every read of a variable and every call, and building
//! a list of names for every call and every block. [`resolve`] turns the checked tree into a
//! second tree, once per installed program, in which
//!
//! * a local name is the number of a place in its function's frame ([`Slot`]): the frame is a
//!   plain array, sized before the call, and a block's places are known in advance;
//! * a script-level name or declared global is a number too ([`Names`]), so reading one is an
//!   index into a table (declared globals keep their map; the table is tried first);
//! * a call knows the function, model or built-in it reaches, and whether the arguments have
//!   to be lent (`effects.rs`);
//! * the shortcuts the old evaluator found by inspecting the tree on every pass (`s = s + x`,
//!   `name[i]`, `name.field`, `len(name)`) are separate node kinds.
//!
//! The second tree has the shape of the first: one node here for each node there. The limit on
//! evaluation nesting counts nodes of the first tree, and a program must stop at the same
//! place as before, so `eval.rs` counts the same nodes.
//!
//! Scoping is static in Ahsare: a name is bound by the `let` (or first assignment, see
//! `desugar.rs`) that precedes its use in an enclosing block, by a loop, a handler, a
//! comprehension or a parameter list. So the place a name refers to is the same on every
//! pass, and the resolver can pick it once. Names that no enclosing block binds belong to the
//! script or the declared globals, which exist or not depending on what has run; those keep a
//! run-time check.

use crate::ast::*;
use crate::effects::{self, FnEffects};
use crate::scopes::NameMap;
use crate::stdlib;
use crate::value::{Shape, Value};
use ahsare_ast::CapabilityMask;
use std::sync::Arc;

/// A place in a frame.
pub(crate) type Slot = u32;

/// The numbers of script-level and global variable names. An interpreter keeps one table for
/// its whole life, so a hot reload finds the values of the names it shares with the program
/// before.
#[derive(Default, Clone)]
pub(crate) struct Names {
    ids: NameMap<u32>,
    names: Vec<Box<str>>,
}

impl Names {
    pub(crate) fn id(&mut self, name: &str) -> u32 {
        if let Some(id) = self.ids.get(name) {
            return *id;
        }
        let id = self.names.len() as u32;
        self.names.push(name.into());
        self.ids.insert(name.to_string(), id);
        id
    }

    pub(crate) fn name(&self, id: u32) -> &str {
        &self.names[id as usize]
    }

    pub(crate) fn len(&self) -> usize {
        self.names.len()
    }
}

/// Where a variable lives.
#[derive(Clone, Copy)]
pub(crate) enum VarRef {
    /// In the running frame.
    Local(Slot),
    /// A script-level name if the script has bound it, else a declared global.
    Global(u32),
    /// In the state map a view's initial state is being collected into.
    Ovr(u32),
}

#[derive(Clone)]
pub(crate) enum Ex {
    /// A literal.
    Const(Value),
    Local(Slot),
    Global(u32),
    Ovr(u32),
    /// A name that stands for nothing (a model the program does not declare).
    Unknown(Box<str>),
    Interp(Box<[IPart]>),
    Neg(Box<Ex>),
    Not(Box<Ex>),
    Bin(BinOp, Box<[Ex; 2]>),
    And(Box<[Ex; 2]>),
    Or(Box<[Ex; 2]>),
    Secret(Box<Ex>),
    Print(Box<[Ex]>),
    List(Box<[Ex]>),
    /// A list that is one of Python's tuples.
    Tuple(Box<[Ex]>),
    /// `[cond, then, else]`.
    Cond(Box<[Ex; 3]>),
    Comp(Box<CompEx>),
    Map(Box<[(Ex, Ex)]>),
    Range(Box<[Ex; 2]>),
    /// `[target, index]`.
    Index(Box<[Ex; 2]>),
    /// `name[index]` where evaluating the index cannot change `name`: read in place.
    IndexVar(VarRef, Box<Ex>),
    Field(Box<Ex>, Arc<str>),
    /// `name.field`: read in place.
    FieldVar(VarRef, Arc<str>),
    Method(Box<MethodEx>),
    MutMethod(Box<MutMethodEx>),
    Model(Box<ModelEx>),
    /// `len(name)` when the program has no `len` of its own: no copy of the value; the
    /// general call is kept for the cases the shortcut does not cover.
    Len(VarRef, Box<CallAny>),
    CallFn(Box<CallFn>),
    CallLend(Box<CallLend>),
    CallAny(Box<CallAny>),
}

#[derive(Clone)]
pub(crate) enum IPart {
    Lit(Box<str>),
    Ex(Ex),
}

#[derive(Clone)]
pub(crate) struct CompEx {
    pub(crate) iter: Ex,
    pub(crate) vars: Box<[Slot]>,
    pub(crate) cond: Option<Ex>,
    pub(crate) item: Ex,
    /// The comprehension's own places, emptied after every element.
    pub(crate) lo: Slot,
    pub(crate) hi: Slot,
}

#[derive(Clone)]
pub(crate) struct MethodEx {
    pub(crate) target: Ex,
    pub(crate) method: Box<str>,
    pub(crate) args: Box<[Ex]>,
}

/// A method that changes its target (`xs.push(v)`): on a place, in place; on any other
/// value, on a temporary.
#[derive(Clone)]
pub(crate) struct MutMethodEx {
    pub(crate) place: Option<Place>,
    pub(crate) temp: Option<Ex>,
    pub(crate) method: Box<str>,
    pub(crate) args: Box<[Ex]>,
}

/// A variable, or a field or element reached from one.
#[derive(Clone)]
pub(crate) struct Place {
    /// `None` when the expression does not start at a variable.
    pub(crate) root: Option<VarRef>,
    pub(crate) steps: Box<[StepEx]>,
}

#[derive(Clone)]
pub(crate) enum StepEx {
    Index(Ex),
    Field(Arc<str>),
}

#[derive(Clone)]
pub(crate) enum Prov {
    /// The position of the declared field the value is for.
    At(u32),
    Unknown(Box<str>),
    Duplicate(Box<str>),
}

#[derive(Clone)]
pub(crate) struct ModelEx {
    pub(crate) model: u32,
    /// For `Model(a, b)`: how many values were written.
    pub(crate) argc: Option<usize>,
    pub(crate) provided: Box<[(Prov, Ex)]>,
    /// Defaults read the view-state map rather than the globals.
    pub(crate) ovr: bool,
}

/// A call of a program function that needs no check at run time but the call depth: the
/// arguments go straight into the new frame.
#[derive(Clone)]
pub(crate) struct CallFn {
    pub(crate) f: u32,
    pub(crate) args: Box<[Ex]>,
}

/// Any other call: a built-in or library function, an unknown name, or a program function
/// whose call can fail a check or must try a built-in first.
#[derive(Clone)]
pub(crate) struct CallAny {
    pub(crate) name: Box<str>,
    pub(crate) f: Option<u32>,
    pub(crate) builtin_first: bool,
    pub(crate) args: Box<[Ex]>,
}

/// A call of a function that changes values it is given (`effects.rs`).
#[derive(Clone)]
pub(crate) struct CallLend {
    pub(crate) f: u32,
    pub(crate) builtin_first: bool,
    pub(crate) args: Box<[LendArg]>,
}

#[derive(Clone)]
pub(crate) enum LendArg {
    Value(Ex),
    Place {
        place: Place,
        /// The variable the place starts from, for the error text.
        name: Box<str>,
        /// The function cannot reach the place in any other way: its value moves into the
        /// call. Otherwise the function gets a copy and the place the result.
        moved: bool,
    },
}

/// The statements of one block and the places the block binds, emptied when it ends.
#[derive(Clone)]
pub(crate) struct Block {
    pub(crate) stmts: Box<[St]>,
    pub(crate) lo: Slot,
    pub(crate) hi: Slot,
}

#[derive(Clone)]
pub(crate) struct St {
    pub(crate) line: u32,
    pub(crate) kind: StKind,
}

/// How a value is stored in a variable.
#[derive(Clone, Copy)]
pub(crate) enum StoreMode {
    Set,
    /// `+=`: a String or List grows in place.
    Add,
    Op(BinOp),
}

#[derive(Clone)]
pub(crate) enum StKind {
    /// `let name = value` or `name = value` on a local.
    Set(Slot, Ex),
    /// `name += value`, and `name = name + value` when the value calls nothing.
    AddLocal(Slot, Ex),
    OpLocal(Slot, BinOp, Ex),
    /// A store into a lent parameter that the caller must not see (`effects.rs`): the value
    /// the parameter held is kept for the caller first, once.
    LentStore(Box<LentStore>),
    /// `let` outside every block of the script.
    LetScript(u32, Ex),
    AssignGlobal(u32, Ex),
    AddGlobal(Box<AddGlobal>),
    OpGlobal(u32, BinOp, Ex),
    IndexSet(Box<IndexSet>),
    FieldSet(Box<FieldSet>),
    If(Ex, Block, Block),
    Try(Box<TrySt>),
    Raise(Ex),
    Break,
    Continue,
    While(Ex, Block),
    ForRange(Box<ForRange>),
    ForIn(Box<ForIn>),
    Return(Option<Ex>),
    /// An expression whose value nobody takes.
    Expr(Ex),
    /// An expression that ends a body: its value is the body's.
    ExprTail(Ex),
}

#[derive(Clone)]
pub(crate) struct LentStore {
    pub(crate) slot: Slot,
    /// Set once the caller's value is kept.
    pub(crate) flag: Slot,
    pub(crate) kept: Slot,
    pub(crate) mode: StoreMode,
    pub(crate) value: Ex,
}

#[derive(Clone)]
pub(crate) struct AddGlobal {
    pub(crate) id: u32,
    pub(crate) rhs: Ex,
    /// For `name = name + rhs`: the whole right-hand side, evaluated the general way when
    /// the name does not exist.
    pub(crate) general: Option<Ex>,
}

#[derive(Clone)]
pub(crate) struct IndexSet {
    pub(crate) place: Place,
    pub(crate) index: Ex,
    pub(crate) op: Option<CompoundOp>,
    pub(crate) value: Ex,
}

#[derive(Clone)]
pub(crate) struct FieldSet {
    pub(crate) place: Place,
    pub(crate) field: Arc<str>,
    pub(crate) op: Option<CompoundOp>,
    pub(crate) value: Ex,
}

#[derive(Clone)]
pub(crate) struct TrySt {
    pub(crate) body: Block,
    /// End of the places the body and the blocks inside it use: emptied when it fails.
    pub(crate) body_hi: Slot,
    pub(crate) err: Option<Slot>,
    pub(crate) handler: Block,
    pub(crate) recover_only: bool,
}

#[derive(Clone)]
pub(crate) struct ForRange {
    pub(crate) var: Slot,
    pub(crate) start: Ex,
    pub(crate) end: Ex,
    pub(crate) body: Block,
}

#[derive(Clone)]
pub(crate) struct ForIn {
    pub(crate) var: Slot,
    pub(crate) iter: Ex,
    pub(crate) body: Block,
}

/// What a built-in needs to know about the code that calls it.
pub(crate) struct UnitInfo {
    pub(crate) caps: CapabilityMask,
    pub(crate) fn_name: Option<Box<str>>,
    /// The function's number plus one, 0 for any other body (see `VmCode::unit`).
    pub(crate) unit: u32,
}

pub(crate) struct LentParam {
    /// The parameter's position, which is also its place.
    pub(crate) index: u32,
    /// Where the caller's value is kept when the body gives the parameter a new one.
    pub(crate) det: Option<(Slot, Slot)>,
}

pub(crate) struct FnCode {
    pub(crate) name: Box<str>,
    pub(crate) nparams: usize,
    pub(crate) nslots: usize,
    pub(crate) body: Box<[St]>,
    pub(crate) info: UnitInfo,
    /// The lent parameters, when the function changes a value it is given.
    pub(crate) lent: Option<Box<[LentParam]>>,
    /// The body as an instruction list (`vm.rs`), when it has one.
    pub(crate) vm: Option<crate::vm::VmCode>,
}

/// Statements with a frame of their own: the script, a route, a button's action.
pub(crate) struct Unit {
    pub(crate) block: Block,
    pub(crate) nslots: usize,
    /// The statements as an instruction list (`vm.rs`), when they have one.
    pub(crate) vm: Option<crate::vm::VmCode>,
}

/// An expression with a frame of its own: a global's initial value, a field's default.
pub(crate) struct ExUnit {
    pub(crate) ex: Ex,
    pub(crate) nslots: usize,
}

pub(crate) struct GlobalCode {
    pub(crate) name: String,
    pub(crate) init: ExUnit,
    pub(crate) line: usize,
}

pub(crate) struct FieldCode {
    pub(crate) name: String,
    pub(crate) default: Option<ExUnit>,
    /// The default as a view's initial state evaluates it.
    pub(crate) default_ovr: Option<ExUnit>,
}

pub(crate) struct ModelCode {
    pub(crate) name: String,
    pub(crate) fields: Vec<FieldCode>,
    /// What every record of the model shares: its name and its field names in their order.
    pub(crate) shape: &'static Shape,
    /// Per field of the shape: the declared field whose value it takes (the last one of a
    /// name, as a later field of the same name replaced an earlier one).
    pub(crate) order: Box<[u32]>,
}

pub(crate) struct RouteCode {
    pub(crate) method: String,
    pub(crate) path: String,
    pub(crate) unit: Unit,
}

/// A view as `render_ui` walks it.
pub(crate) enum UiIr {
    Title(Ex),
    Text(Ex),
    Badge(Ex),
    Button {
        label: Ex,
        action: Arc<Unit>,
    },
    Slider {
        label: Ex,
        var: VarRef,
        var_name: String,
        min: Ex,
        max: Ex,
    },
    Progress {
        label: Ex,
        value: Ex,
        max: Ex,
    },
    Container {
        kind: String,
        children: UiBlock,
    },
    If {
        cond: Ex,
        then_body: UiBlock,
        else_body: UiBlock,
    },
    /// `name = value` on a name no block of the view binds: the state variable gets its
    /// value if it has none yet.
    State {
        name: String,
        value: Ex,
    },
    Stmt(St),
}

pub(crate) struct UiBlock {
    pub(crate) items: Vec<UiIr>,
    pub(crate) lo: Slot,
    pub(crate) hi: Slot,
}

/// A view as the collection of its initial state walks it.
pub(crate) enum InitIr {
    Let(Slot, Ex),
    State {
        name: String,
        value: Ex,
    },
    Container(InitBlock),
    If {
        cond: Ex,
        then_body: InitBlock,
        else_body: InitBlock,
    },
}

pub(crate) struct InitBlock {
    pub(crate) items: Vec<InitIr>,
    pub(crate) lo: Slot,
    pub(crate) hi: Slot,
}

pub(crate) struct ViewCode {
    pub(crate) init: Vec<InitIr>,
    pub(crate) init_slots: usize,
    pub(crate) render: Vec<UiIr>,
    pub(crate) render_slots: usize,
}

/// A resolved program.
pub(crate) struct Compiled {
    pub(crate) fns: Vec<FnCode>,
    pub(crate) fn_index: NameMap<u32>,
    pub(crate) models: Vec<ModelCode>,
    pub(crate) globals: Vec<GlobalCode>,
    pub(crate) views: Vec<ViewCode>,
    pub(crate) routes: Vec<RouteCode>,
    pub(crate) top: Unit,
    /// The caller every host entry point is.
    pub(crate) host: UnitInfo,
    /// The caller a field's default is: defaults are pure.
    pub(crate) model_default: UnitInfo,
    /// Per source line, in line order: the names an error on that line shows the values of
    /// (`fault.rs`).
    pub(crate) debug: Arc<[crate::fault::LineName]>,
    /// The machine code made for the instruction lists (`vmjit.rs`).
    #[cfg_attr(
        not(all(feature = "jit", not(target_arch = "wasm32"))),
        allow(dead_code)
    )]
    pub(crate) jit: crate::vmjit::Arena,
}

impl Compiled {
    pub(crate) fn empty() -> Self {
        Self {
            fns: Vec::new(),
            fn_index: NameMap::default(),
            models: Vec::new(),
            globals: Vec::new(),
            views: Vec::new(),
            routes: Vec::new(),
            debug: Arc::from(Vec::new()),
            jit: crate::vmjit::Arena::default(),
            top: Unit {
                block: Block {
                    stmts: Box::new([]),
                    lo: 0,
                    hi: 0,
                },
                nslots: 0,
                vm: None,
            },
            host: UnitInfo {
                caps: CapabilityMask(!0),
                fn_name: None,
                unit: 0,
            },
            model_default: UnitInfo {
                caps: CapabilityMask::PURE,
                fn_name: Some("<model default>".into()),
                unit: 0,
            },
        }
    }
}

/// What a call needs to know about a function before its body is resolved.
struct FnSig {
    nparams: usize,
    caps: CapabilityMask,
    effects: Option<Arc<FnEffects>>,
    /// The program is read by Python's rules: every name of an object is that object.
    one_object: bool,
    /// The name is also a function built into the interpreter (and not a library function
    /// the program may redefine): a call tries the built-in first.
    builtin_first: bool,
}

/// The names in sight while one unit is resolved, and the places given to them. A block's
/// places are free again when it ends, so blocks that follow one another share places.
struct Tracker<'p> {
    names: Vec<(&'p str, Slot)>,
    /// Per open block: where its names start, and its first place.
    marks: Vec<(usize, Slot)>,
    next: Slot,
    max: Slot,
}

impl<'p> Tracker<'p> {
    fn new() -> Self {
        Self {
            names: Vec::new(),
            marks: Vec::new(),
            next: 0,
            max: 0,
        }
    }

    fn depth(&self) -> usize {
        self.marks.len()
    }

    fn push(&mut self) {
        self.marks.push((self.names.len(), self.next));
    }

    /// Closes the innermost block and gives the places it bound.
    fn pop(&mut self) -> (Slot, Slot) {
        let (names, lo) = self.marks.pop().unwrap_or((0, 0));
        let hi = self.next;
        self.names.truncate(names);
        self.next = lo;
        (lo, hi)
    }

    /// A place of the innermost block that no name refers to.
    fn fresh(&mut self) -> Slot {
        let slot = self.next;
        self.next += 1;
        self.max = self.max.max(self.next);
        slot
    }

    /// Binds `name` in the innermost block; a name the block already binds keeps its place.
    fn declare(&mut self, name: &'p str) -> Slot {
        let start = self.marks.last().map_or(0, |mark| mark.0);
        if let Some((_, slot)) = self.names[start..].iter().find(|(n, _)| *n == name) {
            return *slot;
        }
        let slot = self.fresh();
        self.names.push((name, slot));
        slot
    }

    /// The innermost binding of `name`.
    fn resolve(&self, name: &str) -> Option<Slot> {
        self.names
            .iter()
            .rev()
            .find(|(n, _)| *n == name)
            .map(|(_, slot)| *slot)
    }
}

struct Resolver<'p, 'n> {
    names: &'n mut Names,
    sigs: &'n [FnSig],
    fn_index: &'n NameMap<u32>,
    model_index: &'n NameMap<u32>,
    model_decls: &'n [&'p ModelDecl],
    scope: Tracker<'p>,
    /// Names no block binds are read from the view-state map.
    ovr: bool,
    caps: CapabilityMask,
    /// The unit is a function (or a field's default): its calls are checked for capabilities.
    in_fn: bool,
    /// Per lent parameter the body gives a new value: its place, and the two places that keep
    /// the caller's value.
    dets: Vec<(Slot, Slot, Slot)>,
    /// Every field name the program writes, kept once: a record finds a field by the very
    /// text its model declared (`Shape::find`).
    field_names: NameMap<Arc<str>>,
    /// The line of the statement being resolved, 0 outside statements.
    line: u32,
    /// The body being resolved: a function's number plus one, 0 for any other.
    unit: u32,
    /// The `for` variables around the statement being resolved.
    loop_vars: Vec<(&'p str, Slot)>,
    /// What becomes [`Compiled::debug`].
    debug: Vec<crate::fault::LineName>,
}

/// The functions [`crate::interpreter`] runs itself, before the library.
pub(crate) fn is_interp_builtin(name: &str) -> bool {
    matches!(
        name,
        "abs"
            | "min"
            | "max"
            | "json_encode"
            | "json_decode"
            | "json_decode_exact"
            | "tensor_t158_bench"
            | "table_insert"
            | "table_all"
            | "table_count"
            | "file_read"
            | "file_write"
            | "tool"
            | crate::lookahead::AHEAD_FN
            | crate::lookahead::AFTER_FN
            | crate::par::PAR_MAP
            | crate::par::PAR_PRE
            | crate::par::PAR_OK
            | crate::par::PAR_FORK
            | crate::par::PAR_FORK_TRY
            | crate::par::PAR_INTS
    )
}

/// Resolves a checked program.
pub(crate) fn resolve(program: &Program, names: &mut Names) -> Compiled {
    let effects = effects::analyze_changes(program);
    let one_object = effects::reads_as_python(program);
    // As with a linear search, the first declaration of a name is the one that counts.
    let mut fn_index: NameMap<u32> = NameMap::default();
    let mut fn_decls: Vec<&FnDecl> = Vec::new();
    let mut sigs: Vec<FnSig> = Vec::new();
    for func in &program.functions {
        if fn_index.contains_key(&func.name) {
            continue;
        }
        fn_index.insert(func.name.clone(), fn_decls.len() as u32);
        fn_decls.push(func);
        sigs.push(FnSig {
            nparams: func.params.len(),
            caps: func.capabilities,
            effects: effects.get(&func.name).filter(|e| e.lends_any()).cloned(),
            one_object,
            builtin_first: is_interp_builtin(&func.name)
                && !stdlib::is_stdlib_function(&func.name)
                && func.name != "tool",
        });
    }
    let mut model_index: NameMap<u32> = NameMap::default();
    let mut model_decls: Vec<&ModelDecl> = Vec::new();
    for model in &program.models {
        if model_index.contains_key(&model.name) {
            continue;
        }
        model_index.insert(model.name.clone(), model_decls.len() as u32);
        model_decls.push(model);
    }

    let host = CapabilityMask(!0);
    let mut r = Resolver {
        names,
        sigs: &sigs,
        fn_index: &fn_index,
        model_index: &model_index,
        model_decls: &model_decls,
        scope: Tracker::new(),
        ovr: false,
        caps: host,
        in_fn: false,
        dets: Vec::new(),
        field_names: NameMap::default(),
        line: 0,
        unit: 0,
        loop_vars: Vec::new(),
        debug: Vec::new(),
    };
    let fns = fn_decls
        .iter()
        .zip(&sigs)
        .map(|(func, sig)| r.function(func, sig))
        .collect();
    let models = model_decls
        .iter()
        .map(|model| {
            let names: Vec<Arc<str>> = model
                .fields
                .iter()
                .map(|field| r.field_name(&field.name))
                .collect();
            let shape = Shape::new(&model.name, names.clone());
            let order = shape
                .fields
                .iter()
                .map(|name| names.iter().rposition(|n| n == name).unwrap_or(0) as u32)
                .collect();
            ModelCode {
                name: model.name.clone(),
                shape,
                order,
                fields: model
                    .fields
                    .iter()
                    .map(|field| FieldCode {
                        name: field.name.clone(),
                        default: field
                            .default
                            .as_ref()
                            .map(|d| r.ex_unit(d, false, CapabilityMask::PURE, true)),
                        default_ovr: field
                            .default
                            .as_ref()
                            .map(|d| r.ex_unit(d, true, CapabilityMask::PURE, true)),
                    })
                    .collect(),
            }
        })
        .collect();
    let globals = program
        .globals
        .iter()
        .map(|g| GlobalCode {
            name: g.name.clone(),
            init: r.ex_unit(&g.init, false, host, false),
            line: g.line,
        })
        .collect();
    let views = program
        .views
        .iter()
        .map(|view| {
            r.begin(true, host, false);
            r.scope.push();
            let init = r.init_items(&view.body);
            let init_slots = r.scope.max as usize;
            r.begin(false, host, false);
            r.scope.push();
            let render = r.ui_items(&view.body);
            let render_slots = r.scope.max as usize;
            ViewCode {
                init,
                init_slots,
                render,
                render_slots,
            }
        })
        .collect();
    let routes = program
        .routes
        .iter()
        .map(|route| RouteCode {
            method: route.method.clone(),
            path: route.path.clone(),
            unit: r.unit(&route.body, true),
        })
        .collect();
    // The script's own statements have no frame of their own: what they bind outside a block
    // is a script-level name. Their blocks do bind places.
    r.begin(false, host, false);
    let top_stmts = r.stmts(&program.top_stmts, false);
    let top = Unit {
        block: Block {
            stmts: top_stmts,
            lo: 0,
            hi: 0,
        },
        nslots: r.scope.max as usize,
        vm: None,
    };

    let mut debug = std::mem::take(&mut r.debug);
    let mut compiled = Compiled::empty();
    compiled.fns = fns;
    compiled.fn_index = fn_index;
    compiled.models = models;
    compiled.globals = globals;
    compiled.views = views;
    compiled.routes = routes;
    compiled.top = top;
    debug.sort_by_key(|e| (e.0, e.3));
    compiled.debug = Arc::from(debug);
    crate::vm::compile_all(&mut compiled);
    compiled
}

impl<'p> Resolver<'p, '_> {
    fn begin(&mut self, ovr: bool, caps: CapabilityMask, in_fn: bool) {
        self.scope = Tracker::new();
        self.ovr = ovr;
        self.caps = caps;
        self.in_fn = in_fn;
        self.dets.clear();
        self.line = 0;
        self.unit = 0;
        self.loop_vars.clear();
    }

    fn ex_unit(&mut self, expr: &'p Expr, ovr: bool, caps: CapabilityMask, in_fn: bool) -> ExUnit {
        self.begin(ovr, caps, in_fn);
        let ex = self.expr(expr);
        ExUnit {
            ex,
            nslots: self.scope.max as usize,
        }
    }

    /// Statements a host runs in a frame of their own.
    fn unit(&mut self, stmts: &'p [Stmt], tail: bool) -> Unit {
        self.begin(false, CapabilityMask(!0), false);
        let block = self.block(stmts, tail);
        Unit {
            block,
            nslots: self.scope.max as usize,
            vm: None,
        }
    }

    fn function(&mut self, func: &'p FnDecl, sig: &FnSig) -> FnCode {
        self.begin(false, func.capabilities, true);
        self.unit = self.fn_index.get(&func.name).map_or(0, |at| at + 1);
        self.scope.push();
        for param in &func.params {
            self.scope.declare(&param.name);
        }
        let lent = sig.effects.as_ref().map(|eff| {
            let mut params = Vec::new();
            for (i, param) in func.params.iter().enumerate() {
                if !eff.lent.get(i).copied().unwrap_or(false) {
                    continue;
                }
                let det = eff.rebinds.contains(&param.name).then(|| {
                    let kept = (self.scope.fresh(), self.scope.fresh());
                    self.dets.push((i as Slot, kept.0, kept.1));
                    kept
                });
                params.push(LentParam {
                    index: i as u32,
                    det,
                });
            }
            params.into_boxed_slice()
        });
        let body = self.stmts(&func.body, true);
        FnCode {
            name: func.name.as_str().into(),
            nparams: func.params.len(),
            nslots: self.scope.max as usize,
            body,
            info: UnitInfo {
                caps: func.capabilities,
                fn_name: Some(func.name.as_str().into()),
                unit: self.unit,
            },
            lent,
            vm: None,
        }
    }

    fn block(&mut self, stmts: &'p [Stmt], tail: bool) -> Block {
        self.scope.push();
        let stmts = self.stmts(stmts, tail);
        let (lo, hi) = self.scope.pop();
        Block { stmts, lo, hi }
    }

    /// `tail`: the value of the last statement is the value of a function body or route.
    fn stmts(&mut self, stmts: &'p [Stmt], tail: bool) -> Box<[St]> {
        let last = stmts.len().wrapping_sub(1);
        stmts
            .iter()
            .enumerate()
            .map(|(i, stmt)| self.stmt(stmt, tail && i == last))
            .collect()
    }

    fn stmt(&mut self, stmt: &'p Stmt, tail: bool) -> St {
        let line = stmt.line() as u32;
        let outer = std::mem::replace(&mut self.line, line);
        for at in 0..self.loop_vars.len() {
            let (name, slot) = self.loop_vars[at];
            self.note_name(name, VarRef::Local(slot), crate::fault::LOOP_VAR);
        }
        let kind = self.stmt_kind(stmt, tail);
        self.line = outer;
        St { line, kind }
    }

    /// The statement being resolved names `name`: an error on its line shows the value.
    fn note_name(&mut self, name: &str, place: VarRef, role: u8) {
        if self.line == 0 || name.starts_with("__") {
            return;
        }
        let (line, unit) = (self.line, self.unit);
        let seen = self
            .debug
            .iter()
            .rev()
            .take_while(|e| e.0 == line && e.4 == unit)
            .any(|e| &*e.1 == name);
        if !seen {
            self.debug.push((line, name.into(), place, role, unit));
        }
    }

    /// The places that keep the caller's value of the lent parameter at `slot`, when the body
    /// gives that parameter a new value somewhere.
    fn det(&self, slot: Slot) -> Option<(Slot, Slot)> {
        self.dets
            .iter()
            .find(|(param, _, _)| *param == slot)
            .map(|(_, flag, kept)| (*flag, *kept))
    }

    fn store(&self, slot: Slot, mode: StoreMode, value: Ex, detach: bool) -> StKind {
        if detach {
            if let Some((flag, kept)) = self.det(slot) {
                return StKind::LentStore(Box::new(LentStore {
                    slot,
                    flag,
                    kept,
                    mode,
                    value,
                }));
            }
        }
        match mode {
            StoreMode::Set => StKind::Set(slot, value),
            StoreMode::Add => StKind::AddLocal(slot, value),
            StoreMode::Op(op) => StKind::OpLocal(slot, op, value),
        }
    }

    fn stmt_kind(&mut self, stmt: &'p Stmt, tail: bool) -> StKind {
        match stmt {
            Stmt::Let { name, value, .. } => {
                // The value is resolved first: it may read the binding this one hides.
                let value = self.expr(value);
                if self.scope.depth() == 0 {
                    return StKind::LetScript(self.names.id(name), value);
                }
                // Only a `let` at the top of a function body can hit a parameter.
                let at_top = self.scope.depth() == 1;
                let slot = self.scope.declare(name);
                self.store(slot, StoreMode::Set, value, at_top)
            }
            Stmt::Assign { name, value, .. } => {
                // `s = s + more` grows `s` in place when evaluating `more` cannot touch `s`
                // (it calls nothing), instead of copying `s` on every pass of a loop.
                let grows = match value {
                    Expr::Binary {
                        op: BinOp::Add,
                        left,
                        right,
                        ..
                    } if matches!(left.as_ref(), Expr::Var(l, _) if l == name)
                        && is_call_free(right) =>
                    {
                        Some(right.as_ref())
                    }
                    _ => None,
                };
                match self.scope.resolve(name) {
                    Some(slot) => {
                        if let Some(more) = grows {
                            let more = self.expr(more);
                            return self.store(slot, StoreMode::Add, more, true);
                        }
                        let detach = !effects::is_method_store_back(name, value);
                        let value = self.expr(value);
                        self.store(slot, StoreMode::Set, value, detach)
                    }
                    None => {
                        let id = self.names.id(name);
                        if let Some(more) = grows {
                            let rhs = self.expr(more);
                            let general = Some(self.expr(value));
                            return StKind::AddGlobal(Box::new(AddGlobal { id, rhs, general }));
                        }
                        StKind::AssignGlobal(id, self.expr(value))
                    }
                }
            }
            Stmt::CompoundAssign {
                name, op, value, ..
            } => {
                let value = self.expr(value);
                let add = *op == CompoundOp::AddAssign;
                match self.scope.resolve(name) {
                    Some(slot) => {
                        let mode = if add {
                            StoreMode::Add
                        } else {
                            StoreMode::Op(op.bin_op())
                        };
                        self.store(slot, mode, value, true)
                    }
                    None => {
                        let id = self.names.id(name);
                        if add {
                            StKind::AddGlobal(Box::new(AddGlobal {
                                id,
                                rhs: value,
                                general: None,
                            }))
                        } else {
                            StKind::OpGlobal(id, op.bin_op(), value)
                        }
                    }
                }
            }
            Stmt::IndexAssign {
                target,
                index,
                op,
                value,
                ..
            } => {
                let value = self.expr(value);
                let index = self.expr(index);
                let place = self.place(target);
                StKind::IndexSet(Box::new(IndexSet {
                    place,
                    index,
                    op: *op,
                    value,
                }))
            }
            Stmt::FieldAssign {
                target,
                field,
                op,
                value,
                ..
            } => {
                let value = self.expr(value);
                let place = self.place(target);
                StKind::FieldSet(Box::new(FieldSet {
                    place,
                    field: self.field_name(field),
                    op: *op,
                    value,
                }))
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                let cond = self.expr(cond);
                let then_body = self.block(then_body, tail);
                let else_body = self.block(else_body, tail);
                StKind::If(cond, then_body, else_body)
            }
            Stmt::Try {
                body,
                err_name,
                handler,
                recover_only,
                ..
            } => {
                let outer_max = self.scope.max;
                self.scope.max = self.scope.next;
                let body = self.block(body, tail);
                let body_hi = self.scope.max;
                self.scope.max = self.scope.max.max(outer_max);
                self.scope.push();
                let err = err_name.as_ref().map(|name| self.scope.declare(name));
                let stmts = self.stmts(handler, tail);
                let (lo, hi) = self.scope.pop();
                StKind::Try(Box::new(TrySt {
                    body,
                    body_hi,
                    err,
                    handler: Block { stmts, lo, hi },
                    recover_only: *recover_only,
                }))
            }
            Stmt::Raise { value, .. } => StKind::Raise(self.expr(value)),
            Stmt::Break { .. } => StKind::Break,
            Stmt::Continue { .. } => StKind::Continue,
            Stmt::While { cond, body, .. } => {
                let cond = self.expr(cond);
                StKind::While(cond, self.block(body, false))
            }
            Stmt::For {
                var, iter, body, ..
            } => {
                if let Expr::Range { start, end, .. } = iter {
                    let start = self.expr(start);
                    let end = self.expr(end);
                    let (var, body) = self.loop_body(var, body);
                    return StKind::ForRange(Box::new(ForRange {
                        var,
                        start,
                        end,
                        body,
                    }));
                }
                let iter = self.expr(iter);
                let (var, body) = self.loop_body(var, body);
                StKind::ForIn(Box::new(ForIn { var, iter, body }))
            }
            Stmt::Return { value, .. } => StKind::Return(value.as_ref().map(|v| self.expr(v))),
            Stmt::Expr { expr, .. } => {
                let expr = self.expr(expr);
                if tail {
                    StKind::ExprTail(expr)
                } else {
                    StKind::Expr(expr)
                }
            }
        }
    }

    /// A loop's body: the loop variable lives in the same block as the body's own names.
    fn loop_body(&mut self, var: &'p str, body: &'p [Stmt]) -> (Slot, Block) {
        self.scope.push();
        let slot = self.scope.declare(var);
        self.loop_vars.push((var, slot));
        let stmts = self.stmts(body, false);
        self.loop_vars.pop();
        let (lo, hi) = self.scope.pop();
        (slot, Block { stmts, lo, hi })
    }

    /// Where a name is read.
    fn var(&mut self, name: &str) -> VarRef {
        let place = match self.scope.resolve(name) {
            Some(slot) => VarRef::Local(slot),
            None if self.ovr => VarRef::Ovr(self.names.id(name)),
            None => VarRef::Global(self.names.id(name)),
        };
        self.note_name(name, place, crate::fault::ON_LINE);
        place
    }

    /// Where a name is changed: never the view-state map, which only the host fills.
    fn place_var(&mut self, name: &str) -> VarRef {
        let place = match self.scope.resolve(name) {
            Some(slot) => VarRef::Local(slot),
            None => VarRef::Global(self.names.id(name)),
        };
        self.note_name(name, place, crate::fault::ON_LINE);
        place
    }

    fn place(&mut self, expr: &'p Expr) -> Place {
        let mut steps = Vec::new();
        let root = self.place_steps(expr, &mut steps);
        Place {
            root,
            steps: steps.into_boxed_slice(),
        }
    }

    fn place_steps(&mut self, expr: &'p Expr, steps: &mut Vec<StepEx>) -> Option<VarRef> {
        match expr {
            Expr::Var(name, _) => Some(self.place_var(name)),
            Expr::Index { target, index, .. } => {
                let root = self.place_steps(target, steps)?;
                steps.push(StepEx::Index(self.expr(index)));
                Some(root)
            }
            Expr::FieldAccess { target, field, .. } => {
                let root = self.place_steps(target, steps)?;
                steps.push(StepEx::Field(self.field_name(field)));
                Some(root)
            }
            _ => None,
        }
    }

    fn exprs(&mut self, exprs: &'p [Expr]) -> Box<[Ex]> {
        exprs.iter().map(|e| self.expr(e)).collect()
    }

    fn pair(&mut self, a: &'p Expr, b: &'p Expr) -> Box<[Ex; 2]> {
        let a = self.expr(a);
        let b = self.expr(b);
        Box::new([a, b])
    }

    /// The one kept text of the field name `name`.
    fn field_name(&mut self, name: &str) -> Arc<str> {
        if let Some(kept) = self.field_names.get(name) {
            return kept.clone();
        }
        let kept: Arc<str> = Arc::from(name);
        self.field_names.insert(name.to_string(), kept.clone());
        kept
    }

    fn expr(&mut self, expr: &'p Expr) -> Ex {
        match expr {
            Expr::IntLit(n, _) => Ex::Const(Value::Int(*n)),
            Expr::FloatLit(f, _) => Ex::Const(Value::Float(*f)),
            Expr::BoolLit(b, _) => Ex::Const(Value::Bool(*b)),
            Expr::StrLit(s, _) => Ex::Const(Value::Str(crate::Text::from(s.as_str()))),
            Expr::UnitLit(_) => Ex::Const(Value::Unit),
            Expr::QtyLit {
                raw, dim, label, ..
            } => Ex::Const(Value::Qty {
                raw: *raw,
                dim: *dim,
                label: label.clone(),
            }),
            Expr::StrInterp(parts, _) => Ex::Interp(
                parts
                    .iter()
                    .map(|part| match part {
                        InterpPart::Lit(s) => IPart::Lit(s.as_str().into()),
                        InterpPart::Expr(inner) => IPart::Ex(self.expr(inner)),
                    })
                    .collect(),
            ),
            Expr::Var(name, _) => match self.var(name) {
                VarRef::Local(slot) => Ex::Local(slot),
                VarRef::Global(id) => Ex::Global(id),
                VarRef::Ovr(id) => Ex::Ovr(id),
            },
            Expr::Unary { op, expr, .. } => {
                let inner = Box::new(self.expr(expr));
                match op {
                    UnaryOp::Neg => Ex::Neg(inner),
                    UnaryOp::Not => Ex::Not(inner),
                }
            }
            Expr::Binary {
                op, left, right, ..
            } => {
                let pair = self.pair(left, right);
                match op {
                    BinOp::And => Ex::And(pair),
                    BinOp::Or => Ex::Or(pair),
                    _ => Ex::Bin(*op, pair),
                }
            }
            Expr::Secret { expr, .. } => Ex::Secret(Box::new(self.expr(expr))),
            Expr::Print { args, .. } => Ex::Print(self.exprs(args)),
            Expr::ListLit(items, line) if crate::ast::is_tuple_line(*line) => {
                Ex::Tuple(self.exprs(items))
            }
            Expr::ListLit(items, _) => Ex::List(self.exprs(items)),
            Expr::Cond {
                cond,
                then_expr,
                else_expr,
                ..
            } => {
                let cond = self.expr(cond);
                let then_expr = self.expr(then_expr);
                let else_expr = self.expr(else_expr);
                Ex::Cond(Box::new([cond, then_expr, else_expr]))
            }
            Expr::ListComp {
                item,
                vars,
                iter,
                cond,
                ..
            } => {
                // The source is evaluated before the comprehension's own names exist.
                let iter = self.expr(iter);
                self.scope.push();
                let vars = vars.iter().map(|v| self.scope.declare(v)).collect();
                let cond = cond.as_ref().map(|c| self.expr(c));
                let item = self.expr(item);
                let (lo, hi) = self.scope.pop();
                Ex::Comp(Box::new(CompEx {
                    iter,
                    vars,
                    cond,
                    item,
                    lo,
                    hi,
                }))
            }
            Expr::MapLit(entries, _) => Ex::Map(
                entries
                    .iter()
                    .map(|(k, v)| {
                        let k = self.expr(k);
                        let v = self.expr(v);
                        (k, v)
                    })
                    .collect(),
            ),
            Expr::Range { start, end, .. } => Ex::Range(self.pair(start, end)),
            Expr::Index { target, index, .. } => {
                if let Expr::Var(name, _) = target.as_ref() {
                    if is_call_free(index) {
                        let var = self.var(name);
                        return Ex::IndexVar(var, Box::new(self.expr(index)));
                    }
                }
                Ex::Index(self.pair(target, index))
            }
            Expr::FieldAccess { target, field, .. } => {
                if let Expr::Var(name, _) = target.as_ref() {
                    return Ex::FieldVar(self.var(name), self.field_name(field));
                }
                Ex::Field(Box::new(self.expr(target)), self.field_name(field))
            }
            Expr::MethodCall {
                target,
                method,
                args,
                ..
            } => {
                if stdlib::is_mutating_list_method(method) {
                    // The arguments run before the target is looked at.
                    let args = self.exprs(args);
                    let (place, temp) = if is_place_expr(target) {
                        (Some(self.place(target)), None)
                    } else {
                        (None, Some(self.expr(target)))
                    };
                    return Ex::MutMethod(Box::new(MutMethodEx {
                        place,
                        temp,
                        method: method.as_str().into(),
                        args,
                    }));
                }
                let target = self.expr(target);
                let args = self.exprs(args);
                Ex::Method(Box::new(MethodEx {
                    target,
                    method: method.as_str().into(),
                    args,
                }))
            }
            Expr::ModelInit { name, fields, .. } => {
                let Some(&model) = self.model_index.get(name.as_str()) else {
                    return Ex::Unknown(name.as_str().into());
                };
                let decl = self.model_decls[model as usize];
                let mut seen = vec![false; decl.fields.len()];
                let mut provided = Vec::with_capacity(fields.len());
                for (fname, fexpr) in fields {
                    // By position of the declared field; whatever follows a field that is
                    // unknown or given twice never runs.
                    match decl.fields.iter().position(|f| &f.name == fname) {
                        None => {
                            let prov = Prov::Unknown(fname.as_str().into());
                            provided.push((prov, Ex::Const(Value::Unit)));
                            break;
                        }
                        Some(pos) if seen[pos] => {
                            let prov = Prov::Duplicate(fname.as_str().into());
                            provided.push((prov, Ex::Const(Value::Unit)));
                            break;
                        }
                        Some(pos) => {
                            seen[pos] = true;
                            provided.push((Prov::At(pos as u32), self.expr(fexpr)));
                        }
                    }
                }
                Ex::Model(Box::new(ModelEx {
                    model,
                    argc: None,
                    provided: provided.into_boxed_slice(),
                    ovr: self.ovr,
                }))
            }
            Expr::Call { name, args, .. } => self.call(name, args),
        }
    }

    fn call(&mut self, name: &'p str, args: &'p [Expr]) -> Ex {
        let f = self.fn_index.get(name).copied();
        if f.is_none() {
            if let Some(&model) = self.model_index.get(name) {
                // `Model(a, b)`: the values go to the fields in declared order.
                let fields = self.model_decls[model as usize].fields.len();
                let provided = args
                    .iter()
                    .take(fields)
                    .enumerate()
                    .map(|(i, arg)| (Prov::At(i as u32), self.expr(arg)))
                    .collect();
                return Ex::Model(Box::new(ModelEx {
                    model,
                    argc: Some(args.len()),
                    provided,
                    ovr: self.ovr,
                }));
            }
            if name == "len" {
                if let [Expr::Var(var, _)] = args {
                    let var = self.var(var);
                    let general = CallAny {
                        name: name.into(),
                        f: None,
                        builtin_first: false,
                        args: self.exprs(args),
                    };
                    return Ex::Len(var, Box::new(general));
                }
            }
        }
        let sigs = self.sigs;
        if let Some(fi) = f {
            let sig = &sigs[fi as usize];
            // While a view's initial state is collected nothing is lent.
            // Of one object nothing has to come back, unless a variable is moved in.
            let moves = |eff: &FnEffects| {
                !sig.one_object
                    || args.iter().zip(&eff.lent).any(|(a, lent)| {
                        *lent && matches!(a, Expr::Var(n, _) if self.scope.resolve(n).is_some())
                    })
            };
            if let Some(eff) = sig.effects.as_ref().filter(|e| !self.ovr && moves(e)) {
                return self.lending_call(fi, sig.builtin_first, (eff, sig.one_object), args);
            }
            let caps_ok = !self.in_fn || sig.caps.missing_from(self.caps).is_pure();
            if !sig.builtin_first && args.len() == sig.nparams && caps_ok {
                return Ex::CallFn(Box::new(CallFn {
                    f: fi,
                    args: self.exprs(args),
                }));
            }
        }
        Ex::CallAny(Box::new(CallAny {
            name: name.into(),
            f,
            builtin_first: f.is_some_and(|fi| sigs[fi as usize].builtin_first),
            args: self.exprs(args),
        }))
    }

    fn lending_call(
        &mut self,
        f: u32,
        builtin_first: bool,
        (eff, one_object): (&FnEffects, bool),
        args: &'p [Expr],
    ) -> Ex {
        // The caller's places lent to the function, by argument position.
        let roots: Vec<Option<&str>> = args
            .iter()
            .enumerate()
            .map(|(i, arg)| {
                if eff.lent.get(i).copied().unwrap_or(false) {
                    effects::place_root(arg)
                } else {
                    None
                }
            })
            .collect();
        let args = args
            .iter()
            .zip(&roots)
            .map(|(arg, root)| {
                let Some(root) = *root else {
                    return LendArg::Value(self.expr(arg));
                };
                // The object itself goes into the call; only a variable of the caller's own
                // is moved there and back. An item may be gone from its place by then.
                let twice = roots.iter().filter(|r| **r == Some(root)).count() > 1;
                if one_object
                    && (twice || !matches!(arg, Expr::Var(n, _) if self.scope.resolve(n).is_some()))
                {
                    return LendArg::Value(self.expr(arg));
                }
                let place = self.place(arg);
                // A place the function cannot reach in any other way is moved into the
                // call. One it can also reach (a script-level name it mentions, or a
                // variable lent twice) keeps its value and gets the result afterwards.
                let twice = roots.iter().filter(|r| **r == Some(root)).count() > 1;
                let local = matches!(place.root, Some(VarRef::Local(_)));
                let moved = !twice && (local || !eff.touches.contains(root));
                LendArg::Place {
                    place,
                    name: root.into(),
                    moved,
                }
            })
            .collect();
        Ex::CallLend(Box::new(CallLend {
            f,
            builtin_first,
            args,
        }))
    }

    fn sub_unit(&mut self, stmts: &'p [Stmt]) -> Unit {
        // A button's action runs later, in a frame of its own: it sees no name of the view.
        let scope = std::mem::replace(&mut self.scope, Tracker::new());
        let block = self.block(stmts, false);
        let nslots = self.scope.max as usize;
        self.scope = scope;
        Unit {
            block,
            nslots,
            vm: None,
        }
    }

    fn ui_block(&mut self, stmts: &'p [UiStmt]) -> UiBlock {
        self.scope.push();
        let items = self.ui_items(stmts);
        let (lo, hi) = self.scope.pop();
        UiBlock { items, lo, hi }
    }

    fn ui_items(&mut self, stmts: &'p [UiStmt]) -> Vec<UiIr> {
        stmts
            .iter()
            .map(|stmt| match stmt {
                UiStmt::Title { expr, .. } => UiIr::Title(self.expr(expr)),
                UiStmt::Text { expr, .. } => UiIr::Text(self.expr(expr)),
                UiStmt::Badge { expr, .. } => UiIr::Badge(self.expr(expr)),
                UiStmt::Button { label, action, .. } => {
                    let label = self.expr(label);
                    let ButtonAction::Stmts(stmts) = action;
                    UiIr::Button {
                        label,
                        action: Arc::new(self.sub_unit(stmts)),
                    }
                }
                UiStmt::Slider {
                    label,
                    var_name,
                    min,
                    max,
                    ..
                } => {
                    let label = self.expr(label);
                    let var = self.place_var(var_name);
                    UiIr::Slider {
                        label,
                        var,
                        var_name: var_name.clone(),
                        min: self.expr(min),
                        max: self.expr(max),
                    }
                }
                UiStmt::Progress {
                    label, value, max, ..
                } => UiIr::Progress {
                    label: self.expr(label),
                    value: self.expr(value),
                    max: self.expr(max),
                },
                UiStmt::Container { kind, children, .. } => UiIr::Container {
                    kind: kind.clone(),
                    children: self.ui_block(children),
                },
                UiStmt::If {
                    cond,
                    then_body,
                    else_body,
                    ..
                } => UiIr::If {
                    cond: self.expr(cond),
                    then_body: self.ui_block(then_body),
                    else_body: self.ui_block(else_body),
                },
                UiStmt::Stmt(stmt) => {
                    if let Stmt::Assign { name, value, .. } = stmt {
                        if self.scope.resolve(name).is_none() {
                            return UiIr::State {
                                name: name.clone(),
                                value: self.expr(value),
                            };
                        }
                    }
                    UiIr::Stmt(self.stmt(stmt, false))
                }
            })
            .collect()
    }

    fn init_block(&mut self, stmts: &'p [UiStmt]) -> InitBlock {
        self.scope.push();
        let items = self.init_items(stmts);
        let (lo, hi) = self.scope.pop();
        InitBlock { items, lo, hi }
    }

    fn init_items(&mut self, stmts: &'p [UiStmt]) -> Vec<InitIr> {
        let mut items = Vec::new();
        for stmt in stmts {
            match stmt {
                UiStmt::Stmt(Stmt::Let { name, value, .. }) => {
                    let value = self.expr(value);
                    items.push(InitIr::Let(self.scope.declare(name), value));
                }
                UiStmt::Stmt(Stmt::Assign { name, value, .. }) => {
                    if self.scope.resolve(name).is_none() {
                        items.push(InitIr::State {
                            name: name.clone(),
                            value: self.expr(value),
                        });
                    }
                }
                UiStmt::Container { children, .. } => {
                    items.push(InitIr::Container(self.init_block(children)));
                }
                UiStmt::If {
                    cond,
                    then_body,
                    else_body,
                    ..
                } => {
                    let cond = self.expr(cond);
                    items.push(InitIr::If {
                        cond,
                        then_body: self.init_block(then_body),
                        else_body: self.init_block(else_body),
                    });
                }
                _ => {}
            }
        }
        items
    }
}

/// `true` when evaluating `expr` runs no function, method, model initializer, comprehension,
/// `print` or `secret`, so that it cannot change any variable.
fn is_call_free(expr: &Expr) -> bool {
    match expr {
        Expr::IntLit(..)
        | Expr::FloatLit(..)
        | Expr::BoolLit(..)
        | Expr::StrLit(..)
        | Expr::UnitLit(..)
        | Expr::QtyLit { .. }
        | Expr::Var(..) => true,
        Expr::StrInterp(parts, _) => parts.iter().all(|part| match part {
            InterpPart::Lit(_) => true,
            InterpPart::Expr(inner) => is_call_free(inner),
        }),
        Expr::Unary { expr, .. } => is_call_free(expr),
        Expr::Binary { left, right, .. } => is_call_free(left) && is_call_free(right),
        Expr::ListLit(items, _) => items.iter().all(is_call_free),
        Expr::MapLit(entries, _) => entries
            .iter()
            .all(|(k, v)| is_call_free(k) && is_call_free(v)),
        Expr::Cond {
            cond,
            then_expr,
            else_expr,
            ..
        } => is_call_free(cond) && is_call_free(then_expr) && is_call_free(else_expr),
        Expr::Range { start, end, .. } => is_call_free(start) && is_call_free(end),
        Expr::Index { target, index, .. } => is_call_free(target) && is_call_free(index),
        Expr::FieldAccess { target, .. } => is_call_free(target),
        Expr::Call { .. }
        | Expr::MethodCall { .. }
        | Expr::ModelInit { .. }
        | Expr::ListComp { .. }
        | Expr::Print { .. }
        | Expr::Secret { .. } => false,
    }
}

/// `true` for an expression that names a place: a variable, or a field or element of one.
fn is_place_expr(expr: &Expr) -> bool {
    match expr {
        Expr::Var(..) => true,
        Expr::Index { target, .. } | Expr::FieldAccess { target, .. } => is_place_expr(target),
        _ => false,
    }
}
