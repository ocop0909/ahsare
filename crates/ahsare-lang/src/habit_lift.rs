//! Functions as values, functions inside functions and classes, written as in Python and
//! read as what Ahsare already has (docs/DESIGN_V24.md).
//!
//! Ahsare has no function values, no closures and no classes, and it gains none here. Each
//! of the three is rewritten, before the checker and every engine, into plain functions,
//! records and texts:
//!
//! - A function inside a function becomes a function of the program. The names of the
//!   outer function it reads are given to it as leading parameters at every call
//!   ("lambda lifting"). A list or a map it changes is the outer function's, because a
//!   function changes what it is given; setting an outer name (`nonlocal`) is not there.
//! - A function used as a value is its name as a text, or, when it reads names of the
//!   function it was written in, a list of that name and those values. A call of a value
//!   (`f(x)`, `ops[key](a, b)`) goes through `__py_call<n>`, a function written here for
//!   the program that tries each function the program uses as a value.
//! - A class is a `model` whose fields are the names its methods set on `self`, a function
//!   per method that takes the record first, and a function that makes the record and runs
//!   `__init__`. A method call is a call of that function; a function changes the record it
//!   is given, so a method changes the object it is called on.
//!
//! As everywhere in the habit passes, only a program that was an error reads differently.

use crate::ast::{
    BinOp, Expr, FnDecl, GlobalVarDecl, ModelDecl, ModelFieldDecl, ParamDecl, Program, Stmt,
};
use crate::habit_calls::{is_plain_default, Signature};
use crate::LangError;
use ahsare_ast::CapabilityMask;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// What the parser writes for a call of a value that is not a name: `__py_apply(value, args..)`.
pub(crate) const APPLY: &str = "__py_apply";

/// A function declared inside the function whose head is on `outer_line`.
pub(crate) struct Nested {
    pub outer_line: usize,
    pub decl: FnDecl,
}

/// A `class` as written.
pub(crate) struct ClassDecl {
    pub name: String,
    pub bases: Vec<String>,
    /// The methods, each with the parameters and defaults of its head (`self` included).
    pub methods: Vec<(FnDecl, Option<Signature>)>,
    /// Names set at the head of the class, with their values and lines.
    pub fields: Vec<(String, Option<Expr>, usize)>,
    pub dataclass: bool,
    /// Methods read without brackets (`@property`).
    pub properties: Vec<String>,
    /// Functions without `self`: `false` for `@staticmethod`, `true` for `@classmethod`.
    pub statics: Vec<(FnDecl, Option<Signature>, bool)>,
    pub line: usize,
}

/// One class's function for a method name.
#[derive(Clone)]
pub(crate) struct Method {
    pub class: String,
    pub function: String,
    /// The parameters after `self`.
    pub sig: Signature,
}

/// `return NotImplemented`: two objects that are not equal, or an operator the pair has not.
fn settle_not_implemented(body: &mut [Stmt], equality: bool) {
    for s in body {
        match s {
            Stmt::Return {
                value: Some(v),
                line,
            } if matches!(&*v, Expr::Var(n, _) if n == "NotImplemented") => {
                let line = *line;
                if equality {
                    *v = Expr::BoolLit(false, line);
                } else {
                    *s = Stmt::Raise {
                        value: Expr::StrLit(
                            "TypeError: unsupported operand types for this operator".into(),
                            line,
                        ),
                        line,
                    };
                }
            }
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                settle_not_implemented(then_body, equality);
                settle_not_implemented(else_body, equality);
            }
            Stmt::For { body, .. } | Stmt::While { body, .. } => {
                settle_not_implemented(body, equality)
            }
            Stmt::Try { body, handler, .. } => {
                settle_not_implemented(body, equality);
                settle_not_implemented(handler, equality);
            }
            _ => {}
        }
    }
}

/// The fields an `__eq__` compares, when comparing fields is all it does:
/// `return isinstance(other, P) and self.x == other.x`, `(self.x, self.y) == (other.x, ..)`.
fn compared_fields(eq: &FnDecl) -> Option<Vec<String>> {
    let [this, other] = eq.params.as_slice() else {
        return None;
    };
    let (this, other) = (this.name.as_str(), other.name.as_str());
    let field = |e: &Expr, of: &str| match e {
        Expr::FieldAccess { target, field, .. } if matches!(&**target, Expr::Var(n, _) if n == of) => {
            Some(field.clone())
        }
        _ => None,
    };
    // `isinstance(other, P)`, `type(self) == type(other)`: whether they are of one class.
    fn kind_test(e: &Expr) -> bool {
        match e {
            Expr::Call { name, .. } => name == "isinstance",
            Expr::Unary {
                op: crate::ast::UnaryOp::Not,
                expr,
                ..
            } => kind_test(expr),
            Expr::Binary { left, right, .. } => {
                let of = |e: &Expr| {
                    matches!(e, Expr::Call { name, .. } if name == "type")
                        || matches!(e, Expr::FieldAccess { field, .. } if field == "__class__")
                };
                of(left) && of(right)
            }
            _ => false,
        }
    }
    let mut out = Vec::new();
    let mut last = None;
    for s in &eq.body {
        match s {
            Stmt::Expr {
                expr: Expr::StrLit(..),
                ..
            } => {}
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } if kind_test(cond)
                && else_body.is_empty()
                && matches!(then_body.as_slice(), [Stmt::Return { value: Some(v), .. }]
                    if matches!(v, Expr::BoolLit(false, _))
                        || matches!(v, Expr::Var(n, _) if n == "NotImplemented")) => {}
            Stmt::Return { value: Some(v), .. } if last.is_none() => last = Some(v),
            _ => return None,
        }
    }
    let mut todo = vec![last?];
    while let Some(e) = todo.pop() {
        match e {
            Expr::Binary {
                op: BinOp::And,
                left,
                right,
                ..
            } => {
                todo.push(right);
                todo.push(left);
            }
            Expr::Binary {
                op: BinOp::Eq,
                left,
                right,
                ..
            } => {
                let mut pairs: Vec<(&Expr, &Expr)> = vec![(&**left, &**right)];
                if let (Expr::ListLit(a, _), Expr::ListLit(b, _)) = (&**left, &**right) {
                    if a.len() != b.len() {
                        return None;
                    }
                    pairs = a.iter().zip(b).collect();
                } else if kind_test(e) {
                    continue;
                }
                for (a, b) in pairs {
                    let name = match (field(a, this), field(b, other)) {
                        (Some(x), Some(y)) if x == y => x,
                        _ => match (field(a, other), field(b, this)) {
                            (Some(x), Some(y)) if x == y => x,
                            _ => return None,
                        },
                    };
                    out.push(name);
                }
            }
            e if kind_test(e) => {}
            _ => return None,
        }
    }
    (!out.is_empty()).then_some(out)
}

/// What the classes of a program became.
#[derive(Default)]
pub(crate) struct Classes {
    /// Every class that is a model now, with the classes it inherits from.
    pub parents: HashMap<String, Vec<String>>,
    /// Classes made by a function (`__py_new_<Name>`): those with an `__init__`.
    pub constructed: HashSet<String>,
    /// Classes that only name a kind of error (`class Missing(Exception): pass`).
    pub errors: HashSet<String>,
    /// The kind each of those comes from (docs/DESIGN_V26.md).
    pub error_bases: Vec<(String, String)>,
    /// The function that gives the message of an error whose class has an `__init__`.
    pub error_functions: HashMap<String, String>,
    /// The functions behind each method name.
    pub methods: BTreeMap<String, Vec<Method>>,
    /// The names of all `@property` methods.
    pub properties: BTreeSet<String>,
    /// The functions of `Name.make(..)`, by class and name.
    pub statics: HashMap<(String, String), String>,
    /// The values of `Name.LIMIT`, set at the head of a class.
    pub constants: HashMap<(String, String), Expr>,
    /// The fields of each class in the order it declares them, and whether its objects are
    /// equal only to themselves.
    /// Last: what tells two of its objects apart (`value::tell_apart`).
    pub orders: Vec<(String, Vec<String>, Expr)>,
    /// The classes over `Enum`, each with its members.
    pub enums: HashMap<String, Vec<Expr>>,
}

impl Classes {
    /// `name` and every class that inherits from it.
    pub(crate) fn family(&self, name: &str) -> Vec<&str> {
        let mut out: Vec<&str> = self
            .parents
            .iter()
            .filter(|(class, parents)| *class == name || parents.iter().any(|p| p == name))
            .map(|(class, _)| class.as_str())
            .collect();
        out.sort_unstable();
        out
    }
}

fn parse_error<T>(line: usize, msg: String) -> Result<T, LangError> {
    Err(LangError::ParseError { line, msg })
}

fn call(name: &str, args: Vec<Expr>, line: usize) -> Expr {
    Expr::Call {
        name: name.to_string(),
        args,
        line,
    }
}

fn var(name: &str, line: usize) -> Expr {
    Expr::Var(name.to_string(), line)
}

fn text(value: &str, line: usize) -> Expr {
    Expr::StrLit(value.to_string(), line)
}

fn eq(left: Expr, right: Expr, line: usize) -> Expr {
    Expr::Binary {
        op: BinOp::Eq,
        left: Box::new(left),
        right: Box::new(right),
        line,
    }
}

fn param(name: &str) -> ParamDecl {
    ParamDecl {
        name: name.to_string(),
        ty: None,
    }
}

fn function(name: String, params: Vec<ParamDecl>, body: Vec<Stmt>, line: usize) -> FnDecl {
    FnDecl {
        name,
        params,
        return_type: None,
        capabilities: CapabilityMask::PURE,
        body,
        line,
    }
}

fn is_error_name(name: &str) -> bool {
    name == "Exception"
        || name == "BaseException"
        || (name.len() > 5 && (name.ends_with("Error") || name.ends_with("Exception")))
}

/// Methods the language or the habit passes have for lists, maps and texts: a class's
/// method of one of these names is found by looking at the value it is called on.
pub(crate) fn is_plain_method(name: &str) -> bool {
    crate::stdlib::is_mutating_list_method(name)
        || matches!(
            name,
            "get"
                | "keys"
                | "values"
                | "items"
                | "join"
                | "split"
                | "upper"
                | "lower"
                | "trim"
                | "strip"
                | "lstrip"
                | "rstrip"
                | "contains"
                | "index"
                | "count"
                | "find"
                | "rfind"
                | "replace"
                | "slice"
                | "starts_with"
                | "ends_with"
                | "startswith"
                | "endswith"
                | "update"
                | "copy"
                | "clear"
                | "extend"
                | "add"
                | "discard"
                | "union"
                | "intersection"
                | "difference"
                | "read"
                | "write"
                | "close"
                | "flush"
                | "readline"
                | "readlines"
                | "setdefault"
                | "popleft"
                | "appendleft"
                | "len"
                | "lines"
                | "chars"
                | "repeat"
                | "format"
        )
}

fn each_stmt(stmts: &[Stmt], f: &mut dyn FnMut(&Stmt)) {
    for s in stmts {
        f(s);
        match s {
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                each_stmt(then_body, f);
                each_stmt(else_body, f);
            }
            Stmt::While { body, .. } | Stmt::For { body, .. } => each_stmt(body, f),
            Stmt::Try { body, handler, .. } => {
                each_stmt(body, f);
                each_stmt(handler, f);
            }
            _ => {}
        }
    }
}

/// The names a body sets: assigned, a loop's variable, an error's name.
fn assigned(stmts: &[Stmt], out: &mut BTreeSet<String>) {
    each_stmt(stmts, &mut |s| match s {
        Stmt::Let { name, .. } | Stmt::Assign { name, .. } | Stmt::CompoundAssign { name, .. } => {
            out.insert(name.clone());
        }
        Stmt::For { var, .. } => {
            out.insert(var.clone());
        }
        Stmt::Try {
            err_name: Some(name),
            ..
        } => {
            out.insert(name.clone());
        }
        _ => {}
    });
}

