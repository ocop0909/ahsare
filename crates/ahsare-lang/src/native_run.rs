//! When a built program may answer for the interpreter (docs/DESIGN_V14.md).
//!
//! `ahsare run` can hand a program to the executable `ahsare build` makes of it and show that
//! executable's output as its own. It does so only where the two cannot be told apart:
//!
//! * A built program that ends with an error is never shown. The interpreter runs the program
//!   (again, or it is already running) and its report is the one printed. So the built
//!   program must leave nothing behind that a second run would see or repeat: a program that
//!   writes files is not handed over.
//! * A built program that ends without an error must end without one on the interpreter too.
//!   The one limit only the interpreter has is evaluation nesting
//!   ([`crate::limits::MAX_EVAL_DEPTH`]); a program is handed over only when no chain of
//!   calls the call-depth limit allows can reach it.
//!
//! Everything else the two engines share (limits, messages, output) is the business of the
//! native backends and their tests.

use crate::ast::*;
use crate::lexer::lex;
use crate::limits::{MAX_CALL_DEPTH, MAX_EVAL_DEPTH};
use crate::parser::parse;

/// Environment variable a built program reads when it ends: with the value `1` it prints the
/// entry function's result as `Return value: ...`, the last line `ahsare run` prints.
pub const SHOW_RETURN_ENV: &str = "AHSARE_SHOW_RETURN";

/// Environment variable `ahsare run` sets to its own process id for a built program it
/// starts. A built program that finds it ends itself when that process is gone, so a run that
/// is stopped from outside (a time limit, a closed terminal) leaves no program behind that
/// goes on computing for nobody.
pub const PARENT_PID_ENV: &str = "AHSARE_PARENT_PID";

/// The Win32 declarations [`PARENT_WATCH_C`] needs and the dynamic runtime already has.
pub(crate) const WIN_THREAD_DECLS_C: &str = r#"#ifdef _WIN32
__declspec(dllimport) void *__stdcall CreateThread(void *, size_t,
                                                   unsigned long(__stdcall *)(void *), void *,
                                                   unsigned long, unsigned long *);
__declspec(dllimport) unsigned long __stdcall WaitForSingleObject(void *, unsigned long);
#endif
"#;

/// C for both native backends: `ahs_watch_parent()`, called first by `main`. Without
/// [`PARENT_PID_ENV`] it does nothing.
pub(crate) const PARENT_WATCH_C: &str = r#"/* Started by `ahsare run` (AHSARE_PARENT_PID): when that process is gone, this one ends too. */
#ifdef _WIN32
__declspec(dllimport) void *__stdcall OpenProcess(unsigned long, int, unsigned long);
__declspec(dllimport) void __stdcall ExitProcess(unsigned int);
__declspec(dllimport) int __stdcall CloseHandle(void *);
static unsigned long __stdcall ahs_parent_gone(void *parent) {
    WaitForSingleObject(parent, 0xFFFFFFFFUL);
    ExitProcess(1);
    return 0;
}
static void ahs_watch_parent(void) {
    const char *pid = getenv("AHSARE_PARENT_PID");
    void *parent, *thread;
    if (!pid || !pid[0]) return;
    /* 0x00100000: SYNCHRONIZE, the right to wait for the process. */
    parent = OpenProcess(0x00100000UL, 0, strtoul(pid, NULL, 10));
    if (!parent) return;
    thread = CreateThread(NULL, 0, ahs_parent_gone, parent, 0, NULL);
    if (thread) CloseHandle(thread);
}
#else
#include <pthread.h>
#include <sys/select.h>
#include <unistd.h>
static void *ahs_parent_gone(void *arg) {
    long parent = (long)(intptr_t)arg;
    while ((long)getppid() == parent) {
        struct timeval nap;
        nap.tv_sec = 0;
        nap.tv_usec = 100000;
        select(0, NULL, NULL, NULL, &nap);
    }
    _exit(1);
    return NULL;
}
static void ahs_watch_parent(void) {
    const char *pid = getenv("AHSARE_PARENT_PID");
    pthread_t thread;
    long parent;
    if (!pid || !pid[0]) return;
    parent = strtol(pid, NULL, 10);
    if (parent <= 1) return;
    if (pthread_create(&thread, NULL, ahs_parent_gone, (void *)(intptr_t)parent) == 0)
        pthread_detach(thread);
}
#endif
"#;

