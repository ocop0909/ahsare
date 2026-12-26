//! Surface AST definitions for the bilingual Ahsare language.

use ahsare_ast::{CapabilityMask, DimVec};

/// A complete parsed Ahsare source module.
#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    /// Model (`model` / `yapı`) declarations in source order.
    pub models: Vec<ModelDecl>,
    /// Global `var` / `sync var` / `let` declarations in source order.
    pub globals: Vec<GlobalVarDecl>,
    /// Function (`fn` / `işlev`) declarations in source order.
    pub functions: Vec<FnDecl>,
    /// Interactive UI view (`view` / `ekran`) declarations in source order.
    pub views: Vec<ViewDecl>,
    /// HTTP route (`route` / `rota`) declarations in source order.
    pub routes: Vec<RouteDecl>,
    /// Optional top-level imperative statements executed when no explicit `main()` is invoked.
    pub top_stmts: Vec<Stmt>,
    /// The contract lines of the functions that have any, as the program wrote them.
    pub contracts: Vec<FnContract>,
    /// The `example` lines, each evaluated by a generated function.
    pub examples: Vec<ExampleDecl>,
}

/// One `requires` / `ensures` line.
#[derive(Clone, Debug, PartialEq)]
pub struct ContractLine {
    /// The condition, as the passes left it (in an `ensures` line `result` and `old(..)` are
    /// still as written).
    pub cond: Expr,
    /// The condition as the program wrote it.
    pub text: String,
    /// Source line of the contract line.
    pub line: usize,
}

/// The contract lines of one function.
#[derive(Clone, Debug, PartialEq)]
pub struct FnContract {
    /// The function that carries the lines.
    pub fn_name: String,
    /// Its `requires` / `gerektirir` lines, in source order.
    pub requires: Vec<ContractLine>,
    /// Its `ensures` / `sağlar` lines, in source order.
    pub ensures: Vec<ContractLine>,
}

/// One `example` / `örnek` line. Its function takes no arguments and returns `[holds]`, or
/// `[holds, left, right]` when the line compares two values.
#[derive(Clone, Debug, PartialEq)]
pub struct ExampleDecl {
    /// The generated function that evaluates the line.
    pub fn_name: String,
    /// The line as the program wrote it, without the word `example`.
    pub text: String,
    /// Source line of the example.
    pub line: usize,
    /// The comparison of a line that compares two values.
    pub op: Option<BinOp>,
    /// The function whose head holds the line, if it is not at the top level.
    pub of: Option<String>,
}

/// Field declaration inside a `model` / `yapı` block.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelFieldDecl {
    /// Field identifier.
    pub name: String,
    /// Optional static type annotation.
    pub ty: Option<TypeAnn>,
    /// Optional default value expression.
    pub default: Option<Expr>,
    /// 1-based source line.
    pub line: usize,
}

/// Top-level `model` / `yapı` struct declaration.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelDecl {
    /// Model type name.
    pub name: String,
    /// Declared fields in source order.
    pub fields: Vec<ModelFieldDecl>,
    /// 1-based source line.
    pub line: usize,
}

/// Optional static type annotation on bindings, parameters, or return types.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TypeAnn {
    Int64,
    Float64,
    Bool,
    Str,
    Unit,
    List,
    /// `List[Int]`: a list whose elements are all of one type.
    ListOf(Box<TypeAnn>),
    Map,
    Model(String),
    Qty(DimVec),
    Secret(Box<TypeAnn>),
}

/// Top-level global variable declaration (`var`, `değişken`, `sync var`, `eşzamanlı`, `let`, `tanım`).
#[derive(Clone, Debug, PartialEq)]
pub struct GlobalVarDecl {
    /// Variable identifier.
    pub name: String,
    /// Whether this variable was declared with `sync` / `eşzamanlı`.
    pub is_sync: bool,
    /// Optional explicit type annotation.
    pub ty: Option<TypeAnn>,
    /// Initializer expression.
    pub init: Expr,
    /// 1-based source line.
    pub line: usize,
}