/// The names a body reads as values or calls, and the variables its comprehensions bind.
fn names_in(body: &mut [Stmt], read: &mut BTreeSet<String>, bound: &mut BTreeSet<String>) {
    crate::desugar::walk_stmts(body, &mut |e| match e {
        Expr::Var(name, _) => {
            read.insert(name.clone());
        }
        Expr::Call { name, .. } => {
            read.insert(name.clone());
        }
        Expr::ListComp { vars, .. } => bound.extend(vars.iter().cloned()),
        _ => {}
    });
}

/// A function as a value: its name, or the name with the values it reads from where it
/// was written.
fn function_value(name: &str, captures: &[String], line: usize) -> Expr {
    if captures.is_empty() {
        return text(name, line);
    }
    let mut items = vec![text(name, line)];
    items.extend(captures.iter().map(|c| var(c, line)));
    Expr::ListLit(items, line)
}

fn each_block(body: &mut [Stmt], f: &mut dyn FnMut(&mut Stmt)) {
    for s in body {
        f(s);
        match s {
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                each_block(then_body, f);
                each_block(else_body, f);
            }
            Stmt::For { body, .. } | Stmt::While { body, .. } => each_block(body, f),
            Stmt::Try { body, handler, .. } => {
                each_block(body, f);
                each_block(handler, f);
            }
            _ => {}
        }
    }
}

/// Every body of the program: its functions, its script, and the methods of its classes.
fn each_body(program: &mut Program, classes: &mut [ClassDecl], f: &mut dyn FnMut(&mut [Stmt])) {
    for decl in &mut program.functions {
        f(&mut decl.body);
    }
    f(&mut program.top_stmts);
    for c in classes {
        for (decl, _) in &mut c.methods {
            f(&mut decl.body);
        }
        for (decl, _, _) in &mut c.statics {
            f(&mut decl.body);
        }
    }
}

/// `class Job: made = 0` .. `Job.made += 1`: one value for the whole class, kept as a name of
/// the program. So is a list or a map at the head of a class, which its objects share. An
/// attribute that objects are also given a value of their own for (`self.made = ..`) stays a
/// field with a first value.
fn shared_attributes(program: &mut Program, classes: &mut [ClassDecl]) {
    let kinds: HashSet<String> = classes.iter().map(|c| c.name.clone()).collect();
    // Names given a value through a class, and through anything else.
    let (mut of_class, mut of_object) = (HashSet::new(), HashSet::new());
    each_body(program, classes, &mut |body| {
        each_block(body, &mut |s| {
            if let Stmt::FieldAssign { target, field, .. } = s {
                let class = matches!(target, Expr::Var(n, _) if kinds.contains(n) || n == "cls");
                if class {
                    of_class.insert(field.clone());
                } else {
                    of_object.insert(field.clone());
                }
            }
        });
    });
    let mut count: HashMap<String, usize> = HashMap::new();
    for c in classes.iter() {
        for (name, _, _) in &c.fields {
            *count.entry(name.clone()).or_default() += 1;
        }
    }
    let mut shared: HashMap<String, String> = HashMap::new();
    for c in classes.iter_mut() {
        if c.dataclass
            || c.bases
                .iter()
                .any(|b| b.contains("Enum") || is_error_name(b))
        {
            continue;
        }
        let class = c.name.clone();
        c.fields.retain(|(name, value, line)| {
            let one = count.get(name) == Some(&1) && !of_object.contains(name);
            let made = match value {
                Some(Expr::ListLit(items, _)) => items.iter().all(is_plain_default),
                Some(Expr::MapLit(items, _)) => items
                    .iter()
                    .all(|(k, v)| is_plain_default(k) && is_plain_default(v)),
                Some(Expr::Call { name, args, .. }) => {
                    matches!(name.as_str(), "set" | "dict" | "list") && args.is_empty()
                }
                _ => false,
            };
            let plain = of_class.contains(name) && value.as_ref().is_some_and(is_plain_default);
            if !one || !(made || plain) {
                return true;
            }
            let global = format!("__py_k_{class}_{name}");
            program.globals.push(GlobalVarDecl {
                name: global.clone(),
                is_sync: false,
                ty: None,
                init: value.clone().unwrap_or(Expr::UnitLit(*line)),
                line: *line,
            });
            shared.insert(name.clone(), global);
            false
        });
    }
    if shared.is_empty() {
        return;
    }
    each_body(program, classes, &mut |body| {
        crate::desugar::walk_stmts(body, &mut |e| {
            if let Expr::FieldAccess { field, line, .. } = e {
                if let Some(global) = shared.get(field.as_str()) {
                    *e = var(global, *line);
                }
            }
        });
        each_block(body, &mut |s| {
            if let Stmt::FieldAssign {
                field,
                op,
                value,
                line,
                ..
            } = s
            {
                if let Some(global) = shared.get(field.as_str()) {
                    let (name, line) = (global.clone(), *line);
                    let value = std::mem::replace(value, Expr::UnitLit(line));
                    *s = match op {
                        Some(op) => Stmt::CompoundAssign {
                            name,
                            op: *op,
                            value,
                            line,
                        },
                        None => Stmt::Assign { name, value, line },
                    };
                }
            }
        });
    });
}

/// Turns the classes into models and functions. Runs before the calls of the program are
/// read, so that `Name(..)` and `value.method(..)` find their parameters.
pub(crate) fn declare_classes(
    program: &mut Program,
    classes: Vec<ClassDecl>,
    sigs: &mut Vec<Signature>,
    python: bool,
) -> Result<Classes, LangError> {
    let mut classes = classes;
    if python {
        shared_attributes(program, &mut classes);
    }
    let mut out = Classes::default();
    let mut fields_of: HashMap<String, Vec<(String, Option<Expr>)>> = HashMap::new();
    let mut table_of: HashMap<String, BTreeMap<String, Method>> = HashMap::new();
    // Of each `__eq__`, the fields it compares (`None`: it does more).
    let mut equalities: HashMap<String, Option<Vec<String>>> = HashMap::new();
    for class in classes {
        let line = class.line;
        if class
            .bases
            .iter()
            .any(|b| is_error_name(b) || out.errors.contains(b))
        {
            if let Some(base) = class
                .bases
                .iter()
                .find(|b| is_error_name(b) || out.errors.contains(*b))
            {
                out.error_bases.push((class.name.clone(), base.clone()));
            }
            if let Some(made) = error_function(program, &class, sigs)? {
                out.error_functions.insert(class.name.clone(), made);
            } else if let Some(above) = class
                .bases
                .iter()
                .find_map(|b| out.error_functions.get(b).cloned())
            {
                out.error_functions.insert(class.name.clone(), above);
            }
            out.errors.insert(class.name);
            continue;
        }
        if class
            .bases
            .iter()
            .any(|b| matches!(b.as_str(), "Enum" | "IntEnum" | "StrEnum"))
        {
            enum_members(class, &mut out)?;
            continue;
        }
        if out.parents.contains_key(&class.name)
            || program.models.iter().any(|m| m.name == class.name)
        {
            return parse_error(line, format!("`{}` is declared twice", class.name));
        }
        let mut fields: Vec<(String, Option<Expr>)> = Vec::new();
        let mut table: BTreeMap<String, Method> = BTreeMap::new();
        let mut ancestors: Vec<String> = Vec::new();
        let add_field =
            |fields: &mut Vec<(String, Option<Expr>)>, name: &str, default: Option<Expr>| {
                if !fields.iter().any(|(have, _)| have == name) {
                    fields.push((name.to_string(), default));
                }
            };
        for base in class.bases.iter().filter(|b| {
            *b != "object"
                && (fields_of.contains_key(*b) || !matches!(b.as_str(), "ABC" | "Protocol"))
        }) {
            let (Some(base_fields), Some(base_table)) = (fields_of.get(base), table_of.get(base))
            else {
                return parse_error(
                    line,
                    format!(
                        "The class `{}` inherits from `{base}`, which is not a class declared above it",
                        class.name
                    ),
                );
            };
            for (name, default) in base_fields {
                add_field(&mut fields, name, default.clone());
            }
            table.extend(base_table.clone());
            ancestors.push(base.clone());
            ancestors.extend(out.parents.get(base).cloned().unwrap_or_default());
        }
        let inherited = table.clone();
        for (name, default, _) in &class.fields {
            let default = &default.as_ref().map(field_default);
            // A dataclass's field without a value must be given; any other name set at
            // the head of a class is a field every object starts with.
            let default = match default {
                Some(d) => Some(d.clone()),
                None if class.dataclass => None,
                None => Some(Expr::UnitLit(line)),
            };
            // The class's own first value stands in place of the one it inherits.
            match fields.iter_mut().find(|(have, _)| have == name) {
                Some(have) => have.1 = default,
                None => fields.push((name.clone(), default)),
            }
        }
        for (name, default, _) in &class.fields {
            if let Some(d) = default.as_ref().filter(|d| is_plain_default(d)) {
                out.constants
                    .insert((class.name.clone(), name.clone()), d.clone());
            }
        }
        for ancestor in &ancestors {
            let above: Vec<_> = out
                .statics
                .iter()
                .filter(|((c, _), _)| c == ancestor)
                .map(|((_, m), f)| (m.clone(), f.clone()))
                .collect();
            for (m, f) in above {
                out.statics.entry((class.name.clone(), m)).or_insert(f);
            }
        }
        for (decl, _, _) in &class.statics {
            out.statics.insert(
                (class.name.clone(), decl.name.clone()),
                format!("__py_s_{}_{}", class.name, decl.name),
            );
        }
        out.properties.extend(class.properties.iter().cloned());
        for (mut decl, sig, of_class) in class.statics {
            let function_name = format!("__py_s_{}_{}", class.name, decl.name);
            decl.name = function_name.clone();
            let mut sig = sig.unwrap_or(Signature {
                name: function_name.clone(),
                params: decl.params.iter().map(|p| p.name.clone()).collect(),
                defaults: vec![None; decl.params.len()],
                python: true,
                rest: None,
                kw: None,
            });
            if of_class && !decl.params.is_empty() {
                // `cls(..)`, `cls.LIMIT`, `cls.other()`: the class's own name.
                let cls = decl.params.remove(0).name;
                sig.params.remove(0);
                sig.defaults.remove(0);
                let own = class.name.clone();
                crate::desugar::walk_stmts(&mut decl.body, &mut |e| match e {
                    Expr::Call { name, .. } if *name == cls => *name = own.clone(),
                    Expr::Var(name, _) if *name == cls => *name = own.clone(),
                    _ => {}
                });
            }
            sig.name = function_name;
            sigs.push(sig);
            program.functions.push(decl);
        }
        for (mut decl, sig) in class.methods {
            let Some(this) = decl.params.first().map(|p| p.name.clone()) else {
                return parse_error(
                    decl.line,
                    format!(
                        "The method `{}` of `{}` takes no `self`: a method's first parameter is the object it is called on",
                        decl.name, class.name
                    ),
                );
            };
            // Every name a method sets on `self` is a field.
            each_stmt(&decl.body, &mut |s| {
                if let Stmt::FieldAssign { target, field, .. } = s {
                    if matches!(target, Expr::Var(n, _) if *n == this) {
                        add_field(&mut fields, field, Some(Expr::UnitLit(line)));
                    }
                }
            });
            // `super().method(..)`: the method of the class above.
            crate::desugar::walk_stmts(&mut decl.body, &mut |e| {
                let Expr::MethodCall {
                    target,
                    method,
                    args,
                    line,
                } = e
                else {
                    return;
                };
                if !matches!(&**target, Expr::Call { name, args, .. } if name == "super" && args.is_empty())
                {
                    return;
                }
                *e = match inherited.get(method.as_str()) {
                    Some(above) => {
                        let mut all = vec![var(&this, *line)];
                        all.append(args);
                        call(&above.function, all, *line)
                    }
                    // `super().__init__()` above a class without one: nothing to run.
                    None => Expr::UnitLit(*line),
                };
            });
            let function_name = format!("__py_c_{}_{}", class.name, decl.name);
            let method_name = std::mem::replace(&mut decl.name, function_name.clone());
            if method_name == "__eq__" {
                equalities.insert(function_name.clone(), compared_fields(&decl));
            }
            settle_not_implemented(&mut decl.body, method_name == "__eq__");
            let params: Vec<String> = decl.params[1..].iter().map(|p| p.name.clone()).collect();
            let (rest, kw) = match &sig {
                Some(sig) => (sig.rest.clone(), sig.kw.clone()),
                None => (None, None),
            };
            let defaults = match sig {
                Some(sig) if sig.defaults.len() == params.len() + 1 => sig.defaults[1..].to_vec(),
                _ => vec![None; params.len()],
            };
            table.insert(
                method_name,
                Method {
                    class: class.name.clone(),
                    function: function_name.clone(),
                    sig: Signature {
                        name: function_name,
                        params,
                        defaults,
                        python: true,
                        rest,
                        kw,
                    },
                },
            );
            program.functions.push(decl);
        }
        out.orders.push((
            class.name.clone(),
            fields.iter().map(|(name, _)| name.clone()).collect(),
            match table.get("__eq__") {
                Some(eq) => match equalities.get(&eq.function) {
                    Some(Some(names)) => Expr::ListLit(
                        names.iter().map(|n| Expr::StrLit(n.clone(), 0)).collect(),
                        0,
                    ),
                    _ => Expr::UnitLit(0),
                },
                None => Expr::BoolLit(!class.dataclass, 0),
            },
        ));
        program.models.push(ModelDecl {
            name: class.name.clone(),
            fields: fields
                .iter()
                .map(|(name, default)| ModelFieldDecl {
                    name: name.clone(),
                    ty: None,
                    default: default.clone(),
                    line,
                })
                .collect(),
            line,
        });
        match table.get("__init__") {
            // `Name(a, b)`: a record with every field at its first value, given to
            // `__init__` with the arguments.
            Some(init) => {
                let this = "__py_self";
                let mut args = vec![var(this, line)];
                args.extend(init.sig.params.iter().map(|p| var(p, line)));
                // An `__init__` that only sets fields from its arguments: the record made
                // with those fields at once (docs/DESIGN_V168.md).
                let made_at_once = program
                    .functions
                    .iter()
                    .find(|f| f.name == init.function)
                    .and_then(fields_set_at_once);
                let body = match made_at_once {
                    Some(fields) => vec![Stmt::Return {
                        value: Some(Expr::ModelInit {
                            name: class.name.clone(),
                            fields,
                            line,
                        }),
                        line,
                    }],
                    None => vec![
                        Stmt::Assign {
                            name: this.to_string(),
                            value: Expr::ModelInit {
                                name: class.name.clone(),
                                fields: Vec::new(),
                                line,
                            },
                            line,
                        },
                        Stmt::Expr {
                            expr: call(&init.function, args, line),
                            line,
                        },
                        Stmt::Return {
                            value: Some(var(this, line)),
                            line,
                        },
                    ],
                };
                program.functions.push(function(
                    format!("__py_new_{}", class.name),
                    init.sig.params.iter().map(|p| param(p)).collect(),
                    body,
                    line,
                ));
                sigs.push(Signature {
                    name: class.name.clone(),
                    params: init.sig.params.clone(),
                    defaults: init.sig.defaults.clone(),
                    python: true,
                    rest: init.sig.rest.clone(),
                    kw: init.sig.kw.clone(),
                });
                out.constructed.insert(class.name.clone());
            }
            // Without `__init__` the model's own `Name(a, b)` makes the record; the
            // fields can be given by name as well.
            // `__post_init__` of a dataclass: called on the record its fields made.
            None if class.dataclass && table.contains_key("__post_init__") => {
                let after = table["__post_init__"].function.clone();
                let this = "__py_self";
                let names: Vec<String> = fields.iter().map(|(name, _)| name.clone()).collect();
                let body = vec![
                    Stmt::Assign {
                        name: this.to_string(),
                        value: Expr::ModelInit {
                            name: class.name.clone(),
                            fields: names.iter().map(|n| (n.clone(), var(n, line))).collect(),
                            line,
                        },
                        line,
                    },
                    Stmt::Expr {
                        expr: call(&after, vec![var(this, line)], line),
                        line,
                    },
                    Stmt::Return {
                        value: Some(var(this, line)),
                        line,
                    },
                ];
                program.functions.push(function(
                    format!("__py_new_{}", class.name),
                    names.iter().map(|p| param(p)).collect(),
                    body,
                    line,
                ));
                sigs.push(Signature {
                    name: class.name.clone(),
                    defaults: fields.iter().map(|(_, default)| default.clone()).collect(),
                    params: names,
                    python: true,
                    rest: None,
                    kw: None,
                });
                out.constructed.insert(class.name.clone());
            }
            None => sigs.push(Signature {
                name: class.name.clone(),
                params: fields.iter().map(|(name, _)| name.clone()).collect(),
                defaults: fields.iter().map(|(_, default)| default.clone()).collect(),
                python: true,
                rest: None,
                kw: None,
            }),
        }
        for (method, how) in &table {
            let all = out.methods.entry(method.clone()).or_default();
            all.retain(|m| m.class != class.name);
            all.push(Method {
                class: class.name.clone(),
                ..how.clone()
            });
        }
        out.parents.insert(class.name.clone(), ancestors);
        fields_of.insert(class.name.clone(), fields);
        table_of.insert(class.name, table);
    }
    Ok(out)
}