/// Built-ins whose effect outlives the run.
///
/// They are also what `ahsare undo` takes back (docs/DESIGN_V68.md), which only the
/// interpreter keeps a journal for.
const LASTING_EFFECTS: &[&str] = &["file_write", crate::pyrt::APPEND_FN, crate::pysys::SYS_FN];

/// `None` when the executable built from `source` may answer for `ahsare run`; otherwise the
/// reason it may not, in words for a person.
///
/// A program the checker refuses is answered `None`: building it fails with the checker's
/// own message, and the interpreter reports it.
pub fn native_run_refusal(source: &str) -> Option<String> {
    let program = lex(source).and_then(|tokens| parse(&tokens)).ok()?;
    refusal(&program, MAX_CALL_DEPTH, MAX_EVAL_DEPTH)
}

fn refusal(program: &Program, max_calls: usize, max_eval: usize) -> Option<String> {
    let mut lasting: Option<&'static str> = None;
    let mut deepest = 0usize;
    let mut note = |depth: usize, effect: Option<&'static str>| {
        deepest = deepest.max(depth);
        lasting = lasting.or(effect);
    };
    for m in &program.models {
        for field in &m.fields {
            if let Some(d) = &field.default {
                let (depth, effect) = expr_facts(d);
                note(depth, effect);
            }
        }
    }
    for g in &program.globals {
        let (depth, effect) = expr_facts(&g.init);
        note(depth + 1, effect);
    }
    for c in &program.contracts {
        for line in c.requires.iter().chain(&c.ensures) {
            let (depth, effect) = expr_facts(&line.cond);
            note(depth + 2, effect);
        }
    }
    for body in program
        .functions
        .iter()
        .map(|f| &f.body)
        .chain(program.routes.iter().map(|r| &r.body))
        .chain(std::iter::once(&program.top_stmts))
    {
        let (depth, effect) = stmts_facts(body);
        note(depth, effect);
    }
    if let Some(name) = lasting {
        return Some(format!(
            "the program calls `{name}`: what it writes would be written twice when the \
             interpreter runs it again to report an error"
        ));
    }
    // Every active call adds at most the depth of the deepest body, and one level for the
    // call itself; two more stand for the levels the interpreter counts around a body.
    let per_call = deepest + 3;
    if per_call.saturating_mul(max_calls + 1) >= max_eval {
        return Some(format!(
            "an expression is nested {deepest} levels deep: with enough calls inside each \
             other the interpreter stops at its nesting limit ({max_eval}), a built program \
             has no such limit"
        ));
    }
    None
}

/// (deepest nesting below these statements, a lasting effect one of them has).
fn stmts_facts(stmts: &[Stmt]) -> (usize, Option<&'static str>) {
    let mut out = (0, None);
    for s in stmts {
        let (depth, effect) = stmt_facts(s);
        out = (out.0.max(depth), out.1.or(effect));
    }
    out
}

