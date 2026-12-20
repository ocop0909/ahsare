//! What an uncaught error knows besides its message (docs/DESIGN_V11.md): the values the
//! failing line worked with, the calls that led to it, and from both a repair line.
//!
//! The interpreter records this only on the way out of a failing statement, the same moment
//! it records the line ([`crate::error::note_fault`]): a program that raises no error never
//! comes here. A handler that takes the error (`try`, `a else b`) forgets the record again,
//! so recording has to be cheap: values are copied as they are (a list or map is one shared
//! pointer) into buffers that are reused, and nothing is put into words until an error has
//! stopped the program.

use crate::resolve::VarRef;
use crate::{AhsareInterpreter, LangError, Value};
use std::cell::RefCell;
use std::sync::Arc;

/// How a name of the debug table relates to its line.
pub(crate) const ON_LINE: u8 = 0;
/// The variable of a `for` loop around the line.
pub(crate) const LOOP_VAR: u8 = 1;

/// One name a source line can show: `(line, name, where it lives, relation, body)`. The body
/// is the function's number plus one, 0 outside functions: a line can hold code of two bodies
/// (`a else b` runs `a` in a function of its own), and a place means something in one only.
pub(crate) type LineName = (u32, Box<str>, VarRef, u8, u32);

/// The innermost frames kept in full; of the frames above them only the outermost is kept.
const KEPT: usize = 4;
/// Names shown per frame.
const MAX_NAMES: usize = 10;
/// Parameters recorded per frame.
const MAX_PARAMS: usize = 6;
/// Parameters are numbered from here in a frame's value list.
const PARAM: u32 = 1 << 31;

#[derive(Clone, Copy)]
struct FrameRec {
    line: u32,
    depth: u32,
    unit: u32,
    /// Where the frame's values start in [`Trace::values`].
    start: u32,
}

#[derive(Default)]
struct Trace {
    frames: Vec<FrameRec>,
    /// `(entry of the debug table, or PARAM + position, value)`.
    values: Vec<(u32, Value)>,
    /// Frames between the kept innermost ones and the outermost that are not kept.
    skipped: usize,
    /// Values of places a comprehension emptied on the error's way out, for the statement
    /// the comprehension is part of.
    kept: Vec<(u32, Value)>,
    /// The debug table of the program the record is about. It stays when the record is
    /// forgotten, so a program that handles many errors shares it once.
    table: Option<Arc<[LineName]>>,
}

thread_local! {
    static TRACE: RefCell<Trace> = RefCell::new(Trace::default());
    /// Whether errors a `try` takes are kept for [`take_caught`] (`ahsare run --caught`).
    static LISTENING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The errors kept, and how many more were not.
    static CAUGHT: RefCell<(Vec<CaughtError>, usize)> = const { RefCell::new((Vec::new(), 0)) };
}

/// Errors kept per run by [`set_caught_reported`].
const MAX_CAUGHT: usize = 12;

/// Chooses whether the runs on this thread keep the errors a `try` block takes that the
/// program did not raise itself (a bad index, a missing key, a wrong type): a handler written
/// for the program's own errors hides them. `ahsare run --caught` prints them after the run.
pub(crate) fn caught_reported() -> bool {
    LISTENING.with(std::cell::Cell::get)
}

pub fn set_caught_reported(on: bool) {
    LISTENING.with(|l| l.set(on));
    CAUGHT.with(|c| {
        if let Ok(mut c) = c.try_borrow_mut() {
            c.0.clear();
            c.1 = 0;
        }
    });
}