/// `field(default_factory=list)`, `field(default=3)` of a dataclass: the first value itself.
fn field_default(e: &Expr) -> Expr {
    let Expr::Call { name, args, line } = e else {
        return e.clone();
    };
    if name != "field" {
        return e.clone();
    }
    for a in args {
        match crate::habit_calls::named_parts(a) {
            Some(("default", v)) => return v.clone(),
            Some(("default_factory", v)) => {
                if let Some((params, body)) = crate::habit_calls::lambda_parts(v) {
                    if params.is_empty() {
                        return body;
                    }
                }
                return match v {
                    Expr::Var(n, _) => match n.as_str() {
                        "list" => Expr::ListLit(Vec::new(), *line),
                        "dict" => Expr::MapLit(Vec::new(), *line),
                        made => call(made, Vec::new(), *line),
                    },
                    _ => e.clone(),
                };
            }
            _ => {}
        }
    }
    e.clone()
}

/// `class Color(Enum): RED = 1`: each member is an object of the library's with its class,
/// its name and its value; `Color.RED` stands for it wherever it is written.
fn enum_members(class: ClassDecl, out: &mut Classes) -> Result<(), LangError> {
    if let Some((decl, _)) = class.methods.first() {
        return parse_error(
            decl.line,
            format!(
                "`{}` is an Enum: it holds names and values, and methods like `{}` are not there; write a function that takes the member",
                class.name, decl.name
            ),
        );
    }
    let mut all = Vec::new();
    let mut last = 0i64;
    for (name, value, line) in &class.fields {
        let value = match value {
            Some(Expr::Call { name, args, line }) if name == "auto" && args.is_empty() => {
                Expr::IntLit(last + 1, *line)
            }
            Some(v) => v.clone(),
            None => continue,
        };
        if let Expr::IntLit(n, _) = value {
            last = n;
        }
        let member = call(
            "__pl_enum_Member",
            vec![text(&class.name, *line), text(name, *line), value],
            *line,
        );
        out.constants
            .insert((class.name.clone(), name.clone()), member.clone());
        all.push(member);
    }
    out.enums.insert(class.name, all);
    Ok(())
}

/// The fields an `__init__` sets, in its order, when its body is only `self.f = value` lines
/// (and a text of its own at the top) with every field set once and no value naming `self`:
/// a record made with them gives the same object. `None` for any other `__init__`.
fn fields_set_at_once(init: &FnDecl) -> Option<Vec<(String, Expr)>> {
    let this = init.params.first()?.name.as_str();
    let mut fields: Vec<(String, Expr)> = Vec::new();
    for (n, s) in init.body.iter().enumerate() {
        match s {
            Stmt::Expr {
                expr: Expr::StrLit(..),
                ..
            } if n == 0 => {}
            Stmt::FieldAssign {
                target: Expr::Var(t, _),
                field,
                op: None,
                value,
                ..
            } if t == this && !fields.iter().any(|(f, _)| f == field) => {
                let mut names_self = false;
                crate::desugar::walk_expr(&mut value.clone(), &mut |e| {
                    if matches!(e, Expr::Var(v, _) if v == this) {
                        names_self = true;
                    }
                });
                if names_self {
                    return None;
                }
                fields.push((field.clone(), value.clone()));
            }
            _ => return None,
        }
    }
    Some(fields)
}

/// An error class with an `__init__`: a function with its parameters that gives the message
/// `super().__init__(..)` is given and keeps what is set on `self`, so that
/// `except Refused as e: e.code` finds it.
fn error_function(
    program: &mut Program,
    class: &ClassDecl,
    sigs: &mut Vec<Signature>,
) -> Result<Option<String>, LangError> {
    if let Some((decl, _)) = class
        .methods
        .iter()
        .find(|(d, _)| d.name != "__init__" || d.params.is_empty())
    {
        return parse_error(
            decl.line,
            format!(
                "`{}` is a kind of error: its class may have an `__init__`, and no other method like `{}`",
                class.name, decl.name
            ),
        );
    }
    let Some((decl, sig)) = class.methods.first() else {
        return Ok(None);
    };
    const MESSAGE: &str = "__py_text";
    let line = decl.line;
    let this = decl.params[0].name.clone();
    let mut body = decl.body.clone();
    let mut fields: BTreeSet<String> = BTreeSet::new();
    let held = |field: &str| format!("__py_f_{field}");
    fn each(body: &mut [Stmt], f: &mut dyn FnMut(&mut Stmt)) {
        for s in body {
            f(s);
            match s {
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    each(then_body, f);
                    each(else_body, f);
                }
                Stmt::For { body, .. } | Stmt::While { body, .. } => each(body, f),
                _ => {}
            }
        }
    }
    each(&mut body, &mut |s| {
        // The mark a line that is only a value carries.
        if let Stmt::Expr {
            expr: Expr::Call { name, args, .. },
            line,
        } = s
        {
            if name == crate::desugar::SHOW_MARK && args.len() == 1 {
                *s = Stmt::Expr {
                    expr: args.remove(0),
                    line: *line,
                };
            }
        }
        let new = match s {
            Stmt::FieldAssign {
                target: Expr::Var(n, _),
                field,
                op: None,
                value,
                line,
            } if *n == this => {
                fields.insert(field.clone());
                Stmt::Assign {
                    name: held(field),
                    value: value.clone(),
                    line: *line,
                }
            }
            Stmt::Expr {
                expr:
                    Expr::MethodCall {
                        target,
                        method,
                        args,
                        ..
                    },
                line,
            } if method == "__init__"
                && matches!(&**target, Expr::Call { name, .. } if name == "super") =>
            {
                Stmt::Assign {
                    name: MESSAGE.into(),
                    value: args.first().cloned().unwrap_or(text("", *line)),
                    line: *line,
                }
            }
            _ => return,
        };
        *s = new;
    });
    crate::desugar::walk_stmts(&mut body, &mut |e| {
        if let Expr::FieldAccess {
            target,
            field,
            line,
        } = e
        {
            if matches!(&**target, Expr::Var(n, _) if *n == this) {
                *e = var(&held(field), *line);
            }
        }
    });
    let params: Vec<ParamDecl> = decl.params[1..].to_vec();
    // Without a call of `super().__init__` Python shows the arguments.
    let shown = match params.as_slice() {
        [] => text("", line),
        [one] => var(&one.name, line),
        more => Expr::ListLit(more.iter().map(|p| var(&p.name, line)).collect(), line),
    };
    let mut all = vec![Stmt::Assign {
        name: MESSAGE.into(),
        value: shown,
        line,
    }];
    all.extend(fields.iter().map(|f| Stmt::Assign {
        name: held(f),
        value: Expr::UnitLit(line),
        line,
    }));
    all.extend(body);
    all.push(Stmt::Return {
        value: Some(call(
            "__py_keep",
            vec![
                var(MESSAGE, line),
                Expr::MapLit(
                    fields
                        .iter()
                        .map(|f| (text(f, line), var(&held(f), line)))
                        .collect(),
                    line,
                ),
            ],
            line,
        )),
        line,
    });
    let name = format!("__py_e_{}", class.name);
    let defaults = match sig {
        Some(s) if s.defaults.len() == params.len() + 1 => s.defaults[1..].to_vec(),
        _ => vec![None; params.len()],
    };
    sigs.push(Signature {
        name: name.clone(),
        params: params.iter().map(|p| p.name.clone()).collect(),
        defaults,
        python: true,
        rest: sig.as_ref().and_then(|s| s.rest.clone()),
        kw: sig.as_ref().and_then(|s| s.kw.clone()),
    });
    program
        .functions
        .push(function(name.clone(), params, all, line));
    Ok(Some(name))
}