fn join(parts: &[(usize, Option<&'static str>)]) -> (usize, Option<&'static str>) {
    let mut out = (0, None);
    for (depth, effect) in parts {
        out = (out.0.max(*depth), out.1.or(*effect));
    }
    (out.0 + 1, out.1)
}

/// The statement counts as one level; what it holds stands below it.
fn stmt_facts(s: &Stmt) -> (usize, Option<&'static str>) {
    match s {
        Stmt::Let { value, .. }
        | Stmt::Assign { value, .. }
        | Stmt::CompoundAssign { value, .. } => join(&[expr_facts(value)]),
        Stmt::IndexAssign {
            target,
            index,
            value,
            ..
        } => join(&[expr_facts(target), expr_facts(index), expr_facts(value)]),
        Stmt::FieldAssign { target, value, .. } => join(&[expr_facts(target), expr_facts(value)]),
        Stmt::If {
            cond,
            then_body,
            else_body,
            ..
        } => join(&[
            expr_facts(cond),
            stmts_facts(then_body),
            stmts_facts(else_body),
        ]),
        Stmt::While { cond, body, .. } => join(&[expr_facts(cond), stmts_facts(body)]),
        Stmt::For { iter, body, .. } => join(&[expr_facts(iter), stmts_facts(body)]),
        Stmt::Return { value, .. } => match value {
            Some(v) => join(&[expr_facts(v)]),
            None => (1, None),
        },
        Stmt::Expr { expr, .. } | Stmt::Raise { value: expr, .. } => join(&[expr_facts(expr)]),
        Stmt::Try { body, handler, .. } => join(&[stmts_facts(body), stmts_facts(handler)]),
        Stmt::Break { .. } | Stmt::Continue { .. } => (1, None),
    }
}

fn expr_facts(e: &Expr) -> (usize, Option<&'static str>) {
    let all = |items: &[Expr]| -> (usize, Option<&'static str>) {
        let parts: Vec<_> = items.iter().map(expr_facts).collect();
        join(&parts)
    };
    match e {
        Expr::IntLit(..)
        | Expr::FloatLit(..)
        | Expr::BoolLit(..)
        | Expr::StrLit(..)
        | Expr::UnitLit(..)
        | Expr::QtyLit { .. }
        | Expr::Var(..) => (1, None),
        Expr::StrInterp(parts, _) => {
            let parts: Vec<_> = parts
                .iter()
                .filter_map(|p| match p {
                    InterpPart::Expr(x) => Some(expr_facts(x)),
                    InterpPart::Lit(_) => None,
                })
                .collect();
            join(&parts)
        }
        Expr::Unary { expr, .. } | Expr::Secret { expr, .. } => join(&[expr_facts(expr)]),
        Expr::Binary { left, right, .. } => join(&[expr_facts(left), expr_facts(right)]),
        Expr::Call { name, args, .. } => {
            let (depth, effect) = all(args);
            let own = LASTING_EFFECTS.iter().find(|n| *n == name).copied();
            (depth, effect.or(own))
        }
        Expr::Print { args, .. } | Expr::ListLit(args, _) => all(args),
        Expr::Cond {
            cond,
            then_expr,
            else_expr,
            ..
        } => join(&[
            expr_facts(cond),
            expr_facts(then_expr),
            expr_facts(else_expr),
        ]),
        // A comprehension is a loop: its parts stand one level further down than a call's.
        Expr::ListComp {
            item, iter, cond, ..
        } => {
            let mut parts = vec![expr_facts(item), expr_facts(iter)];
            if let Some(c) = cond {
                parts.push(expr_facts(c));
            }
            let (depth, effect) = join(&parts);
            (depth + 1, effect)
        }
        Expr::MapLit(entries, _) => {
            let parts: Vec<_> = entries
                .iter()
                .flat_map(|(k, v)| [expr_facts(k), expr_facts(v)])
                .collect();
            join(&parts)
        }
        Expr::Range { start, end, .. } => join(&[expr_facts(start), expr_facts(end)]),
        Expr::Index { target, index, .. } => join(&[expr_facts(target), expr_facts(index)]),
        Expr::FieldAccess { target, .. } => join(&[expr_facts(target)]),
        Expr::MethodCall { target, args, .. } => {
            let mut parts = vec![expr_facts(target)];
            parts.extend(args.iter().map(expr_facts));
            join(&parts)
        }
        Expr::ModelInit { fields, .. } => {
            let parts: Vec<_> = fields.iter().map(|(_, v)| expr_facts(v)).collect();
            join(&parts)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::NATIVE_PROFILE;

    fn verdict(source: &str) -> Option<String> {
        let program = parse(&lex(source).unwrap()).unwrap();
        refusal(&program, NATIVE_PROFILE.0, NATIVE_PROFILE.2)
    }

    #[test]
    fn ordinary_programs_are_handed_over() {
        for source in [
            "print(1 + 2)\n",
            "fn fib(n):\n    if n < 2:\n        return n\n    return fib(n - 1) + fib(n - 2)\nprint(fib(20))\n",
            "counts = {}\nfor w in \"a b a\".split(\" \"):\n    counts[w] = (counts[w] else 0) + 1\nprint(counts)\n",
            "text = file_read(\"in.txt\")\nprint(len(text))\n",
        ] {
            assert_eq!(verdict(source), None, "{source}");
        }
    }

    #[test]
    fn a_program_that_writes_files_is_not() {
        for source in [
            "file_write(\"out.txt\", \"x\")\n",
            "fn save(t):\n    return file_write(\"out.txt\", t)\nsave(\"x\")\n",
            "fn main():\n    xs = [file_write(\"a{i}\", \"x\") for i in 0..3]\n    return len(xs)\n",
        ] {
            let why = verdict(source).expect(source);
            assert!(why.contains("`file_write`"), "{why}");
        }
    }

    #[test]
    fn deep_nesting_is_not_handed_over() {
        // Sixteen levels of parentheses in a function that calls itself.
        let deep = format!(
            "fn f(n):\n    if n == 0:\n        return 0\n    return {}f(n - 1){}\nprint(f(5))\n",
            "(1 + ".repeat(16),
            ")".repeat(16)
        );
        let why = verdict(&deep).expect("refused");
        assert!(why.contains("nesting limit"), "{why}");
        let shallow = deep
            .replace(&"(1 + ".repeat(16), "(1 + ")
            .replace(&")".repeat(16), ")");
        assert_eq!(verdict(&shallow), None);
    }

    /// The bound must not be smaller than what the interpreter counts: a program the verdict
    /// hands over never stops at the nesting limit. This crate's tests run with small limits
    /// (see `limits.rs`), where no recursive program is shallow enough to be handed over, so
    /// the question is asked for each depth of recursion: "may `calls` calls of this function
    /// inside each other reach the limit?" must be answered yes whenever they do.
    #[test]
    fn a_handed_over_program_never_reaches_the_nesting_limit() {
        use crate::limits::{MAX_CALL_DEPTH, MAX_EVAL_DEPTH};
        let shapes = [
            "    return @\n",
            "    return 1 + @\n",
            "    return [@][0]\n",
            "    return {\"k\": @}[\"k\"]\n",
            "    return \"{@}\".len\n",
            "    return (0 if n < 0 else @)\n",
            "    return [@ for i in 0..1][0]\n",
            "    return (@ else 0)\n",
            "    return abs(@)\n",
            "    return str(@).len\n",
            "    x = 0\n    for i in 0..1:\n        x = @\n    return x\n",
            "    x = 0\n    while x == 0:\n        x = 1 + @\n    return x\n",
            "    x = 0\n    try:\n        x = @\n    except:\n        x = 0\n    return x\n",
            "    if n > 0:\n        if n > 0:\n            return @\n    return 0\n",
            "    xs = [0]\n    xs[0] = @\n    return xs[0]\n",
        ];
        let (mut handed_over, mut stopped) = (0, 0);
        for shape in shapes {
            for wrap in 0..6 {
                for calls in (4..MAX_CALL_DEPTH - 1).step_by(3) {
                    let call = format!("{}f(n - 1){}", "(0 + ".repeat(wrap), ")".repeat(wrap));
                    let source = format!(
                        "fn f(n):\n    if n == 0:\n        return 0\n{}print(f({calls}))\n",
                        shape.replace('@', &call),
                    );
                    let tokens = lex(&source).unwrap_or_else(|e| panic!("{e}: {source}"));
                    let program = parse(&tokens).unwrap_or_else(|e| panic!("{e}: {source}"));
                    // On the stack the command runs programs on: a test thread's own
                    // stack ends before the limit does (a different error, and how early
                    // depends on the system).
                    let error = crate::stack::run_with_profile_stack(|| {
                        crate::run_source(&source).error.map(|e| e.to_string())
                    });
                    let at_nesting = error.is_some_and(|text| {
                        assert!(!text.contains("thread's stack"), "{text}:\n{source}");
                        text.contains("Evaluation nesting too deep (limit")
                    });
                    stopped += usize::from(at_nesting);
                    // The script's own frame and the function's `calls + 1` frames.
                    if refusal(&program, calls + 2, MAX_EVAL_DEPTH).is_none() {
                        handed_over += 1;
                        assert!(
                            !at_nesting,
                            "handed over, but the interpreter stopped at the nesting limit:\n{source}"
                        );
                    }
                }
            }
        }
        assert!(
            stopped > 100,
            "the shapes never reach the nesting limit ({stopped})"
        );
        assert!(
            handed_over > 100,
            "too few programs were handed over ({handed_over})"
        );
    }
}