/// A `try` (not `a else b`) is about to take `err`: keeps it with what was recorded on its
/// way, when the run listens and the error is the runtime's own.
#[cold]
#[inline(never)]
pub(crate) fn caught(err: &LangError, recover_only: bool) {
    if recover_only || !LISTENING.with(std::cell::Cell::get) {
        return;
    }
    if !matches!(
        err,
        LangError::RuntimeError(_) | LangError::UnknownSymbol(_)
    ) {
        return;
    }
    let line = crate::error::fault_line();
    let fault = take();
    CAUGHT.with(|c| {
        if let Ok(mut c) = c.try_borrow_mut() {
            // The same statement failing again in a loop says nothing new.
            if c.0.iter().any(|k| k.line == line && k.error == *err) {
                return;
            }
            if c.0.len() < MAX_CAUGHT {
                c.0.push(CaughtError {
                    error: err.clone(),
                    line,
                    fault,
                });
            } else {
                c.1 += 1;
            }
        }
    });
}

/// The errors kept since [`set_caught_reported`] was switched on, and how many more there
/// were.
pub(crate) fn take_caught() -> (Vec<CaughtError>, usize) {
    CAUGHT.with(|c| {
        c.try_borrow_mut()
            .map(|mut c| (std::mem::take(&mut c.0), std::mem::take(&mut c.1)))
            .unwrap_or_default()
    })
}

/// A runtime error a `try` block took (see [`set_caught_reported`]).
#[derive(Clone, Debug, PartialEq)]
pub struct CaughtError {
    /// The error the handler received as its message.
    pub error: LangError,
    /// The line of the statement that failed.
    pub line: Option<usize>,
    /// What was recorded on the error's way to the handler.
    pub fault: Option<Fault>,
}

/// Forgets the record: the error was handled, or a new run starts.
#[cold]
#[inline(never)]
pub(crate) fn clear() {
    TRACE.with(|t| {
        if let Ok(mut t) = t.try_borrow_mut() {
            t.frames.clear();
            t.values.clear();
            t.kept.clear();
            t.skipped = 0;
        }
    });
}

/// A comprehension failed on one element: its variables still hold that element, and are
/// emptied next. The statement around it shows these values.
#[cold]
#[inline(never)]
pub(crate) fn keep(vars: &[u32], slots: &[Value]) {
    TRACE.with(|t| {
        if let Ok(mut t) = t.try_borrow_mut() {
            for var in vars {
                if let Some(val) = slots.get(*var as usize) {
                    t.kept.push((*var, val.clone()));
                }
            }
        }
    });
}

impl AhsareInterpreter {
    /// [`Self::note_frame`] for a statement `eval.rs` ran.
    #[cold]
    #[inline(never)]
    pub(crate) fn note_stmt(&self, line: u32, act: &crate::eval::Act<'_>) {
        self.note_frame(line, act.depth as u32, act.info.unit, act.slots);
    }

    /// The statement on `line` of the body running `depth` calls deep failed: records the
    /// line as [`crate::error::note_fault`] does, and what the frame `slots` of the body
    /// `unit` held.
    #[cold]
    #[inline(never)]
    pub(crate) fn note_frame(&self, line: u32, depth: u32, unit: u32, slots: &[Value]) {
        if !crate::error::note_fault(line as usize) {
            // The line of a `requires` check: the fault is the caller's.
            return;
        }
        TRACE.with(|t| {
            let Ok(mut t) = t.try_borrow_mut() else {
                return;
            };
            let t = &mut *t;
            if t.frames.last().is_some_and(|f| f.depth <= depth) {
                // A statement around the one that failed, in the same body.
                t.kept.clear();
                return;
            }
            if t.frames.len() > KEPT {
                // Only the outermost frame is kept beyond the innermost ones.
                let last = t.frames.pop().map_or(0, |f| f.start);
                t.values.truncate(last as usize);
                t.skipped += 1;
            }
            let start = t.values.len() as u32;
            t.frames.push(FrameRec {
                line,
                depth,
                unit,
                start,
            });
            let table = self.debug_table();
            if !t
                .table
                .as_ref()
                .is_some_and(|held| Arc::ptr_eq(held, table))
            {
                t.table = Some(Arc::clone(table));
            }
            let from = table.partition_point(|e| e.0 < line);
            for (at, (_, _, place, _, _)) in table[from..]
                .iter()
                .enumerate()
                .take_while(|(_, e)| e.0 == line)
                .filter(|(_, e)| e.4 == unit)
                .take(MAX_NAMES)
            {
                let val = match *place {
                    VarRef::Local(slot) => match t.kept.iter().find(|k| k.0 == slot) {
                        Some((_, val)) => Some(val.clone()),
                        None => slots.get(slot as usize).cloned(),
                    },
                    VarRef::Global(id) | VarRef::Ovr(id) => self.peek_global(id),
                };
                if let Some(val) = val {
                    t.values.push(((from + at) as u32, val));
                }
            }
            // The parameters of a function hold the first places of its frame; how many it
            // has is read from the program text when the record is put into words.
            for (at, val) in slots.iter().take(MAX_PARAMS).enumerate() {
                t.values.push((PARAM + at as u32, val.clone()));
            }
            t.kept.clear();
        });
    }