/// The function a method call is: the class's own when one class has a method of that
/// name and no list, map or text does; otherwise a function that looks at the value.
pub(crate) fn method_function(
    classes: &Classes,
    method: &str,
    argc: usize,
    wanted: &mut BTreeSet<(String, usize)>,
) -> Option<String> {
    let all = classes.methods.get(method)?;
    if all.len() == 1 && !is_plain_method(method) {
        return Some(all[0].function.clone());
    }
    wanted.insert((method.to_string(), argc));
    Some(format!("__py_m_{method}_{argc}"))
}

/// The function `__py_m_<method>_<n>(self, a1, ..)`: the class's method for a record of a
/// class that has one, and otherwise `otherwise`, the call a list, map or text takes.
pub(crate) fn method_dispatcher(classes: &Classes, method: &str, argc: usize) -> FnDecl {
    let line = 0;
    let this = "__py_self";
    let args: Vec<String> = (1..=argc).map(|i| format!("__py_a{i}")).collect();
    let arg_values = || args.iter().map(|a| var(a, line)).collect::<Vec<_>>();
    let mut body = vec![Stmt::Assign {
        name: "__py_t".to_string(),
        value: call("type", vec![var(this, line)], line),
        line,
    }];
    for m in classes.methods.get(method).into_iter().flatten() {
        let mut all = vec![var(this, line)];
        all.extend(arg_values());
        // A method called with fewer arguments than it has gets its defaults.
        all.extend(
            m.sig
                .defaults
                .iter()
                .skip(argc)
                .map(|d| d.clone().unwrap_or(Expr::UnitLit(line))),
        );
        if all.len() != m.sig.params.len() + 1 {
            continue;
        }
        body.push(Stmt::If {
            cond: eq(var("__py_t", line), text(&m.class, line), line),
            then_body: vec![Stmt::Return {
                value: Some(call(&m.function, all, line)),
                line,
            }],
            else_body: Vec::new(),
            line,
        });
    }
    if is_plain_method(method) {
        let plain = Expr::MethodCall {
            target: Box::new(var(this, line)),
            method: method.to_string(),
            args: arg_values(),
            line,
        };
        if crate::stdlib::is_mutating_list_method(method) && method != "pop" {
            body.push(Stmt::Expr { expr: plain, line });
        } else {
            body.push(Stmt::Return {
                value: Some(plain),
                line,
            });
        }
    } else {
        body.push(Stmt::Raise {
            value: Expr::Binary {
                op: BinOp::Add,
                left: Box::new(text(
                    &format!("No class has a method `.{method}()` with {argc} argument(s) for a value of type "),
                    line,
                )),
                right: Box::new(var("__py_t", line)),
                line,
            },
            line,
        });
    }
    let mut params = vec![param(this)];
    params.extend(args.iter().map(|a| param(a)));
    function(format!("__py_m_{method}_{argc}"), params, body, line)
}

/// A function of the library that can stand as a value, with its number of arguments.
fn library_arity(name: &str) -> Option<usize> {
    Some(match name {
        "len" | "str" | "int" | "float" | "abs" | "sum" | "sorted" | "reversed" | "type"
        | "any" | "all" | "round" | "floor" | "ceil" | "sqrt" => 1,
        "min" | "max" | "gcd" | "lcm" | "pow" | "zip" => 2,
        _ => return None,
    })
}

/// A function the program uses as a value.
pub(crate) struct Candidate {
    /// How many values it carries from where it was written.
    captures: usize,
    /// Its parameters after those, with their defaults.
    params: usize,
    defaults: Vec<Option<Expr>>,
    /// `*rest` and `**named` among its parameters (after those carried), and the names of
    /// its parameters when its head is known (docs/DESIGN_V33.md).
    rest: Option<usize>,
    kw: Option<usize>,
    names: Vec<String>,
}

impl Candidate {
    /// How many parameters take arguments without a name: those before `*rest`.
    fn positional(&self) -> usize {
        (0..self.params)
            .filter(|&i| Some(i) != self.rest && Some(i) != self.kw)
            .filter(|&i| self.rest.is_none_or(|r| i < r))
            .count()
    }
}

/// The rest of the work, after the calls of the program are read: functions inside
/// functions, `lambda` values, functions as values, calls of values.
pub(crate) fn lift_values(
    program: &mut Program,
    sigs: &[Signature],
    classes: &Classes,
    mut candidates: BTreeMap<String, Candidate>,
    lifts: bool,
) -> Result<(), LangError> {
    let is_built_in = |name: &str| {
        crate::stdlib::is_stdlib_function(name)
            || crate::resolve::is_interp_builtin(name)
            || crate::pyrt::is_builtin(name)
            || matches!(name, "fmt" | "print")
    };
    // One look over the program settles whether anything here applies to it: a program
    // that only calls what it declares and what the language has is left as it is.
    let known: HashSet<String> = program
        .functions
        .iter()
        .map(|f| f.name.clone())
        .chain(program.models.iter().map(|m| m.name.clone()))
        .collect();
    let mut applies = lifts;
    if !applies {
        crate::desugar::walk_program_exprs(program, &mut |e| match e {
            Expr::Var(name, _) => applies |= known.contains(name.as_str()),
            Expr::Call { name, .. } => {
                applies |=
                    name.starts_with("__") || !(known.contains(name.as_str()) || is_built_in(name))
            }
            _ => {}
        });
    }
    if !applies {
        return Ok(());
    }
    lift_lambdas(program, &mut candidates);

    // Names that are variables somewhere in the program: a function's name that is also
    // one of these is left alone.
    let mut bound: BTreeSet<String> = BTreeSet::new();
    let mut read: BTreeSet<String> = BTreeSet::new();
    assigned(&program.top_stmts, &mut bound);
    names_in(&mut program.top_stmts, &mut read, &mut bound);
    for f in &mut program.functions {
        bound.extend(f.params.iter().map(|p| p.name.clone()));
        assigned(&f.body, &mut bound);
        names_in(&mut f.body, &mut read, &mut bound);
    }
    bound.extend(program.globals.iter().map(|g| g.name.clone()));
    let declared: HashMap<String, usize> = program
        .functions
        .iter()
        .map(|f| (f.name.clone(), f.params.len()))
        .collect();
    let models: HashSet<String> = program.models.iter().map(|m| m.name.clone()).collect();
    let defaults_of = |name: &str, sigs: &[Signature]| {
        sigs.iter()
            .find(|s| s.name == name)
            .map(|s| s.defaults.clone())
    };
    let mut arities: BTreeSet<usize> = BTreeSet::new();
    let mut applied = false;
    crate::desugar::walk_program_exprs(program, &mut |e| match e {
        // `f(*args, **named)` for a function value `f` (docs/DESIGN_V33.md).
        Expr::Call { name, args, line }
            if name == APPLY
                && (crate::habit_calls::has_spread(args)
                    || args
                        .iter()
                        .any(|a| crate::habit_calls::named_parts(a).is_some())) =>
        {
            let callee = args.remove(0);
            let (list, named) = crate::habit_calls::gather(std::mem::take(args), *line);
            *name = crate::habit_calls::APPLY_ALL.to_string();
            *args = vec![callee, list, named];
            applied = true;
        }
        Expr::Call { name, args, line }
            if (crate::habit_calls::has_spread(args)
                || args
                    .iter()
                    .any(|a| crate::habit_calls::named_parts(a).is_some()))
                && bound.contains(name.as_str())
                && !declared.contains_key(name.as_str())
                && !name.starts_with("__") =>
        {
            let (list, named) = crate::habit_calls::gather(std::mem::take(args), *line);
            *args = vec![var(name, *line), list, named];
            *name = crate::habit_calls::APPLY_ALL.to_string();
            applied = true;
        }
        Expr::Call { name, .. } if name == crate::habit_calls::APPLY_ALL => applied = true,
        Expr::Var(name, line) if !bound.contains(name.as_str()) => {
            if let Some(params) = declared.get(name.as_str()) {
                // `__py_d_f`: a decorated function, given to its decorator as a value.
                if !name.starts_with("__") || name.starts_with("__py_d_") {
                    let defaults = defaults_of(name, sigs)
                        .filter(|d| d.len() == *params)
                        .unwrap_or_else(|| vec![None; *params]);
                    candidates.entry(name.clone()).or_insert(Candidate {
                        captures: 0,
                        params: *params,
                        defaults,
                        rest: None,
                        kw: None,
                        names: Vec::new(),
                    });
                    *e = text(name, *line);
                }
            } else if let Some(params) = library_arity(name) {
                candidates.entry(name.clone()).or_insert(Candidate {
                    captures: 0,
                    params,
                    defaults: vec![None; params],
                    rest: None,
                    kw: None,
                    names: Vec::new(),
                });
                *e = text(name, *line);
            }
        }
        Expr::Call { name, args, .. } if name == APPLY => {
            arities.insert(args.len().saturating_sub(1));
            *name = format!("__py_call{}", args.len().saturating_sub(1));
        }
        Expr::Call { name, .. } if classes.constructed.contains(name.as_str()) => {
            *name = format!("__py_new_{name}");
        }
        Expr::Call { name, args, line }
            if bound.contains(name.as_str())
                && !declared.contains_key(name.as_str())
                && !models.contains(name.as_str())
                && !is_built_in(name)
                && !name.starts_with("__") =>
        {
            arities.insert(args.len());
            args.insert(0, var(name, *line));
            *name = format!("__py_call{}", args.len() - 1);
        }
        _ => {}
    });
    // `raise Missing("text")` for a class that only names a kind of error.
    if !classes.errors.is_empty() {
        crate::desugar::walk_program_stmts(program, &mut |s| {
            let Stmt::Raise { value, line } = s else {
                return;
            };
            if let Expr::Call { name, args, .. } = value {
                if classes.errors.contains(name.as_str()) {
                    *value = match args.first() {
                        Some(message) => message.clone(),
                        None => text(name, *line),
                    };
                }
            }
        });
    }
    // What the heads say of `*rest` and `**named`.
    for (name, c) in candidates.iter_mut() {
        let Some(sig) = sigs
            .iter()
            .find(|s| &s.name == name && s.params.len() >= c.params)
        else {
            continue;
        };
        let carried = sig.params.len() - c.params;
        let at = |p: &Option<String>| {
            p.as_ref()
                .and_then(|p| sig.params.iter().position(|q| q == p))
                .and_then(|i| i.checked_sub(carried))
        };
        c.rest = at(&sig.rest);
        c.kw = at(&sig.kw);
        c.names = sig.params[carried..].to_vec();
    }
    for n in arities {
        program.functions.push(call_dispatcher(n, &candidates));
    }
    if applied {
        program.functions.push(apply_dispatcher(&candidates));
    }
    Ok(())
}