/// Parameter in a function declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParamDecl {
    /// Parameter name.
    pub name: String,
    /// Optional explicit type annotation.
    pub ty: Option<TypeAnn>,
}

/// Function declaration (`fn` / `işlev`).
#[derive(Clone, Debug, PartialEq)]
pub struct FnDecl {
    /// Function name.
    pub name: String,
    /// Parameter declarations.
    pub params: Vec<ParamDecl>,
    /// Optional explicit return type annotation.
    pub return_type: Option<TypeAnn>,
    /// Declared capability mask (`uses` / `yetki`).
    pub capabilities: CapabilityMask,
    /// Function body statements.
    pub body: Vec<Stmt>,
    /// 1-based source line.
    pub line: usize,
}

/// Interactive UI view declaration (`view` / `ekran`).
#[derive(Clone, Debug, PartialEq)]
pub struct ViewDecl {
    /// View name (e.g. `AnaEkran`).
    pub name: String,
    /// Child UI statements inside this view.
    pub body: Vec<UiStmt>,
    /// 1-based source line.
    pub line: usize,
}

/// HTTP route declaration (`route` / `rota`).
#[derive(Clone, Debug, PartialEq)]
pub struct RouteDecl {
    /// Uppercase HTTP method (e.g. `"GET"`, `"POST"`).
    pub method: String,
    /// Route path string (e.g. `"/api/durum"`).
    pub path: String,
    /// Statements executed when this route is dispatched.
    pub body: Vec<Stmt>,
    /// 1-based source line.
    pub line: usize,
}

/// Action attached to a `Button` inside a `view` / `ekran` block.
#[derive(Clone, Debug, PartialEq)]
pub enum ButtonAction {
    /// Single statement or call executed on click (e.g. `|| sayac += 1`, `do: sayac = sayac + 1`, `artir()`).
    Stmts(Vec<Stmt>),
}

/// Statements allowed inside `view` / `ekran` blocks.
#[derive(Clone, Debug, PartialEq)]
pub enum UiStmt {
    /// `Title(expr)`
    Title { expr: Expr, line: usize },
    /// `Text(expr)`
    Text { expr: Expr, line: usize },
    /// `Badge(expr)`
    Badge { expr: Expr, line: usize },
    /// `Button(label, action)`
    Button {
        label: Expr,
        action: ButtonAction,
        line: usize,
    },
    /// `Slider(label, var_name, min..max)`
    Slider {
        label: Expr,
        var_name: String,
        min: Expr,
        max: Expr,
        line: usize,
    },
    /// `Progress(label, value, max)`
    Progress {
        label: Expr,
        value: Expr,
        max: Expr,
        line: usize,
    },
    /// Layout container (`Card:`, `VStack:`, `HStack:`)
    Container {
        kind: String,
        children: Vec<UiStmt>,
        line: usize,
    },
    /// Conditional UI rendering (`if` / `eğer`).
    If {
        cond: Expr,
        then_body: Vec<UiStmt>,
        else_body: Vec<UiStmt>,
        line: usize,
    },
    /// Imperative statement inside view (e.g. `let` / `var` helper).
    Stmt(Stmt),
}