    /// The value a script-level or global name holds now, if it has one.
    fn peek_global(&self, id: u32) -> Option<Value> {
        if let Some(Some(val)) = self.script.get(id as usize) {
            return Some(val.clone());
        }
        if (id as usize) < self.names.len() {
            return self.vars.get(self.names.name(id)).cloned();
        }
        None
    }
}

/// What the interpreter recorded about the uncaught error of the run that just ended on this
/// thread.
pub(crate) fn take() -> Option<Fault> {
    TRACE.with(|t| {
        let t = t.try_borrow().ok()?;
        let table = t.table.as_ref()?;
        if t.frames.is_empty() {
            return None;
        }
        let frames = t
            .frames
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let end = t
                    .frames
                    .get(i + 1)
                    .map_or(t.values.len(), |n| n.start as usize);
                let here = t.values[f.start as usize..end]
                    .iter()
                    .map(|(at, val)| {
                        let (name, role) = match table.get(*at as usize) {
                            _ if *at >= PARAM => {
                                (String::new(), Role::Param((*at - PARAM) as usize))
                            }
                            Some(e) if e.3 == LOOP_VAR => (e.1.to_string(), Role::LoopVar),
                            Some(e) => (e.1.to_string(), Role::OnLine),
                            None => (String::new(), Role::OnLine),
                        };
                        FaultValue {
                            name,
                            value: val.clone(),
                            role,
                        }
                    })
                    .collect();
                FaultFrame {
                    line: f.line as usize,
                    body: f.unit,
                    here,
                }
            })
            .collect();
        Some(Fault {
            frames,
            skipped: t.skipped,
        })
    })
}

/// How a recorded value relates to the line of its frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// A name the line reads or changes.
    OnLine,
    /// The variable of a `for` loop around the line.
    LoopVar,
    /// The parameter at this position of the function the line is in.
    Param(usize),
}

/// One name and the value it held when the error left its frame.
#[derive(Clone, Debug, PartialEq)]
pub struct FaultValue {
    /// The name as the program wrote it; empty for a parameter until
    /// [`crate::SourceBundle::format_repair`] has looked it up.
    pub name: String,
    /// The value. A secret is never shown.
    pub value: Value,
    /// Why the name is listed.
    pub role: Role,
}

/// One body the error passed on its way out: the failing statement, or a call.
#[derive(Clone, Debug, PartialEq)]
pub struct FaultFrame {
    /// The line of the statement (in the joined source of a program with imports).
    pub line: usize,
    /// Which body the statement is in: a number per function, 0 outside functions. Two
    /// frames of one line with different numbers are an `a else b` and the statement it is
    /// part of.
    pub body: u32,
    /// The names of that line, the loop variables around it and the parameters of its
    /// function, with their values.
    pub here: Vec<FaultValue>,
}

/// What the interpreter recorded about an uncaught error (see [`crate::ProgramRun::fault`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Fault {
    /// The failing statement first, then the call that led to it, and so on outwards.
    pub frames: Vec<FaultFrame>,
    /// Calls left out between the innermost frames and the outermost one (deep recursion).
    pub skipped: usize,
}