/// `nonlocal a, b` until the inner functions are lifted.
pub(crate) const NONLOCAL: &str = "__py_nonlocal";

/// Every read of the names as the first element of their box, every assignment as one to it.
fn box_names(body: &mut [Stmt], names: &BTreeSet<String>) {
    if names.is_empty() {
        return;
    }
    crate::desugar::walk_stmts(body, &mut |e| {
        if let Expr::Var(name, line) = e {
            if names.contains(name.as_str()) {
                let line = *line;
                let inner = std::mem::replace(e, Expr::UnitLit(line));
                *e = Expr::Index {
                    target: Box::new(inner),
                    index: Box::new(Expr::IntLit(0, line)),
                    line,
                };
            }
        }
    });
    fn stmts(body: &mut [Stmt], names: &BTreeSet<String>) {
        for s in body.iter_mut() {
            let line = s.line();
            let into = |name: &str, op, value: Expr| Stmt::IndexAssign {
                target: Expr::Var(name.to_string(), line),
                index: Expr::IntLit(0, line),
                op,
                value,
                line,
            };
            match s {
                Stmt::Assign { name, value, .. } | Stmt::Let { name, value, .. }
                    if names.contains(name.as_str()) =>
                {
                    let value = std::mem::replace(value, Expr::UnitLit(line));
                    *s = into(&name.clone(), None, value);
                }
                Stmt::CompoundAssign {
                    name, op, value, ..
                } if names.contains(name.as_str()) => {
                    let value = std::mem::replace(value, Expr::UnitLit(line));
                    *s = into(&name.clone(), Some(*op), value);
                }
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    stmts(then_body, names);
                    stmts(else_body, names);
                }
                Stmt::While { body, .. } | Stmt::For { body, .. } => stmts(body, names),
                Stmt::Try { body, handler, .. } => {
                    stmts(body, names);
                    stmts(handler, names);
                }
                _ => {}
            }
        }
    }
    stmts(body, names);
}

/// The value `f` names, or, for a function that carries values, its first element.
fn function_named(f: &str, c: &Candidate, line: usize) -> (Vec<Expr>, Expr) {
    let carried = (1..=c.captures)
        .map(|i| Expr::Index {
            target: Box::new(var(f, line)),
            index: Box::new(Expr::IntLit(i as i64, line)),
            line,
        })
        .collect();
    let named = if c.captures == 0 {
        var(f, line)
    } else {
        Expr::Index {
            target: Box::new(var(f, line)),
            index: Box::new(Expr::IntLit(0, line)),
            line,
        }
    };
    (carried, named)
}

/// The body of a dispatcher: the branches for plain functions and for those that carry
/// values, then the error.
fn dispatch_body(plain: Vec<Stmt>, carrying: Vec<Stmt>, f: &str, error: &str) -> Vec<Stmt> {
    let line = 0;
    let kind = |name: &str| {
        eq(
            call("type", vec![var(f, line)], line),
            text(name, line),
            line,
        )
    };
    vec![
        Stmt::If {
            cond: kind("String"),
            then_body: plain,
            else_body: vec![Stmt::If {
                cond: kind("List"),
                then_body: carrying,
                else_body: Vec::new(),
                line,
            }],
            line,
        },
        Stmt::Raise {
            value: Expr::Binary {
                op: BinOp::Add,
                left: Box::new(text(error, line)),
                right: Box::new(call("str", vec![var(f, line)], line)),
                line,
            },
            line,
        },
    ]
}

/// `__py_apply_all(f, xs, named)`: the call of whichever function the value `f` names, with
/// the arguments of the list `xs` and the named ones of the map `named`.
fn apply_dispatcher(candidates: &BTreeMap<String, Candidate>) -> FnDecl {
    let line = 0;
    let (f, xs, kw) = ("__py_f", "__py_xs", "__py_kw");
    let length = || call("len", vec![var(xs, line)], line);
    let mut plain = Vec::new();
    let mut carrying = Vec::new();
    for (name, c) in candidates {
        let (mut all, named) = function_named(f, c, line);
        let positional = c.positional();
        let mut j = 0usize;
        for i in 0..c.params {
            if Some(i) == c.rest {
                all.push(Expr::Cond {
                    cond: Box::new(Expr::Binary {
                        op: BinOp::Gt,
                        left: Box::new(length()),
                        right: Box::new(Expr::IntLit(positional as i64, line)),
                        line,
                    }),
                    then_expr: Box::new(Expr::MethodCall {
                        target: Box::new(var(xs, line)),
                        method: "slice".to_string(),
                        args: vec![Expr::IntLit(positional as i64, line), Expr::UnitLit(line)],
                        line,
                    }),
                    else_expr: Box::new(Expr::ListLit(Vec::new(), line)),
                    line,
                });
                continue;
            }
            if Some(i) == c.kw {
                let taken: Vec<Expr> = c
                    .names
                    .iter()
                    .enumerate()
                    .filter(|(k, _)| Some(*k) != c.rest && Some(*k) != c.kw)
                    .map(|(_, n)| text(n, line))
                    .collect();
                all.push(call(
                    "__py_kwrest",
                    vec![var(kw, line), Expr::ListLit(taken, line)],
                    line,
                ));
                continue;
            }
            let default = c.defaults.get(i).cloned().flatten();
            let by_name = c.names.get(i).map(|p| match &default {
                Some(d) => Expr::MethodCall {
                    target: Box::new(var(kw, line)),
                    method: "get".to_string(),
                    args: vec![text(p, line), d.clone()],
                    line,
                },
                None => Expr::Index {
                    target: Box::new(var(kw, line)),
                    index: Box::new(text(p, line)),
                    line,
                },
            });
            let at = |k: usize| Expr::Index {
                target: Box::new(var(xs, line)),
                index: Box::new(Expr::IntLit(k as i64, line)),
                line,
            };
            let value = if j < positional {
                let other = by_name.or(default).unwrap_or_else(|| at(j));
                let v = Expr::Cond {
                    cond: Box::new(Expr::Binary {
                        op: BinOp::Gt,
                        left: Box::new(length()),
                        right: Box::new(Expr::IntLit(j as i64, line)),
                        line,
                    }),
                    then_expr: Box::new(at(j)),
                    else_expr: Box::new(other),
                    line,
                };
                j += 1;
                v
            } else {
                by_name.or(default).unwrap_or(Expr::UnitLit(line))
            };
            all.push(value);
        }
        let branch = Stmt::If {
            cond: eq(named, text(name, line), line),
            then_body: vec![Stmt::Return {
                value: Some(call(name, all, line)),
                line,
            }],
            else_body: Vec::new(),
            line,
        };
        if c.captures == 0 {
            plain.push(branch);
        } else {
            carrying.push(branch);
        }
    }
    let body = dispatch_body(
        plain,
        carrying,
        f,
        "A value is called with `*` that is no function: ",
    );
    function(
        crate::habit_calls::APPLY_ALL.to_string(),
        vec![param(f), param(xs), param(kw)],
        body,
        line,
    )
}

/// `__py_call<n>(f, a1, ..)`: the call of whichever function the value `f` names.
fn call_dispatcher(n: usize, candidates: &BTreeMap<String, Candidate>) -> FnDecl {
    let line = 0;
    let f = "__py_f";
    let args: Vec<String> = (1..=n).map(|i| format!("__py_a{i}")).collect();
    let mut plain = Vec::new();
    let mut carrying = Vec::new();
    for (name, c) in candidates {
        if c.rest.is_some() || c.kw.is_some() {
            // `*rest` takes what is past the others, `**named` an empty map.
            let positional = c.positional();
            let mut all = function_named(f, c, line).0;
            let mut j = 0usize;
            let mut fits = c.rest.is_some() || n <= positional;
            for i in 0..c.params {
                if Some(i) == c.rest {
                    let past: Vec<Expr> =
                        args.iter().skip(positional).map(|a| var(a, line)).collect();
                    all.push(Expr::ListLit(past, line));
                } else if Some(i) == c.kw {
                    all.push(Expr::MapLit(Vec::new(), line));
                } else if j < n && j < positional {
                    all.push(var(&args[j], line));
                    j += 1;
                } else {
                    match c.defaults.get(i).cloned().flatten() {
                        Some(d) => all.push(d),
                        None => fits = false,
                    }
                    if j < positional {
                        j += 1;
                    }
                }
            }
            if !fits {
                continue;
            }
            let named = function_named(f, c, line).1;
            let branch = Stmt::If {
                cond: eq(named, text(name, line), line),
                then_body: vec![Stmt::Return {
                    value: Some(call(name, all, line)),
                    line,
                }],
                else_body: Vec::new(),
                line,
            };
            if c.captures == 0 {
                plain.push(branch);
            } else {
                carrying.push(branch);
            }
            continue;
        }
        // The arguments given, then the defaults of the parameters that got none.
        let required = c.defaults.iter().filter(|d| d.is_none()).count();
        if n > c.params || n < required.min(c.params) {
            continue;
        }
        if c.defaults.iter().skip(n).any(Option::is_none) {
            continue;
        }
        let mut all: Vec<Expr> = (1..=c.captures)
            .map(|i| Expr::Index {
                target: Box::new(var(f, line)),
                index: Box::new(Expr::IntLit(i as i64, line)),
                line,
            })
            .collect();
        all.extend(args.iter().map(|a| var(a, line)));
        all.extend(c.defaults.iter().skip(n).flatten().cloned());
        let named = if c.captures == 0 {
            var(f, line)
        } else {
            Expr::Index {
                target: Box::new(var(f, line)),
                index: Box::new(Expr::IntLit(0, line)),
                line,
            }
        };
        let branch = Stmt::If {
            cond: eq(named, text(name, line), line),
            then_body: vec![Stmt::Return {
                value: Some(call(name, all, line)),
                line,
            }],
            else_body: Vec::new(),
            line,
        };
        if c.captures == 0 {
            plain.push(branch);
        } else {
            carrying.push(branch);
        }
    }
    let kind = |name: &str| {
        eq(
            call("type", vec![var(f, line)], line),
            text(name, line),
            line,
        )
    };
    let no_function = Stmt::Raise {
        value: Expr::Binary {
            op: BinOp::Add,
            left: Box::new(text(
                &format!(
                    "A value is called with {n} argument(s) that is no function taking that many: "
                ),
                line,
            )),
            right: Box::new(call("str", vec![var(f, line)], line)),
            line,
        },
        line,
    };
    let body = vec![
        Stmt::If {
            cond: kind("String"),
            then_body: plain,
            else_body: vec![Stmt::If {
                cond: kind("List"),
                then_body: carrying,
                else_body: Vec::new(),
                line,
            }],
            line,
        },
        no_function,
    ];
    let mut params = vec![param(f)];
    params.extend(args.iter().map(|a| param(a)));
    function(format!("__py_call{n}"), params, body, line)
}