/// Imperative statement in functions, routes, and button handlers.
#[derive(Clone, Debug, PartialEq)]
pub enum Stmt {
    /// `let x = expr` / `tanım x = expr` / `var x = expr` / `değişken x = expr`
    Let {
        name: String,
        ty: Option<TypeAnn>,
        value: Expr,
        line: usize,
    },
    /// `x = expr`
    Assign {
        name: String,
        value: Expr,
        line: usize,
    },
    /// `x += expr` or `x -= expr`
    CompoundAssign {
        name: String,
        op: CompoundOp,
        value: Expr,
        line: usize,
    },
    /// `target[index] = value` (or compound assignment)
    IndexAssign {
        target: Expr,
        index: Expr,
        op: Option<CompoundOp>,
        value: Expr,
        line: usize,
    },
    /// `target.field = value` (or compound assignment)
    FieldAssign {
        target: Expr,
        field: String,
        op: Option<CompoundOp>,
        value: Expr,
        line: usize,
    },
    /// `if cond:` / `eğer cond:` ... `else:` / `değilse:`
    If {
        cond: Expr,
        then_body: Vec<Stmt>,
        else_body: Vec<Stmt>,
        line: usize,
    },
    /// `while cond:` / `döngü cond:`
    While {
        cond: Expr,
        body: Vec<Stmt>,
        line: usize,
    },
    /// `for var in iter:` / `için var in iter:`
    For {
        var: String,
        iter: Expr,
        body: Vec<Stmt>,
        line: usize,
    },
    /// `return expr` / `döndür expr`
    Return { value: Option<Expr>, line: usize },
    /// Expression statement (e.g. function call or `print(...)`).
    Expr { expr: Expr, line: usize },
    /// `try:` / `dene:` block with an `except name:` / `yakala name:` handler. Runtime errors
    /// raised in `body` (including `raise`) run `handler` with `err_name` bound to the message.
    Try {
        body: Vec<Stmt>,
        err_name: Option<String>,
        handler: Vec<Stmt>,
        /// Catch only recoverable errors (see [`crate::error::LangError::is_recoverable`]);
        /// the rest pass through untouched. Set by `a else b`, never by `try`.
        recover_only: bool,
        line: usize,
    },
    /// `raise expr` / `fırlat expr`: stops with a runtime error whose message is `expr` as text.
    Raise { value: Expr, line: usize },
    /// `break` / `kır`: leaves the innermost loop. The parser accepts it only inside a loop.
    Break { line: usize },
    /// `continue` / `devam`: starts the next iteration of the innermost loop.
    Continue { line: usize },
}

/// Compound assignment operators.
// The shared `Assign` suffix is the public name of these variants since the first release.
#[allow(clippy::enum_variant_names)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CompoundOp {
    AddAssign,
    SubAssign,
    MulAssign,
    DivAssign,
    RemAssign,
}

impl CompoundOp {
    /// The binary operator `x op= y` applies: `x = x op y`.
    pub fn bin_op(self) -> BinOp {
        match self {
            CompoundOp::AddAssign => BinOp::Add,
            CompoundOp::SubAssign => BinOp::Sub,
            CompoundOp::MulAssign => BinOp::Mul,
            CompoundOp::DivAssign => BinOp::Div,
            CompoundOp::RemAssign => BinOp::Rem,
        }
    }
}

/// Unary operators.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,
    Not,
}

/// Binary operators.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

impl Stmt {
    /// 1-based source line of the statement.
    pub fn line(&self) -> usize {
        match self {
            Stmt::Let { line, .. }
            | Stmt::Assign { line, .. }
            | Stmt::CompoundAssign { line, .. }
            | Stmt::IndexAssign { line, .. }
            | Stmt::FieldAssign { line, .. }
            | Stmt::If { line, .. }
            | Stmt::While { line, .. }
            | Stmt::For { line, .. }
            | Stmt::Return { line, .. }
            | Stmt::Expr { line, .. }
            | Stmt::Try { line, .. }
            | Stmt::Raise { line, .. }
            | Stmt::Break { line }
            | Stmt::Continue { line } => *line,
        }
    }
}

impl BinOp {
    /// Symbolic string representation for diagnostics.
    pub fn as_str(self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Rem => "%",
            BinOp::Eq => "==",
            BinOp::Ne => "!=",
            BinOp::Lt => "<",
            BinOp::Le => "<=",
            BinOp::Gt => ">",
            BinOp::Ge => ">=",
            BinOp::And => "and",
            BinOp::Or => "or",
        }
    }
}

/// Segment inside an interpolated string literal.
#[derive(Clone, Debug, PartialEq)]
pub enum InterpPart {
    /// Literal text fragment.
    Lit(String),
    /// Embedded expression `{expr}`.
    Expr(Expr),
}