/// Functions declared inside functions become functions of the program. Runs before the
/// calls of the program are read, so that a call of one finds its parameters by name.
pub(crate) fn lift_nested(
    program: &mut Program,
    nested: Vec<Nested>,
    sigs: &mut [Signature],
    candidates: &mut BTreeMap<String, Candidate>,
) -> Result<(), LangError> {
    let mut groups: BTreeMap<usize, Vec<FnDecl>> = BTreeMap::new();
    for n in nested {
        groups.entry(n.outer_line).or_default().push(n.decl);
    }
    // What the functions inside a function read of the names around them, so that a
    // function two levels down finds a name of the outermost one through the middle one.
    let mut deeper: BTreeMap<usize, BTreeSet<String>> = BTreeMap::new();
    for (outer_line, inner) in groups.iter().rev() {
        let mut all = BTreeSet::new();
        for f in inner {
            let mut f = f.clone();
            let mut mine: BTreeSet<String> = f.params.iter().map(|p| p.name.clone()).collect();
            assigned(&f.body, &mut mine);
            let mut read = BTreeSet::new();
            names_in(&mut f.body, &mut read, &mut mine);
            if let Some(more) = deeper.get(&f.line) {
                read.extend(more.iter().cloned());
            }
            all.extend(read.into_iter().filter(|n| !mine.contains(n)));
        }
        deeper.entry(*outer_line).or_default().extend(all);
    }
    for (outer_line, mut inner) in groups {
        let Some(at) = program
            .functions
            .iter()
            .position(|f| f.line == outer_line && !f.name.starts_with("__py_new_"))
        else {
            return parse_error(
                inner[0].line,
                format!(
                    "The function `{}` is written inside a function that is itself inside a function: write it one level up",
                    inner[0].name
                ),
            );
        };
        // `nonlocal count`: the outer function keeps `count` in a one-element list, which
        // the inner functions carry and change in place.
        let mut boxed: BTreeSet<String> = BTreeSet::new();
        for f in &mut inner {
            f.body.retain(|s| match s {
                Stmt::Expr {
                    expr: Expr::Call { name, args, .. },
                    ..
                } if name == NONLOCAL => {
                    for a in args {
                        if let Expr::StrLit(n, _) = a {
                            boxed.insert(n.to_string());
                        }
                    }
                    false
                }
                _ => true,
            });
        }
        if !boxed.is_empty() {
            let outer = &mut program.functions[at];
            let mut known: BTreeSet<String> = outer.params.iter().map(|p| p.name.clone()).collect();
            assigned(&outer.body, &mut known);
            if let Some(missing) = boxed.iter().find(|n| !known.contains(*n)) {
                return parse_error(
                    outer.line,
                    format!(
                        "`nonlocal {missing}` names no variable of the function `{}` around it",
                        outer.name
                    ),
                );
            }
            box_names(&mut outer.body, &boxed);
            let line = outer.line;
            let mut head = Vec::new();
            for name in &boxed {
                let first = if outer.params.iter().any(|p| &p.name == name) {
                    var(name, line)
                } else {
                    Expr::UnitLit(line)
                };
                head.push(Stmt::Assign {
                    name: name.clone(),
                    value: Expr::ListLit(vec![first], line),
                    line,
                });
            }
            head.append(&mut outer.body);
            outer.body = head;
            for f in &mut inner {
                let own: BTreeSet<String> = boxed
                    .iter()
                    .filter(|n| !f.params.iter().any(|p| &p.name == *n))
                    .cloned()
                    .collect();
                box_names(&mut f.body, &own);
            }
        }
        let mut outer_names: BTreeSet<String> = program.functions[at]
            .params
            .iter()
            .map(|p| p.name.clone())
            .collect();
        assigned(&program.functions[at].body, &mut outer_names);
        let bare: Vec<String> = inner.iter().map(|f| f.name.clone()).collect();
        // What each inner function reads of the outer one.
        let mut reads: Vec<BTreeSet<String>> = Vec::new();
        let mut own: Vec<BTreeSet<String>> = Vec::new();
        for f in &mut inner {
            let mut mine: BTreeSet<String> = f.params.iter().map(|p| p.name.clone()).collect();
            assigned(&f.body, &mut mine);
            let mut read = BTreeSet::new();
            names_in(&mut f.body, &mut read, &mut mine);
            if let Some(more) = deeper.get(&f.line) {
                read.extend(more.iter().filter(|n| !mine.contains(*n)).cloned());
            }
            reads.push(read);
            own.push(mine);
        }
        let mut captures: Vec<BTreeSet<String>> = reads
            .iter()
            .zip(&own)
            .map(|(read, mine)| {
                read.iter()
                    .filter(|n| outer_names.contains(*n) && !mine.contains(*n))
                    .cloned()
                    .collect()
            })
            .collect();
        // An inner function that calls another one hands on what that one reads.
        loop {
            let mut grew = false;
            for i in 0..inner.len() {
                for (j, name) in bare.iter().enumerate() {
                    if i == j || !reads[i].contains(name) {
                        continue;
                    }
                    let more: Vec<String> = captures[j]
                        .iter()
                        .filter(|c| !captures[i].contains(*c) && !own[i].contains(*c))
                        .cloned()
                        .collect();
                    grew |= !more.is_empty();
                    captures[i].extend(more);
                }
            }
            if !grew {
                break;
            }
        }
        let lifted: Vec<String> = inner
            .iter()
            .map(|f| format!("__py_n_{}_{}", f.name, f.line))
            .collect();
        let captured: Vec<Vec<String>> = captures
            .iter()
            .map(|c| c.iter().cloned().collect())
            .collect();
        // Two inner functions of one name: a use names the one written last before it.
        let def_lines: Vec<usize> = inner.iter().map(|f| f.line).collect();
        let pick = |name: &str, line: usize| -> Option<usize> {
            let same = (0..bare.len()).filter(|k| bare[*k] == name);
            same.clone()
                .filter(|k| def_lines[*k] <= line)
                .max_by_key(|k| def_lines[*k])
                .or_else(|| same.min_by_key(|k| def_lines[*k]))
        };
        let rename = |body: &mut [Stmt], local: &BTreeSet<String>| {
            crate::desugar::walk_stmts(body, &mut |e| match e {
                Expr::Call { name, args, line } => {
                    if let Some(k) = pick(name, *line) {
                        if !local.contains(name.as_str()) {
                            let mut all: Vec<Expr> =
                                captured[k].iter().map(|c| var(c, *line)).collect();
                            all.append(args);
                            *args = all;
                            *name = lifted[k].clone();
                        }
                    }
                }
                Expr::Var(name, line) => {
                    if let Some(k) = pick(name, *line) {
                        if !local.contains(name.as_str()) {
                            *e = function_value(&lifted[k], &captured[k], *line);
                        }
                    }
                }
                _ => {}
            });
        };
        // A name the outer function also assigns is its variable, not the inner function.
        let mut outer_set = BTreeSet::new();
        assigned(&program.functions[at].body, &mut outer_set);
        rename(&mut program.functions[at].body, &outer_set);
        for (f, mine) in inner.iter_mut().zip(&own) {
            let mut set: BTreeSet<String> = BTreeSet::new();
            assigned(&f.body, &mut set);
            set.extend(
                mine.iter()
                    .filter(|n| f.params.iter().any(|p| p.name == **n))
                    .cloned(),
            );
            rename(&mut f.body, &set);
        }
        for (k, mut f) in inner.into_iter().enumerate() {
            let params = f.params.len();
            let defaults = match sigs
                .iter_mut()
                .find(|s| s.name == f.name && s.params.len() == params)
            {
                // The call's own names and defaults stay, after what is carried.
                Some(sig) => {
                    let defaults = sig.defaults.clone();
                    sig.name = lifted[k].clone();
                    let mut all = captured[k].clone();
                    all.append(&mut sig.params);
                    sig.params = all;
                    let mut all = vec![None; captured[k].len()];
                    all.append(&mut sig.defaults);
                    sig.defaults = all;
                    defaults
                }
                None => vec![None; params],
            };
            candidates.insert(
                lifted[k].clone(),
                Candidate {
                    captures: captured[k].len(),
                    params,
                    defaults,
                    rest: None,
                    kw: None,
                    names: Vec::new(),
                },
            );
            let mut all: Vec<ParamDecl> = captured[k].iter().map(|c| param(c)).collect();
            all.append(&mut f.params);
            f.params = all;
            f.name = lifted[k].clone();
            program.functions.push(f);
        }
    }
    Ok(())
}

/// A `lambda` that no built-in took becomes a function of the program, and stands where it
/// was written as that function's value.
fn lift_lambdas(program: &mut Program, candidates: &mut BTreeMap<String, Candidate>) {
    let mut made: Vec<FnDecl> = Vec::new();
    let mut count = 0usize;
    let mut one = |body: &mut [Stmt], locals: &BTreeSet<String>, made: &mut Vec<FnDecl>| {
        crate::desugar::walk_stmts(body, &mut |e| {
            let Some((params, defaults, value)) = crate::habit_calls::lambda_with_defaults(e)
            else {
                return;
            };
            let line = match e {
                Expr::Call { line, .. } => *line,
                _ => 0,
            };
            let mut value = value;
            let mut read = BTreeSet::new();
            let mut inside: BTreeSet<String> = params.iter().cloned().collect();
            inside.extend(defaults.iter().map(|(n, _)| n.clone()));
            let mut holder = [Stmt::Expr {
                expr: value.clone(),
                line,
            }];
            names_in(&mut holder, &mut read, &mut inside);
            let captures: Vec<String> = read
                .iter()
                .filter(|n| locals.contains(*n) && !inside.contains(*n))
                .cloned()
                .collect();
            count += 1;
            let name = format!("__py_lambda_{count}");
            candidates.insert(
                name.clone(),
                Candidate {
                    // A parameter with a default is carried like a captured value: its
                    // default is worked out where the lambda is written.
                    captures: captures.len() + defaults.len(),
                    params: params.len(),
                    defaults: vec![None; params.len()],
                    rest: None,
                    kw: None,
                    names: Vec::new(),
                },
            );
            let mut all: Vec<ParamDecl> = captures.iter().map(|c| param(c)).collect();
            all.extend(defaults.iter().map(|(n, _)| param(n)));
            all.extend(params.iter().map(|p| param(p)));
            let returned = std::mem::replace(&mut value, Expr::UnitLit(line));
            made.push(function(
                name.clone(),
                all,
                vec![Stmt::Return {
                    value: Some(returned),
                    line,
                }],
                line,
            ));
            *e = function_value(&name, &captures, line);
            if !defaults.is_empty() {
                let mut items = match std::mem::replace(e, Expr::UnitLit(line)) {
                    Expr::ListLit(items, _) => items,
                    one => vec![one],
                };
                items.extend(defaults.into_iter().map(|(_, v)| v));
                *e = Expr::ListLit(items, line);
            }
        });
    };
    // The script's names are read by every function: nothing is carried from there.
    one(&mut program.top_stmts, &BTreeSet::new(), &mut made);
    for f in &mut program.functions {
        let mut locals: BTreeSet<String> = f.params.iter().map(|p| p.name.clone()).collect();
        assigned(&f.body, &mut locals);
        let mut read = BTreeSet::new();
        names_in(&mut f.body, &mut read, &mut locals);
        one(&mut f.body, &locals, &mut made);
    }
    program.functions.extend(made);
}

/// A name set inside a block and read after it lives to the end of its function, as in
/// Python. In Ahsare a name set in a block ends with the block, so such a read was an
/// unknown symbol; here the function sets the name to `()` at its start, and a loop whose
/// variable is read after the loop hands it on through a plain name. Only the functions in
/// `python` (and the script, with `script` set) are read this way. A name a `global` line
/// gives the script (`global_names`) is left alone: a function sets the script's. One the
/// script never sets itself starts as `()`.
pub(crate) fn keep_block_names(
    program: &mut Program,
    python: &HashSet<&str>,
    script: bool,
    global_names: &[String],
) {
    let mut script_names: BTreeSet<String> = BTreeSet::new();
    assigned(&program.top_stmts, &mut script_names);
    // The names the script sets on its own lines, not inside a block.
    let set_at_top: BTreeSet<&str> = program
        .top_stmts
        .iter()
        .filter_map(|s| match s {
            Stmt::Let { name, .. } | Stmt::Assign { name, .. } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    for name in global_names {
        // Set only inside a block (`if ...: total = 0`) or only by functions: the script's
        // name from the start, which those lines then set.
        if !set_at_top.contains(name.as_str()) && !program.globals.iter().any(|g| g.name == *name) {
            program.globals.push(GlobalVarDecl {
                name: name.clone(),
                is_sync: false,
                ty: None,
                init: Expr::UnitLit(0),
                line: 0,
            });
        }
    }
    let script_vars: BTreeSet<String> = program
        .globals
        .iter()
        .map(|g| g.name.clone())
        .chain(global_names.iter().cloned())
        .collect();
    for f in &mut program.functions {
        let ours = python.contains(f.name.as_str())
            || f.name.starts_with("__py_c_")
            || f.name.starts_with("__py_n_");
        if !ours {
            continue;
        }
        let mut names = BTreeSet::new();
        assigned(&f.body, &mut names);
        // In Python a function that sets a name has its own, unless a `global` line (a `var`
        // here) gives it the script's: a plain script name is the function's own too.
        names.retain(|n| {
            !(script_vars.contains(n) || (n.starts_with("__") && script_names.contains(n)))
                && !f.params.iter().any(|p| p.name == *n)
        });
        keep_in(&mut f.body, names, f.line);
    }
    if script {
        let mut names = BTreeSet::new();
        assigned(&program.top_stmts, &mut names);
        names.retain(|n| !program.globals.iter().any(|g| g.name == *n));
        keep_in(&mut program.top_stmts, names, 0);
    }
}

fn keep_in(body: &mut Vec<Stmt>, names: BTreeSet<String>, line: usize) {
    if names.is_empty() {
        return;
    }
    // A loop's variable and an error's name are new names each time: they are handed on
    // through a plain name only where a read asks for it.
    let mut fresh: BTreeSet<String> = BTreeSet::new();
    each_stmt(body, &mut |s| match s {
        Stmt::For { var, .. } => {
            fresh.insert(var.clone());
        }
        Stmt::Try {
            err_name: Some(name),
            ..
        } => {
            fresh.insert(name.clone());
        }
        _ => {}
    });
    let mut need: BTreeSet<String> = BTreeSet::new();
    let mut defined: BTreeSet<String> = BTreeSet::new();
    late_reads(body, &mut defined, &names, &mut need);
    if need.is_empty() {
        return;
    }
    let handed: BTreeSet<String> = need.intersection(&fresh).cloned().collect();
    if !handed.is_empty() {
        hand_on(body, &handed);
    }
    // `a, b = ..` and `for a, b in ..` declare their names: those kept here are set.
    lets_assign(body, &need);
    for name in need.into_iter().rev() {
        body.insert(
            0,
            Stmt::Assign {
                name,
                value: Expr::UnitLit(line),
                line,
            },
        );
    }
}

/// `for i in xs:` as `for __for_i in xs:` with `i = __for_i` as its first line, for each
/// loop variable in `names`; the same for the name of a caught error.
fn hand_on(stmts: &mut [Stmt], names: &BTreeSet<String>) {
    for s in stmts {
        match s {
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                hand_on(then_body, names);
                hand_on(else_body, names);
            }
            Stmt::While { body, .. } => hand_on(body, names),
            Stmt::For {
                var, body, line, ..
            } => {
                hand_on(body, names);
                if names.contains(var.as_str()) {
                    let hidden = format!("__for_{var}");
                    let name = std::mem::replace(var, hidden.clone());
                    body.insert(
                        0,
                        Stmt::Assign {
                            name,
                            value: Expr::Var(hidden, *line),
                            line: *line,
                        },
                    );
                }
            }
            Stmt::Try {
                body,
                err_name,
                handler,
                line,
                ..
            } => {
                hand_on(body, names);
                hand_on(handler, names);
                if let Some(name) = err_name {
                    if names.contains(name.as_str()) {
                        let hidden = format!("__for_{name}");
                        let name = std::mem::replace(name, hidden.clone());
                        handler.insert(
                            0,
                            Stmt::Assign {
                                name,
                                value: Expr::Var(hidden, *line),
                                line: *line,
                            },
                        );
                    }
                }
            }
            _ => {}
        }
    }
}

/// The names of `names` that a statement reads where no assignment in sight has set them.
/// `defined` holds the names set so far in this block and the blocks around it.
fn late_reads(
    stmts: &mut [Stmt],
    defined: &mut BTreeSet<String>,
    names: &BTreeSet<String>,
    need: &mut BTreeSet<String>,
) {
    fn read(
        e: &mut Expr,
        defined: &BTreeSet<String>,
        names: &BTreeSet<String>,
        need: &mut BTreeSet<String>,
    ) {
        crate::desugar::walk_expr(e, &mut |x| {
            if let Expr::Var(n, _) = x {
                if names.contains(n.as_str()) && !defined.contains(n.as_str()) {
                    need.insert(n.clone());
                }
            }
        });
    }
    for s in stmts {
        match s {
            Stmt::Let { name, value, .. } | Stmt::Assign { name, value, .. } => {
                read(value, defined, names, need);
                defined.insert(name.clone());
            }
            Stmt::CompoundAssign { name, value, .. } => {
                read(value, defined, names, need);
                if names.contains(name.as_str()) && !defined.contains(name.as_str()) {
                    need.insert(name.clone());
                }
            }
            Stmt::IndexAssign {
                target,
                index,
                value,
                ..
            } => {
                read(target, defined, names, need);
                read(index, defined, names, need);
                read(value, defined, names, need);
            }
            Stmt::FieldAssign { target, value, .. } => {
                read(target, defined, names, need);
                read(value, defined, names, need);
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                read(cond, defined, names, need);
                let mut one = defined.clone();
                late_reads(then_body, &mut one, names, need);
                let mut other = defined.clone();
                late_reads(else_body, &mut other, names, need);
                // A name set on both ways lives on.
                defined.extend(one.intersection(&other).cloned());
            }
            Stmt::While { cond, body, .. } => {
                read(cond, defined, names, need);
                late_reads(body, &mut defined.clone(), names, need);
            }
            Stmt::For {
                var, iter, body, ..
            } => {
                read(iter, defined, names, need);
                let mut inside = defined.clone();
                inside.insert(var.clone());
                late_reads(body, &mut inside, names, need);
            }
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    read(v, defined, names, need);
                }
            }
            Stmt::Expr { expr, .. } | Stmt::Raise { value: expr, .. } => {
                read(expr, defined, names, need)
            }
            Stmt::Try {
                body,
                err_name,
                handler,
                ..
            } => {
                late_reads(body, &mut defined.clone(), names, need);
                let mut inside = defined.clone();
                inside.extend(err_name.iter().cloned());
                late_reads(handler, &mut inside, names, need);
            }
            Stmt::Break { .. } | Stmt::Continue { .. } => {}
        }
    }
}

/// The function behind `print(x)`, `str(x)` and `f"{x}"` in a program whose classes say
/// how they are shown: `__str__` (or `__repr__`) of the value's class, and any other value
/// as it is.
pub(crate) const SHOWN: &str = "__py_shown";

/// Whether any class of the program has `__str__` or `__repr__`.
pub(crate) fn has_shown(classes: &Classes) -> bool {
    classes.methods.contains_key("__str__") || classes.methods.contains_key("__repr__")
}

/// `__py_shown(v)`.
pub(crate) fn shown_function(classes: &Classes, nested: bool) -> FnDecl {
    let line = 0;
    let v = "__py_v";
    let mut body = vec![Stmt::Assign {
        name: "__py_t".to_string(),
        value: call("type", vec![var(v, line)], line),
        line,
    }];
    let mut seen: HashSet<&str> = HashSet::new();
    for method in ["__str__", "__repr__"] {
        for m in classes.methods.get(method).into_iter().flatten() {
            if !seen.insert(m.class.as_str()) || !m.sig.params.is_empty() {
                continue;
            }
            body.push(Stmt::If {
                cond: eq(var("__py_t", line), text(&m.class, line), line),
                then_body: vec![Stmt::Return {
                    value: Some(call(&m.function, vec![var(v, line)], line)),
                    line,
                }],
                else_body: Vec::new(),
                line,
            });
        }
    }
    if nested {
        // A list or a map with such objects inside: each by its own `__repr__`.
        body.push(Stmt::If {
            cond: crate::habit_calls::library_call("holds_record", vec![var(v, line)], line),
            then_body: vec![Stmt::Return {
                value: Some(call("__py_reprd", vec![var(v, line)], line)),
                line,
            }],
            else_body: Vec::new(),
            line,
        });
    }
    body.push(Stmt::Return {
        value: Some(var(v, line)),
        line,
    });
    function(SHOWN.to_string(), vec![param(v)], body, line)
}

/// `name(v, spec)`: the `__format__` of the value's class, and Python's own format of any
/// other value.
pub(crate) fn format_function(classes: &Classes, name: &str, shown: bool) -> FnDecl {
    let line = 0;
    let (v, spec) = ("__py_v", "__py_spec");
    let back = |value: Expr| {
        vec![Stmt::Return {
            value: Some(value),
            line,
        }]
    };
    let mut body = vec![Stmt::Assign {
        name: "__py_t".to_string(),
        value: call("type", vec![var(v, line)], line),
        line,
    }];
    let whole = if shown {
        call(SHOWN, vec![var(v, line)], line)
    } else {
        var(v, line)
    };
    for m in classes.methods.get("__format__").into_iter().flatten() {
        if m.sig.params.len() == 1 {
            body.push(Stmt::If {
                cond: eq(var("__py_t", line), text(&m.class, line), line),
                then_body: back(call(&m.function, vec![var(v, line), var(spec, line)], line)),
                else_body: Vec::new(),
                line,
            });
        }
    }
    body.push(Stmt::If {
        cond: eq(var(spec, line), text("", line), line),
        then_body: back(call(crate::pyrt::STR_FN, vec![whole], line)),
        else_body: Vec::new(),
        line,
    });
    body.extend(back(call(
        crate::pyrt::FMT_FN,
        vec![var(v, line), var(spec, line)],
        line,
    )));
    function(name.to_string(), vec![param(v), param(spec)], body, line)
}

/// The name a place starts from (`shelf` of `shelf.boxes[i]`), when every step of it is a
/// field or an index by a name or a literal.
fn place_root(e: &Expr) -> Option<&str> {
    match e {
        Expr::Var(name, _) => Some(name),
        Expr::FieldAccess { target, .. } => place_root(target),
        Expr::Index { target, index, .. }
            if matches!(**index, Expr::Var(..) | Expr::IntLit(..) | Expr::StrLit(..)) =>
        {
            place_root(target)
        }
        _ => None,
    }
}