/// Expression node in the surface AST.
#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    /// 64-bit integer literal.
    IntLit(i64, usize),
    /// 64-bit float literal.
    FloatLit(f64, usize),
    /// Boolean literal (`true`/`doğru`/`false`/`yanlış`).
    BoolLit(bool, usize),
    /// Plain string literal without interpolation.
    StrLit(String, usize),
    /// String literal with `{expr}` interpolation parts.
    StrInterp(Vec<InterpPart>, usize),
    /// Unit literal `()`.
    UnitLit(usize),
    /// Physical/currency quantity literal (e.g. `100 USD`, `50 Meter`).
    QtyLit {
        raw: f64,
        dim: DimVec,
        label: String,
        line: usize,
    },
    /// Variable reference.
    Var(String, usize),
    /// Unary operation (`-x`, `not x`, `değil x`).
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
        line: usize,
    },
    /// Binary operation.
    Binary {
        op: BinOp,
        left: Box<Expr>,
        right: Box<Expr>,
        line: usize,
    },
    /// Function call `name(args...)`.
    Call {
        name: String,
        args: Vec<Expr>,
        line: usize,
    },
    /// Secret taint wrapper `secret(expr)` / `gizli(expr)`.
    Secret { expr: Box<Expr>, line: usize },
    /// Log sink `print(expr, ...)` / `yaz(expr, ...)`.
    Print { args: Vec<Expr>, line: usize },
    /// List literal `[e1, e2, ...]`.
    ListLit(Vec<Expr>, usize),
    /// Conditional expression `then_expr if cond else else_expr`; only the chosen branch runs.
    Cond {
        cond: Box<Expr>,
        then_expr: Box<Expr>,
        else_expr: Box<Expr>,
        line: usize,
    },
    /// List comprehension `[item for name in iter if cond]`; several names unpack each element
    /// (`[a * b for a, b in pairs]`).
    ListComp {
        item: Box<Expr>,
        vars: Vec<String>,
        iter: Box<Expr>,
        cond: Option<Box<Expr>>,
        line: usize,
    },
    /// Map literal `{k1: v1, k2: v2, ...}`.
    MapLit(Vec<(Expr, Expr)>, usize),
    /// Exclusive integer range `start..end`.
    Range {
        start: Box<Expr>,
        end: Box<Expr>,
        line: usize,
    },
    /// Indexing `target[index]`.
    Index {
        target: Box<Expr>,
        index: Box<Expr>,
        line: usize,
    },
    /// Field access `target.field`.
    FieldAccess {
        target: Box<Expr>,
        field: String,
        line: usize,
    },
    /// Method call `target.method(args...)`.
    MethodCall {
        target: Box<Expr>,
        method: String,
        args: Vec<Expr>,
        line: usize,
    },
    /// Model instantiation `Name(field: expr, ...)`.
    ModelInit {
        name: String,
        fields: Vec<(String, Expr)>,
        line: usize,
    },
}

/// Set in the line of a [`Expr::ListLit`] that Python writes as a tuple: `(a, b)`, `return a, b`.
/// Such a literal is a list to every pass, and makes a tuple when it runs.
const TUPLE_LINE: usize = 1 << (usize::BITS - 2);

/// The line of a tuple's literal.
pub(crate) fn tuple_line(line: usize) -> usize {
    line | TUPLE_LINE
}

/// Whether a list literal with this line is a tuple.
pub(crate) fn is_tuple_line(line: usize) -> bool {
    line & TUPLE_LINE != 0
}

/// Set by the parser in the line of a call of `any` or `all` whose one argument is a
/// generator written without square brackets (`any(f(x) for x in xs)`), in a program read
/// by Python's rules: Python stops taking its elements at the first one that settles the
/// answer. `habit_anyall` takes the mark out of every line (docs/DESIGN_V193.md).
pub(crate) const LAZY_CALL_LINE: usize = 1 << (usize::BITS - 3);