/// Whether a loop body may change what `name` holds, without giving the name a new value.
fn may_change(body: &mut [Stmt], name: &str, own: &HashSet<String>) -> bool {
    let mut set = BTreeSet::new();
    assigned(body, &mut set);
    if set.contains(name) {
        return false;
    }
    let mut changes = false;
    each_stmt(body, &mut |s| match s {
        Stmt::IndexAssign { target, .. } | Stmt::FieldAssign { target, .. } => {
            changes |= place_root(target) == Some(name);
        }
        _ => {}
    });
    crate::desugar::walk_stmts(body, &mut |e| match e {
        Expr::Call { name: f, args, .. }
            if f.starts_with("__py_c_")
                || f.starts_with("__py_m_")
                || f.starts_with("__py_n_")
                || f.starts_with("__py_call")
                || f == APPLY
                || own.contains(f.as_str()) =>
        {
            changes |= args.iter().any(|a| place_root(a) == Some(name));
        }
        Expr::MethodCall { target, method, .. }
            if crate::stdlib::is_mutating_list_method(method) =>
        {
            changes |= place_root(target) == Some(name);
        }
        _ => {}
    });
    changes
}

/// In a program with classes, `for item in items:` whose body changes `item` (a method that
/// sets a field, `item.count += 1`, `item.tags.append(..)`) changes the element of the
/// list, as in Python: the loop goes over the places of the list and puts each element
/// back at the end of its turn. In Ahsare the loop's variable is a copy, so without this
/// the change would be lost without a word.
pub(crate) fn write_back_loops(program: &mut Program) {
    let own: HashSet<String> = program.functions.iter().map(|f| f.name.clone()).collect();
    for f in &mut program.functions {
        write_back(&mut f.body, &own);
    }
    write_back(&mut program.top_stmts, &own);
}

fn write_back(stmts: &mut [Stmt], own: &HashSet<String>) {
    for s in stmts.iter_mut() {
        match s {
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                write_back(then_body, own);
                write_back(else_body, own);
            }
            Stmt::While { body, .. } => write_back(body, own),
            Stmt::Try { body, handler, .. } => {
                write_back(body, own);
                write_back(handler, own);
            }
            Stmt::For {
                var: name,
                iter,
                body,
                line,
            } => {
                write_back(body, own);
                let line = *line;
                if name.starts_with("__") || place_root(iter).is_none() {
                    continue;
                }
                if !may_change(body, name, own) {
                    continue;
                }
                let at = format!("__at_{name}");
                let put = Stmt::IndexAssign {
                    target: iter.clone(),
                    index: var(&at, line),
                    op: None,
                    value: var(name, line),
                    line,
                };
                put_before_jumps(body, &put, true);
                body.insert(
                    0,
                    Stmt::Assign {
                        name: name.clone(),
                        value: Expr::Index {
                            target: Box::new(iter.clone()),
                            index: Box::new(var(&at, line)),
                            line,
                        },
                        line,
                    },
                );
                body.push(put);
                *iter = Expr::Range {
                    start: Box::new(Expr::IntLit(0, line)),
                    end: Box::new(call("len", vec![iter.clone()], line)),
                    line,
                };
                *name = at;
            }
            _ => {}
        }
    }
}

/// Puts `put` before every `return`, and before every `break` and `continue` of this loop.
fn put_before_jumps(stmts: &mut Vec<Stmt>, put: &Stmt, own_loop: bool) {
    let mut i = 0;
    while i < stmts.len() {
        let jumps = match &mut stmts[i] {
            Stmt::Return { .. } => true,
            Stmt::Break { .. } | Stmt::Continue { .. } => own_loop,
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                put_before_jumps(then_body, put, own_loop);
                put_before_jumps(else_body, put, own_loop);
                false
            }
            Stmt::While { body, .. } | Stmt::For { body, .. } => {
                put_before_jumps(body, put, false);
                false
            }
            Stmt::Try { body, handler, .. } => {
                put_before_jumps(body, put, own_loop);
                put_before_jumps(handler, put, own_loop);
                false
            }
            _ => false,
        };
        if jumps {
            stmts.insert(i, put.clone());
            i += 1;
        }
        i += 1;
    }
}

/// Whether evaluating `e` again gives the same value and does nothing else: names,
/// literals, arithmetic, fields and indexes of those.
fn is_pure(e: &Expr) -> bool {
    match e {
        Expr::Var(..) | Expr::IntLit(..) | Expr::FloatLit(..) | Expr::StrLit(..) => true,
        Expr::Unary { expr, .. } => is_pure(expr),
        Expr::Binary { left, right, .. } => is_pure(left) && is_pure(right),
        Expr::FieldAccess { target, .. } => is_pure(target),
        Expr::Index { target, index, .. } => is_pure(target) && is_pure(index),
        _ => false,
    }
}

fn bin(op: BinOp, left: Expr, right: Expr, line: usize) -> Expr {
    Expr::Binary {
        op,
        left: Box::new(left),
        right: Box::new(right),
        line,
    }
}

/// `a // k` for a whole-number literal `k` from 1 to 2^30 and a pure `a`, as arithmetic
/// every engine runs in place (docs/DESIGN_V24.md, DESIGN_V152.md): `(a - a mod k) / k`.
/// `None` for any other `//`.
pub(crate) fn floor_div(a: &Expr, b: &Expr, line: usize) -> Option<Expr> {
    // `(a - a mod k) / k` with Python's remainder `((a % k) + k) % k`: every engine reads the
    // whole as one step, Python's quotient for a `Float` too (docs/DESIGN_V152.md). A
    // divisor below 1 or past 2^30 takes the call.
    let Expr::IntLit(k, _) = b else {
        return None;
    };
    if !(1..=1 << 30).contains(k) || !is_pure(a) {
        return None;
    }
    let rem = bin(
        BinOp::Rem,
        bin(
            BinOp::Add,
            bin(BinOp::Rem, a.clone(), b.clone(), line),
            b.clone(),
            line,
        ),
        b.clone(),
        line,
    );
    Some(bin(
        BinOp::Div,
        bin(BinOp::Sub, a.clone(), rem, line),
        b.clone(),
        line,
    ))
}

/// In the functions written with `def` (and the script of a program that has any):
/// `for i, x in enumerate(xs):` walks the places of `xs` in place of a list of pairs, and
/// `m[k] = m.get(k, d) + n` is the store the engines add to in place
/// (docs/DESIGN_V24.md).
pub(crate) fn fast_loops(program: &mut Program, python: &HashSet<&str>) {
    let mut count = 0usize;
    for f in &mut program.functions {
        if python.contains(f.name.as_str())
            || f.name.starts_with("__py_c_")
            || f.name.starts_with("__py_n_")
        {
            fast_in(&mut f.body, &mut count);
        }
    }
    if !python.is_empty() {
        fast_in(&mut program.top_stmts, &mut count);
    }
}

fn fast_in(stmts: &mut [Stmt], count: &mut usize) {
    for s in stmts.iter_mut() {
        match s {
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                fast_in(then_body, count);
                fast_in(else_body, count);
            }
            Stmt::While { body, .. } => fast_in(body, count),
            Stmt::Try { body, handler, .. } => {
                fast_in(body, count);
                fast_in(handler, count);
            }
            Stmt::For { body, .. } => fast_in(body, count),
            _ => {}
        }
        if let Some(new) = enumerate_loop(s, count) {
            *s = new;
        }
    }
}

/// The loop the parser makes of `for a, b in enumerate(xs):` (or `enumerate(xs, start)`)
/// as one over the places of `xs`.
fn enumerate_loop(s: &mut Stmt, count: &mut usize) -> Option<Stmt> {
    let Stmt::For {
        var: item,
        iter,
        body,
        line,
    } = s
    else {
        return None;
    };
    let line = *line;
    let Expr::Call { name, args, .. } = iter else {
        return None;
    };
    if name != crate::stdlib::PAIRS_FN || args.len() != 1 {
        return None;
    }
    let (seq, start) = match &args[0] {
        Expr::Call { name, args, .. } if name == "enumerate" && args.len() == 1 => {
            (args[0].clone(), None)
        }
        Expr::Call { name, args, .. }
            if name == "__py_enumerate"
                && args.len() == 2
                && matches!(args[1], Expr::IntLit(..) | Expr::Var(..)) =>
        {
            (args[0].clone(), Some(args[1].clone()))
        }
        _ => return None,
    };
    // The two names the parser unpacks the pair into, first in the body.
    let picked = |s: &Stmt, at: i64| -> Option<(String, bool)> {
        let (name, value, set) = match s {
            Stmt::Let { name, value, .. } => (name, value, false),
            Stmt::Assign { name, value, .. } => (name, value, true),
            _ => return None,
        };
        let Expr::Index { target, index, .. } = value else {
            return None;
        };
        let Expr::Call { name: f, args, .. } = &**target else {
            return None;
        };
        let ok = f == crate::stdlib::UNPACK_FN
            && matches!(args.first(), Some(Expr::Var(n, _)) if n == item)
            && matches!(args.get(1), Some(Expr::IntLit(2, _)))
            && matches!(**index, Expr::IntLit(i, _) if i == at);
        ok.then(|| (name.clone(), set))
    };
    if body.len() < 2 {
        return None;
    }
    let (Some((i_name, i_set)), Some((x_name, x_set))) = (picked(&body[0], 0), picked(&body[1], 1))
    else {
        return None;
    };
    // The item is read nowhere else.
    let mut rest: Vec<Stmt> = body.drain(2..).collect();
    let mut read = BTreeSet::new();
    let mut bound = BTreeSet::new();
    names_in(&mut rest, &mut read, &mut bound);
    if read.contains(item.as_str()) {
        body.append(&mut rest);
        return None;
    }
    *count += 1;
    let seq_name = format!("__en_s{count}");
    let at = format!("__en_k{count}");
    // A start held in a name is read once, before the loop, as `enumerate` reads it: the
    // body may change the name (docs/DESIGN_V179.md).
    let mut held_start = None;
    let position = match start {
        Some(Expr::Var(name, _)) => {
            let held = format!("__en_b{count}");
            held_start = Some(Stmt::Let {
                name: held.clone(),
                ty: None,
                value: var(&name, line),
                line,
            });
            bin(BinOp::Add, var(&at, line), var(&held, line), line)
        }
        Some(start) => bin(BinOp::Add, var(&at, line), start, line),
        None => var(&at, line),
    };
    // Each name keeps how the parser set it: a Python name set before the loop is updated.
    let put = |set: bool, name: String, value: Expr| {
        if set {
            Stmt::Assign { name, value, line }
        } else {
            Stmt::Let {
                name,
                ty: None,
                value,
                line,
            }
        }
    };
    let item_at = Expr::Index {
        target: Box::new(var(&seq_name, line)),
        index: Box::new(var(&at, line)),
        line,
    };
    let mut inner = vec![put(i_set, i_name, position), put(x_set, x_name, item_at)];
    inner.append(&mut rest);
    // A loop of one turn holds the sequence: `break` in the body ends both.
    let mut outer: Vec<Stmt> = held_start.into_iter().collect();
    outer.push(Stmt::For {
        var: at,
        iter: Expr::Range {
            start: Box::new(Expr::IntLit(0, line)),
            end: Box::new(call("len", vec![var(&seq_name, line)], line)),
            line,
        },
        body: inner,
        line,
    });
    Some(Stmt::For {
        var: seq_name.clone(),
        iter: Expr::ListLit(vec![call("__py_seq", vec![seq], line)], line),
        body: outer,
        line,
    })
}

fn lets_assign(stmts: &mut [Stmt], names: &BTreeSet<String>) {
    for s in stmts.iter_mut() {
        match s {
            Stmt::Let {
                name,
                ty: None,
                value,
                line,
            } if names.contains(name.as_str()) => {
                let value = std::mem::replace(value, Expr::UnitLit(*line));
                *s = Stmt::Assign {
                    name: std::mem::take(name),
                    value,
                    line: *line,
                };
            }
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                lets_assign(then_body, names);
                lets_assign(else_body, names);
            }
            Stmt::While { body, .. } | Stmt::For { body, .. } => lets_assign(body, names),
            Stmt::Try { body, handler, .. } => {
                lets_assign(body, names);
                lets_assign(handler, names);
            }
            _ => {}
        }
    }
}
