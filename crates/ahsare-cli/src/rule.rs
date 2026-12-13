//! `ahsare rule dedup`: a rule written from examples and decisions instead of from code.
//!
//! The rule drops repeated events: an event is dropped when an earlier event of the same key
//! (or of any key) came less than a window ago. A description like "ignore a repeat within
//! 100 ms" leaves decisions open, and examples rarely settle all of them. The tool works over
//! a finite set of candidate rules, one per combination of these policies:
//!
//! * `boundary`: an event exactly `window_ms` later is accepted (`at_least`) or not
//!   (`more_than`);
//! * `anchor`: the time is measured from the last event seen (`last_seen`) or the last one
//!   accepted (`last_accepted`);
//! * `scope`: one state per key (`per_key`) or one for the whole stream (`global`);
//! * `late_event`: an event earlier than one before it is dropped (`drop`), or the stream must
//!   be sorted and the program stops at the first late event (`require_sorted`). Left
//!   `unresolved`, the program stops there too: it never assumes.
//!
//! Without a decision the tool keeps the candidates consistent with the examples and, for each
//! policy still open, finds the shortest input on which the choices give different outputs:
//! one question per decision, answered by picking an output. With a decision (`--decision`, a
//! small JSON edit) it checks the decision against the examples and, with `--emit DIR`, writes
//! the program (`dedup.ahs`), its cases (`cases.json`, for `ahsare verify`), the decision and
//! an explanation, all from the same decision. Emitting over an earlier decision lists the
//! cases whose output changes.
//!
//! The expected outputs come from this file's reference model, never from running the
//! generated program; the tests check the program against the model on random streams.

use crate::commands::{CliError, Result};
use serde_json::{json, Map, Value as Json};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boundary {
    AtLeast,
    MoreThan,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    LastSeen,
    LastAccepted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    PerKey,
    Global,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Late {
    Unresolved,
    RequireSorted,
    Drop,
}

/// One candidate rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy {
    pub boundary: Boundary,
    pub anchor: Anchor,
    pub scope: Scope,
    pub late: Late,
}

/// The fields and the window every candidate shares.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub key: String,
    pub clock: String,
    pub window_ms: i64,
}

/// Why a stream stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    MissingClock,
    NotInteger,
    MissingKey,
    Late,
}

impl Stop {
    fn name(self) -> &'static str {
        match self {
            Stop::MissingClock => "missing_clock",
            Stop::NotInteger => "not_integer",
            Stop::MissingKey => "missing_key",
            Stop::Late => "late",
        }
    }

    fn parse(s: &str) -> Option<Stop> {
        [
            Stop::MissingClock,
            Stop::NotInteger,
            Stop::MissingKey,
            Stop::Late,
        ]
        .into_iter()
        .find(|v| v.name() == s)
    }

    /// The text the generated program raises contains this.
    fn message(self, frame: &Frame) -> String {
        match self {
            Stop::MissingClock => format!("has no `{}`", frame.clock),
            Stop::NotInteger => format!("`{}` is not an integer", frame.clock),
            Stop::MissingKey => format!("has no `{}`", frame.key),
            Stop::Late => "is late".into(),
        }
    }
}

/// The part of the generated program's error that names the event and the reason.
pub fn error_text(frame: &Frame, at: usize, why: Stop) -> String {
    match why {
        Stop::NotInteger => format!("event {at}: {}", why.message(frame)),
        _ => format!("event {at} {}", why.message(frame)),
    }
}

/// What a candidate does with one stream.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Kept(Vec<Json>),
    Stopped { at: usize, why: Stop },
}

/// The reference model: what `policy` keeps of `events`.
pub fn simulate(frame: &Frame, policy: Policy, events: &[Json]) -> Outcome {
    let mut anchor: BTreeMap<String, i64> = BTreeMap::new();
    let mut latest: Option<i64> = None;
    let mut kept = Vec::new();
    for (i, e) in events.iter().enumerate() {
        let stop = |why| Outcome::Stopped { at: i, why };
        let Some(t) = e.get(&frame.clock) else {
            return stop(Stop::MissingClock);
        };
        let Some(t) = t.as_i64() else {
            return stop(Stop::NotInteger);
        };
        let key = match policy.scope {
            Scope::PerKey => match e.get(&frame.key) {
                Some(k) => ahsare_lang::json_text(k).unwrap_or_default(),
                None => return stop(Stop::MissingKey),
            },
            Scope::Global => String::new(),
        };
        if latest.is_some_and(|l| t < l) {
            match policy.late {
                Late::Drop => continue,
                Late::RequireSorted | Late::Unresolved => return stop(Stop::Late),
            }
        }
        latest = Some(t);
        let accept = match anchor.get(&key) {
            None => true,
            Some(&a) => {
                let elapsed = i128::from(t) - i128::from(a);
                let w = i128::from(frame.window_ms);
                match policy.boundary {
                    Boundary::AtLeast => elapsed >= w,
                    Boundary::MoreThan => elapsed > w,
                }
            }
        };
        if accept || policy.anchor == Anchor::LastSeen {
            anchor.insert(key, t);
        }
        if accept {
            kept.push(e.clone());
        }
    }
    Outcome::Kept(kept)
}

/// Every candidate: 2 boundaries × 2 anchors × 2 scopes × 2 late policies.
pub fn all_candidates() -> Vec<Policy> {
    let mut out = Vec::new();
    for boundary in [Boundary::AtLeast, Boundary::MoreThan] {
        for anchor in [Anchor::LastSeen, Anchor::LastAccepted] {
            for scope in [Scope::PerKey, Scope::Global] {
                for late in [Late::RequireSorted, Late::Drop] {
                    out.push(Policy {
                        boundary,
                        anchor,
                        scope,
                        late,
                    });
                }
            }
        }
    }
    out
}

/// One example: a stream and what the rule must do with it.
#[derive(Clone, Debug)]
pub struct Example {
    pub input: Vec<Json>,
    pub expect: Expect,
}

#[derive(Clone, Debug)]
pub enum Expect {
    Kept(Vec<Json>),
    Stopped { at: Option<usize>, why: Stop },
}

impl Expect {
    fn matches(&self, outcome: &Outcome) -> bool {
        match (self, outcome) {
            (Expect::Kept(a), Outcome::Kept(b)) => a == b,
            (
                Expect::Stopped { at, why },
                Outcome::Stopped {
                    at: b_at,
                    why: b_why,
                },
            ) => why == b_why && at.is_none_or(|a| a == *b_at),
            _ => false,
        }
    }
}

/// An event written in full, or as shorthand: `40` (key `a` at 40 ms) or `"B@40"`.
fn event(frame: &Frame, v: &Json, at: &str) -> std::result::Result<Json, String> {
    let make = |key: &str, t: i64| {
        let mut m = Map::new();
        m.insert(frame.key.clone(), json!(key));
        m.insert(frame.clock.clone(), json!(t));
        Json::Object(m)
    };
    match v {
        Json::Object(_) => Ok(v.clone()),
        Json::Number(n) => n
            .as_i64()
            .map(|t| make("a", t))
            .ok_or_else(|| format!("{at}: shorthand times are integers, not {n}")),
        Json::String(s) => {
            let (key, t) = s
                .split_once('@')
                .ok_or_else(|| format!("{at}: shorthand events are \"KEY@TIME\", not {s:?}"))?;
            let t: i64 = t
                .parse()
                .map_err(|_| format!("{at}: {s:?} has no integer time after `@`"))?;
            Ok(make(key, t))
        }
        other => Err(format!(
            "{at}: an event is an object, a time or \"KEY@TIME\", not {other}"
        )),
    }
}

fn events(frame: &Frame, v: &Json, at: &str) -> std::result::Result<Vec<Json>, String> {
    let list = v
        .as_array()
        .ok_or_else(|| format!("{at} must be a list of events"))?;
    list.iter()
        .enumerate()
        .map(|(i, e)| event(frame, e, &format!("{at}[{i}]")))
        .collect()
}

/// A short form of an event for questions: `A@40` when the event has only the key and the
/// clock, the event itself otherwise.
fn short(frame: &Frame, e: &Json) -> Json {
    if let (Some(Json::String(k)), Some(t), Some(2)) = (
        e.get(&frame.key),
        e.get(&frame.clock).and_then(Json::as_i64),
        e.as_object().map(Map::len),
    ) {
        if !k.contains('@') {
            return json!(format!("{k}@{t}"));
        }
    }
    e.clone()
}

fn show(frame: &Frame, outcome: &Outcome) -> Json {
    match outcome {
        Outcome::Kept(list) => Json::Array(list.iter().map(|e| short(frame, e)).collect()),
        Outcome::Stopped { at, why } => json!({"error": why.name(), "at": at}),
    }
}

fn show_input(frame: &Frame, input: &[Json]) -> Json {
    Json::Array(input.iter().map(|e| short(frame, e)).collect())
}

/// The examples file: the frame and the examples.
pub fn read_examples(text: &str) -> std::result::Result<(Frame, Vec<Example>), String> {
    let doc: Json = serde_json::from_str(text).map_err(|e| format!("not JSON: {e}"))?;
    if doc.get("operation").and_then(Json::as_str) != Some("deduplicate") {
        return Err("`operation` must be \"deduplicate\"".into());
    }
    let field = |name: &str| {
        doc.get(name)
            .and_then(Json::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .ok_or_else(|| format!("`{name}` must name a field"))
    };
    let window_ms = doc
        .get("window_ms")
        .and_then(Json::as_i64)
        .filter(|w| *w > 0)
        .ok_or("`window_ms` must be a positive integer")?;
    let frame = Frame {
        key: field("key")?,
        clock: field("clock")?,
        window_ms,
    };
    if frame.key == frame.clock {
        return Err("`key` and `clock` must be different fields".into());
    }
    let list = doc
        .get("examples")
        .and_then(Json::as_array)
        .filter(|l| !l.is_empty())
        .ok_or("`examples` must be a non-empty list")?;
    let mut out = Vec::new();
    for (i, ex) in list.iter().enumerate() {
        let at = format!("examples[{i}]");
        let input = events(
            &frame,
            ex.get("input").unwrap_or(&Json::Null),
            &format!("{at}.input"),
        )?;
        let expect = match (ex.get("output"), ex.get("error")) {
            (Some(o), None) => Expect::Kept(events(&frame, o, &format!("{at}.output"))?),
            (None, Some(Json::String(e))) => Expect::Stopped {
                why: Stop::parse(e).ok_or_else(|| {
                    format!("{at}.error is one of missing_clock, not_integer, missing_key, late; not {e:?}")
                })?,
                at: match ex.get("at") {
                    None => None,
                    Some(v) => Some(
                        v.as_u64()
                            .ok_or_else(|| format!("{at}.at must be an event index"))?
                            as usize,
                    ),
                },
            },
            _ => return Err(format!("{at} needs exactly one of `output` and `error`")),
        };
        out.push(Example { input, expect });
    }
    Ok((frame, out))
}

/// The policies a decision fixes; `None` where it says `unresolved`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decision {
    pub boundary: Option<Boundary>,
    pub anchor: Option<Anchor>,
    pub scope: Option<Scope>,
    pub late: Late,
}

impl Decision {
    fn policy(&self) -> Option<Policy> {
        Some(Policy {
            boundary: self.boundary?,
            anchor: self.anchor?,
            scope: self.scope?,
            late: self.late,
        })
    }

    fn open(&self) -> Vec<&'static str> {
        let mut v = Vec::new();
        if self.boundary.is_none() {
            v.push("boundary");
        }
        if self.anchor.is_none() {
            v.push("anchor");
        }
        if self.scope.is_none() {
            v.push("scope");
        }
        v
    }
}

/// Reads a decision. `window_ms` with `boundary`, or the single field
/// `accept_when_elapsed_ms_at_least` / `accept_when_elapsed_ms_more_than`.
pub fn read_decision(text: &str, frame: &Frame) -> std::result::Result<Decision, String> {
    let doc: Json = serde_json::from_str(text).map_err(|e| format!("not JSON: {e}"))?;
    let obj = doc.as_object().ok_or("a decision is a JSON object")?;
    let known = [
        "operation",
        "key",
        "clock",
        "window_ms",
        "boundary",
        "accept_when_elapsed_ms_at_least",
        "accept_when_elapsed_ms_more_than",
        "anchor",
        "scope",
        "late_event",
    ];
    if let Some(k) = obj.keys().find(|k| !known.contains(&k.as_str())) {
        return Err(format!("unknown field `{k}`"));
    }
    if doc.get("operation").and_then(Json::as_str) != Some("deduplicate") {
        return Err("`operation` must be \"deduplicate\"".into());
    }
    for (name, want) in [("key", &frame.key), ("clock", &frame.clock)] {
        if doc.get(name).and_then(Json::as_str) != Some(want.as_str()) {
            return Err(format!("`{name}` must be \"{want}\", as in the examples"));
        }
    }
    let pick = |name: &str, options: &[&str]| -> std::result::Result<Option<usize>, String> {
        match doc.get(name).and_then(Json::as_str) {
            Some("unresolved") => Ok(None),
            Some(v) => options
                .iter()
                .position(|o| *o == v)
                .map(Some)
                .ok_or_else(|| {
                    format!(
                        "`{name}` is one of {}, or \"unresolved\"; not {v:?}",
                        options.join(", ")
                    )
                }),
            None => Err(format!(
                "`{name}` is missing (write \"unresolved\" to leave it open)"
            )),
        }
    };
    let at_least = doc.get("accept_when_elapsed_ms_at_least");
    let more_than = doc.get("accept_when_elapsed_ms_more_than");
    let (window, boundary) = match (at_least, more_than, doc.get("boundary")) {
        (Some(w), None, None) => (w.as_i64(), Some(Boundary::AtLeast)),
        (None, Some(w), None) => (w.as_i64(), Some(Boundary::MoreThan)),
        (None, None, Some(_)) => (
            doc.get("window_ms").and_then(Json::as_i64),
            pick("boundary", &["at_least", "more_than"])?
                .map(|i| [Boundary::AtLeast, Boundary::MoreThan][i]),
        ),
        _ => {
            return Err(
                "give the boundary once: `boundary` with `window_ms`, or one `accept_when_elapsed_ms_*` field"
                    .into(),
            )
        }
    };
    if window != Some(frame.window_ms) {
        return Err(format!(
            "the window must be {} ms, as in the examples",
            frame.window_ms
        ));
    }
    let late = match doc.get("late_event").and_then(Json::as_str) {
        Some("unresolved") => Late::Unresolved,
        Some("require_sorted") => Late::RequireSorted,
        Some("drop") => Late::Drop,
        Some(v) => {
            return Err(format!(
                "`late_event` is require_sorted, drop or unresolved; not {v:?}"
            ))
        }
        None => {
            return Err("`late_event` is missing (write \"unresolved\" to leave it open)".into())
        }
    };
    Ok(Decision {
        boundary,
        anchor: pick("anchor", &["last_seen", "last_accepted"])?
            .map(|i| [Anchor::LastSeen, Anchor::LastAccepted][i]),
        scope: pick("scope", &["per_key", "global"])?.map(|i| [Scope::PerKey, Scope::Global][i]),
        late,
    })
}

fn decision_json(frame: &Frame, d: &Decision) -> Json {
    let name = |s: Option<&'static str>| s.unwrap_or("unresolved");
    json!({
        "operation": "deduplicate",
        "key": frame.key,
        "clock": frame.clock,
        "window_ms": frame.window_ms,
        "boundary": name(d.boundary.map(|b| match b {
            Boundary::AtLeast => "at_least",
            Boundary::MoreThan => "more_than",
        })),
        "anchor": name(d.anchor.map(|a| match a {
            Anchor::LastSeen => "last_seen",
            Anchor::LastAccepted => "last_accepted",
        })),
        "scope": name(d.scope.map(|s| match s {
            Scope::PerKey => "per_key",
            Scope::Global => "global",
        })),
        "late_event": match d.late {
            Late::Unresolved => "unresolved",
            Late::RequireSorted => "require_sorted",
            Late::Drop => "drop",
        },
    })
}

/// The open decisions the search works on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dim {
    Boundary,
    Anchor,
    Scope,
}

impl Dim {
    fn name(self) -> &'static str {
        match self {
            Dim::Boundary => "boundary",
            Dim::Anchor => "anchor",
            Dim::Scope => "scope",
        }
    }

    fn value(self, p: &Policy) -> &'static str {
        match self {
            Dim::Boundary => match p.boundary {
                Boundary::AtLeast => "at_least",
                Boundary::MoreThan => "more_than",
            },
            Dim::Anchor => match p.anchor {
                Anchor::LastSeen => "last_seen",
                Anchor::LastAccepted => "last_accepted",
            },
            Dim::Scope => match p.scope {
                Scope::PerKey => "per_key",
                Scope::Global => "global",
            },
        }
    }
}

/// Sorted streams of up to four events over two keys and six times around the window,
/// shortest first, then with fewer keys, then by time.
fn search_space(frame: &Frame) -> Vec<Vec<Json>> {
    let w = frame.window_ms;
    let mut times = vec![0, w * 2 / 5, w * 3 / 5, w, w * 6 / 5, 2 * w];
    times.sort_unstable();
    times.dedup();
    let mut out: Vec<Vec<(usize, i64)>> = Vec::new();
    let mut layer: Vec<Vec<(usize, i64)>> = vec![Vec::new()];
    for _ in 0..4 {
        let mut next = Vec::new();
        for seq in &layer {
            let keys_used = seq.iter().map(|e| e.0 + 1).max().unwrap_or(0);
            let floor = seq.last().map_or(0, |e| e.1);
            for k in 0..=keys_used.min(1) {
                for &t in times.iter().filter(|&&t| t >= floor) {
                    let mut s = seq.clone();
                    s.push((k, t));
                    next.push(s);
                }
            }
        }
        next.sort_by_key(|s| {
            let keys = s.iter().map(|e| e.0).max().unwrap_or(0);
            (keys, s.iter().map(|e| e.1).collect::<Vec<_>>(), s.clone())
        });
        out.extend(next.iter().cloned());
        layer = next;
    }
    out.into_iter()
        .map(|s| {
            s.into_iter()
                .map(|(k, t)| {
                    let mut m = Map::new();
                    m.insert(frame.key.clone(), json!(["A", "B"][k]));
                    m.insert(frame.clock.clone(), json!(t));
                    Json::Object(m)
                })
                .collect()
        })
        .collect()
}

/// The first input on which the candidates' outputs split exactly along `dim` (every value of
/// `dim` gives one output, different values different outputs); failing that, the first input
/// on which two candidates that differ in `dim` disagree. Also returns how many were tried.
fn distinguish(
    frame: &Frame,
    space: &[Vec<Json>],
    cands: &[Policy],
    dim: Dim,
) -> (Option<(Vec<Json>, bool)>, usize) {
    let mut fallback = None;
    for (n, input) in space.iter().enumerate() {
        let mut by_value: BTreeMap<&str, Vec<Outcome>> = BTreeMap::new();
        for p in cands {
            by_value
                .entry(dim.value(p))
                .or_default()
                .push(simulate(frame, *p, input));
        }
        let uniform = by_value
            .values()
            .all(|v| v.windows(2).all(|w| w[0] == w[1]));
        let firsts: Vec<&Outcome> = by_value.values().map(|v| &v[0]).collect();
        let distinct = firsts
            .iter()
            .enumerate()
            .all(|(i, a)| firsts[..i].iter().all(|b| b != a));
        if uniform && distinct && firsts.len() > 1 {
            return (Some((input.clone(), true)), n + 1);
        }
        if fallback.is_none() {
            let differs = cands.iter().any(|p| {
                cands.iter().any(|q| {
                    dim.value(p) != dim.value(q)
                        && simulate(frame, *p, input) != simulate(frame, *q, input)
                })
            });
            if differs {
                fallback = Some(input.clone());
            }
        }
    }
    (fallback.map(|i| (i, false)), space.len())
}

/// A stream with one late event: `A@0, A@2w, A@w`.
fn late_input(frame: &Frame) -> Vec<Json> {
    let w = frame.window_ms;
    [0, 2 * w, w]
        .iter()
        .map(|&t| event(frame, &json!(format!("A@{t}")), "").expect("well-formed shorthand"))
        .collect()
}

/// The report without a decision: what the examples leave open, and the question that
/// settles each open decision.
pub fn analyse(frame: &Frame, examples: &[Example]) -> Json {
    let started = Instant::now();
    let all = all_candidates();
    let consistent: Vec<Policy> = all
        .iter()
        .copied()
        .filter(|p| {
            examples
                .iter()
                .all(|ex| ex.expect.matches(&simulate(frame, *p, &ex.input)))
        })
        .collect();
    if consistent.is_empty() {
        // Which examples no candidate satisfies together: report each that fails alone first.
        let alone: Vec<usize> = (0..examples.len())
            .filter(|&i| {
                !all.iter().any(|p| {
                    examples[i]
                        .expect
                        .matches(&simulate(frame, *p, &examples[i].input))
                })
            })
            .collect();
        return json!({
            "ok": false,
            "operation": "deduplicate",
            "error": if alone.is_empty() {
                "no candidate rule satisfies all examples together; they contradict each other".to_string()
            } else {
                format!("no candidate rule gives the expected result for examples {alone:?}")
            },
            "candidates": {"total": all.len(), "consistent": 0},
        });
    }
    let space = search_space(frame);
    let mut tried = 0;
    let mut questions = Vec::new();
    let mut decided = Map::new();
    for dim in [Dim::Boundary, Dim::Anchor, Dim::Scope] {
        let values: std::collections::BTreeSet<&str> =
            consistent.iter().map(|p| dim.value(p)).collect();
        if values.len() == 1 {
            decided.insert(dim.name().into(), json!(values.into_iter().next()));
            continue;
        }
        let (found, n) = distinguish(frame, &space, &consistent, dim);
        tried += n;
        if let Some((input, clean)) = found {
            let mut options = Vec::new();
            for v in &values {
                let p = consistent
                    .iter()
                    .find(|p| dim.value(p) == *v)
                    .expect("value present");
                options.push(json!({
                    "choose": {dim.name(): v},
                    "output": show(frame, &simulate(frame, *p, &input)),
                }));
            }
            questions.push(json!({
                "decision": dim.name(),
                "input": show_input(frame, &input),
                "options": options,
                "clean": clean,
            }));
        }
    }
    let lates: std::collections::BTreeSet<&str> = consistent
        .iter()
        .map(|p| {
            if p.late == Late::Drop {
                "drop"
            } else {
                "require_sorted"
            }
        })
        .collect();
    let late_status = if lates.len() == 1 {
        let v = *lates.iter().next().expect("one value");
        decided.insert("late_event".into(), json!(v));
        json!({"status": v})
    } else {
        let input = late_input(frame);
        let base = consistent[0];
        let outputs: Vec<Json> = [Late::RequireSorted, Late::Drop]
            .iter()
            .map(|&late| {
                json!({
                    "choose": {"late_event": if late == Late::Drop { "drop" } else { "require_sorted" }},
                    "output": show(frame, &simulate(frame, Policy { late, ..base }, &input)),
                })
            })
            .collect();
        json!({
            "status": "unresolved",
            "why": "no example has an event earlier than one before it; the program will stop at the first late event until you decide",
            "question": {"decision": "late_event", "input": show_input(frame, &input), "options": outputs},
        })
    };
    let pick = |dim: &str| {
        decided
            .get(dim)
            .and_then(Json::as_str)
            .unwrap_or("unresolved")
            .to_string()
    };
    let draft = json!({
        "operation": "deduplicate",
        "key": frame.key,
        "clock": frame.clock,
        "window_ms": frame.window_ms,
        "boundary": pick("boundary"),
        "anchor": pick("anchor"),
        "scope": pick("scope"),
        "late_event": pick("late_event"),
    });
    json!({
        "ok": true,
        "operation": "deduplicate",
        "examples": examples.len(),
        "candidates": {"total": all.len(), "consistent": consistent.len()},
        "decided": decided,
        "questions": questions,
        "late_event": late_status,
        "search": {
            "inputs_tried": tried,
            "space": space.len(),
            "max_events": 4,
            "keys": ["A", "B"],
            "elapsed_ms": started.elapsed().as_millis() as u64,
        },
        "not_covered": [
            "windows other than window_ms (the window is given, not searched)",
            "clock values that are not integers (the program stops at them)",
            "time differences beyond 64 bits (the program stops with an overflow)",
            "rules other than deduplication over these four policies",
        ],
        "draft_decision": draft,
    })
}

/// The generated program for a complete decision.
pub fn program(frame: &Frame, p: Policy) -> String {
    let lit = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    let (clock, key) = (lit(&frame.clock), lit(&frame.key));
    let w = frame.window_ms;
    let mut s = String::new();
    s.push_str("dedup(events):\n");
    s.push_str("    var anchor = {}\n    var latest = 0\n    var kept = []\n    var i = 0\n");
    s.push_str("    for e in events:\n");
    s.push_str(&format!(
        "        if not e.contains(\"{clock}\"):\n            raise \"event {{i}} {}\"\n",
        lit(&Stop::MissingClock.message(frame))
    ));
    s.push_str(&format!("        t = e[\"{clock}\"]\n"));
    s.push_str(&format!(
        "        if type(t) != \"Int\":\n            raise \"event {{i}}: {}\"\n",
        lit(&Stop::NotInteger.message(frame))
    ));
    match p.scope {
        Scope::PerKey => {
            s.push_str(&format!(
                "        if not e.contains(\"{key}\"):\n            raise \"event {{i}} {}\"\n",
                lit(&Stop::MissingKey.message(frame))
            ));
            s.push_str(&format!("        k = json_encode(e[\"{key}\"])\n"));
        }
        Scope::Global => s.push_str("        k = \"\"\n"),
    }
    let cmp = match p.boundary {
        Boundary::AtLeast => ">=",
        Boundary::MoreThan => ">",
    };
    let body = |indent: &str| {
        let mut b = String::new();
        b.push_str(&format!("{indent}latest = t\n"));
        b.push_str(&format!(
            "{indent}accept = not anchor.contains(k) or t - anchor[k] {cmp} {w}\n"
        ));
        match p.anchor {
            Anchor::LastSeen => {
                b.push_str(&format!("{indent}if accept:\n{indent}    kept.append(e)\n"));
                b.push_str(&format!("{indent}anchor[k] = t\n"));
            }
            Anchor::LastAccepted => {
                b.push_str(&format!(
                    "{indent}if accept:\n{indent}    kept.append(e)\n{indent}    anchor[k] = t\n"
                ));
            }
        }
        b
    };
    match p.late {
        Late::Drop => {
            s.push_str("        if i == 0 or t >= latest:\n");
            s.push_str(&body("            "));
        }
        Late::RequireSorted | Late::Unresolved => {
            s.push_str(&format!(
                "        if i > 0 and t < latest:\n            raise \"event {{i}} {}: `{clock}` {{t}} is before {{latest}}\"\n",
                lit(&Stop::Late.message(frame))
            ));
            s.push_str(&body("        "));
        }
    }
    s.push_str("        i = i + 1\n    return kept\n\n");
    s.push_str("print(json_encode(dedup(json_decode_exact(file_read(\"events.json\")))))\n");
    s
}

fn explanation(frame: &Frame, d: &Decision, p: Policy) -> String {
    let (key, clock, w) = (&frame.key, &frame.clock, frame.window_ms);
    let scope = match p.scope {
        Scope::PerKey => format!("Events are compared only with events of the same `{key}`."),
        Scope::Global => "All events share one state, whatever their key.".into(),
    };
    let anchor = match p.anchor {
        Anchor::LastSeen => "the last event seen (a dropped repeat also restarts the window)",
        Anchor::LastAccepted => {
            "the last event kept (a dropped repeat does not restart the window)"
        }
    };
    let boundary = match p.boundary {
        Boundary::AtLeast => format!("An event exactly {w} ms later is kept."),
        Boundary::MoreThan => {
            format!("An event exactly {w} ms later is dropped; it must be more than {w} ms later.")
        }
    };
    let late = match d.late {
        Late::Drop => "An event earlier than one before it (a late event) is dropped and changes nothing.".to_string(),
        Late::RequireSorted => "The stream must be sorted by time: the program stops with an error at the first late event.".to_string(),
        Late::Unresolved => "**Open decision:** what to do with a late event (earlier than one before it) was not decided. Until it is, the program stops with an error at the first late event instead of guessing.".to_string(),
    };
    format!(
        "# Deduplication rule\n\nGenerated by `ahsare rule dedup` from `decision.json`; change the decision and emit again rather than editing `dedup.ahs`.\n\n\
- An event is dropped when it comes less than {w} ms after {anchor}; time is `{clock}`, in milliseconds.\n\
- {boundary}\n- {scope}\n- {late}\n\
- An event without an integer `{clock}`{} stops the program with an error naming the event.\n\n\
`cases.json` holds the examples and one case per decision; run `ahsare verify dedup.ahs --cases cases.json`.\n",
        match p.scope {
            Scope::PerKey => format!(" or without `{key}`"),
            Scope::Global => String::new(),
        }
    )
}

/// The cases that pin a decision: the examples, the shortest input for each policy, and the
/// edges (same time, other key, late event, missing fields, empty stream).
fn case_inputs(frame: &Frame, examples: &[Example]) -> Vec<(String, Vec<Json>)> {
    let mut out: Vec<(String, Vec<Json>)> = examples
        .iter()
        .enumerate()
        .map(|(i, ex)| (format!("example {}", i + 1), ex.input.clone()))
        .collect();
    let all = all_candidates();
    let space = search_space(frame);
    for dim in [Dim::Boundary, Dim::Anchor, Dim::Scope] {
        if let (Some((input, _)), _) = distinguish(frame, &space, &all, dim) {
            out.push((format!("decides {}", dim.name()), input));
        }
    }
    let w = frame.window_ms;
    let ev = |s: String| event(frame, &json!(s), "").expect("well-formed shorthand");
    out.push(("same time".into(), vec![ev("A@0".into()), ev("A@0".into())]));
    out.push((
        "other key".into(),
        vec![ev("A@0".into()), ev(format!("B@{}", w * 2 / 5))],
    ));
    out.push(("late event".into(), late_input(frame)));
    out.push(("empty stream".into(), Vec::new()));
    let mut no_clock = Map::new();
    no_clock.insert(frame.key.clone(), json!("A"));
    out.push(("no clock".into(), vec![Json::Object(no_clock)]));
    let mut float_clock = Map::new();
    float_clock.insert(frame.key.clone(), json!("A"));
    float_clock.insert(frame.clock.clone(), json!(1.5));
    out.push((
        "clock not an integer".into(),
        vec![Json::Object(float_clock)],
    ));
    let mut no_key = Map::new();
    no_key.insert(frame.clock.clone(), json!(0));
    out.push(("no key".into(), vec![Json::Object(no_key)]));
    out
}

fn case_json(
    frame: &Frame,
    p: Policy,
    name: &str,
    input: &[Json],
) -> std::result::Result<Json, String> {
    let events = ahsare_lang::json_text(&Json::Array(input.to_vec()))?;
    let mut case = json!({"name": name, "files": {"events.json": events + "\n"}});
    match simulate(frame, p, input) {
        Outcome::Kept(list) => {
            case["stdout"] = json!(ahsare_lang::json_text(&Json::Array(list))? + "\n");
        }
        Outcome::Stopped { at, why } => {
            case["error"] = json!(error_text(frame, at, why));
        }
    }
    Ok(case)
}

/// What `ahsare rule dedup` was asked to do.
pub struct RuleOptions {
    pub examples: String,
    pub decision: Option<String>,
    pub emit: Option<String>,
}

fn read(path: &str) -> Result<String> {
    std::fs::read_to_string(path).map_err(|_| CliError::FileNotFound(path.to_string()))
}

/// `ahsare rule dedup <examples.json> [--decision d.json] [--emit DIR]`: prints one JSON
/// record; exits non-zero when the examples contradict every candidate, the decision
/// contradicts the examples, or `--emit` is asked with a decision still open.
pub fn cmd_rule(opts: &RuleOptions) -> Result<()> {
    let (frame, examples) = read_examples(&read(&opts.examples)?)
        .map_err(|e| CliError::InvalidArgs(format!("'{}': {e}", opts.examples)))?;
    let mut record = analyse(&frame, &examples);
    if record["ok"] != true {
        println!(
            "{}",
            serde_json::to_string_pretty(&record).expect("JSON values serialize")
        );
        return Err(CliError::Diagnostic(format!(
            "rule failed: {}",
            record["error"]
                .as_str()
                .unwrap_or("the examples contradict every candidate")
        )));
    }
    let Some(path) = &opts.decision else {
        if opts.emit.is_some() {
            return Err(CliError::InvalidArgs("--emit needs --decision".into()));
        }
        println!(
            "{}",
            serde_json::to_string_pretty(&record).expect("JSON values serialize")
        );
        return Ok(());
    };
    let decision = read_decision(&read(path)?, &frame)
        .map_err(|e| CliError::InvalidArgs(format!("'{path}': {e}")))?;
    let open = decision.open();
    record["decision"] = decision_json(&frame, &decision);
    record["open"] = json!(open);
    // A complete decision must give every example's expected result.
    if let Some(p) = decision.policy() {
        let failing: Vec<usize> = examples
            .iter()
            .enumerate()
            .filter(|(_, ex)| !ex.expect.matches(&simulate(&frame, p, &ex.input)))
            .map(|(i, _)| i)
            .collect();
        if !failing.is_empty() {
            record["ok"] = json!(false);
            record["error"] = json!(format!("the decision contradicts examples {failing:?}"));
            record["contradicted"] = json!(failing
                .iter()
                .map(|&i| json!({
                    "example": i,
                    "input": show_input(&frame, &examples[i].input),
                    "decision_gives": show(&frame, &simulate(&frame, p, &examples[i].input)),
                }))
                .collect::<Vec<_>>());
            println!(
                "{}",
                serde_json::to_string_pretty(&record).expect("JSON values serialize")
            );
            return Err(CliError::Diagnostic(format!(
                "rule failed: the decision in '{path}' contradicts the examples"
            )));
        }
    }
    if let Some(dir) = &opts.emit {
        let Some(p) = decision.policy() else {
            record["ok"] = json!(false);
            record["error"] = json!(format!(
                "cannot emit with open decisions: {}",
                open.join(", ")
            ));
            println!(
                "{}",
                serde_json::to_string_pretty(&record).expect("JSON values serialize")
            );
            return Err(CliError::Diagnostic(format!(
                "rule failed: decide {} before --emit",
                open.join(", ")
            )));
        };
        let dir = Path::new(dir);
        std::fs::create_dir_all(dir)?;
        let inputs = case_inputs(&frame, &examples);
        // The preview of a changed decision: cases whose result differs from the last emit's.
        let previous = std::fs::read_to_string(dir.join("decision.json"))
            .ok()
            .and_then(|t| read_decision(&t, &frame).ok())
            .and_then(|d| d.policy());
        if let Some(old) = previous.filter(|old| *old != p) {
            let changed: Vec<Json> = inputs
                .iter()
                .filter_map(|(name, input)| {
                    let (a, b) = (simulate(&frame, old, input), simulate(&frame, p, input));
                    (a != b).then(|| {
                        json!({
                            "case": name,
                            "input": show_input(&frame, input),
                            "before": show(&frame, &a),
                            "after": show(&frame, &b),
                        })
                    })
                })
                .collect();
            record["changed_cases"] = json!(changed);
        }
        let cases: Vec<Json> = inputs
            .iter()
            .map(|(name, input)| case_json(&frame, p, name, input))
            .collect::<std::result::Result<_, _>>()
            .map_err(CliError::InvalidArgs)?;
        let pretty =
            |v: &Json| serde_json::to_string_pretty(v).expect("JSON values serialize") + "\n";
        std::fs::write(dir.join("dedup.ahs"), program(&frame, p))?;
        std::fs::write(dir.join("cases.json"), pretty(&json!({"cases": cases})))?;
        std::fs::write(
            dir.join("decision.json"),
            pretty(&decision_json(&frame, &decision)),
        )?;
        std::fs::write(
            dir.join("EXPLANATION.md"),
            explanation(&frame, &decision, p),
        )?;
        record["emitted"] = json!({
            "dir": dir.display().to_string(),
            "files": ["dedup.ahs", "cases.json", "decision.json", "EXPLANATION.md"],
            "cases": cases.len(),
        });
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&record).expect("JSON values serialize")
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> Frame {
        Frame {
            key: "event_id".into(),
            clock: "event_time_ms".into(),
            window_ms: 100,
        }
    }

    fn ex(text: &str) -> (Frame, Vec<Example>) {
        read_examples(text).unwrap()
    }

    const AUDIT: &str = r#"{"operation": "deduplicate", "key": "event_id", "clock": "event_time_ms",
        "window_ms": 100, "examples": [{"input": [0, 40, 160], "output": [0, 160]}]}"#;

    #[test]
    fn the_audit_example_leaves_four_decisions_and_asks_the_shortest_questions() {
        let (f, examples) = ex(AUDIT);
        let r = analyse(&f, &examples);
        assert_eq!(r["ok"], true);
        assert_eq!(r["candidates"]["total"], 16);
        let q: Vec<(&str, &Json)> = r["questions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|q| (q["decision"].as_str().unwrap(), &q["input"]))
            .collect();
        assert_eq!(q[0], ("boundary", &json!(["A@0", "A@100"])));
        assert_eq!(q[1].0, "anchor");
        assert_eq!(q[1].1.as_array().unwrap().len(), 3);
        // Two keys at the same time: shorter than the audit's A@0, B@40 and just as decisive.
        assert_eq!(q[2], ("scope", &json!(["A@0", "B@0"])));
        for q in r["questions"].as_array().unwrap() {
            assert_eq!(q["clean"], true, "{q}");
            let outs: Vec<&Json> = q["options"]
                .as_array()
                .unwrap()
                .iter()
                .map(|o| &o["output"])
                .collect();
            assert_ne!(outs[0], outs[1]);
        }
        assert_eq!(r["late_event"]["status"], "unresolved");
        assert_eq!(r["draft_decision"]["late_event"], "unresolved");
        assert_eq!(r["draft_decision"]["boundary"], "unresolved");
    }

    #[test]
    fn answering_the_questions_closes_the_decisions() {
        let text = r#"{"operation": "deduplicate", "key": "event_id", "clock": "event_time_ms",
            "window_ms": 100, "examples": [
              {"input": [0, 40, 160], "output": [0, 160]},
              {"input": [0, 100], "output": [0, 100]},
              {"input": [0, 60, 120], "output": [0, 120]},
              {"input": ["A@0", "B@40"], "output": ["A@0", "B@40"]},
              {"input": [0, 200, 100], "error": "late", "at": 2}]}"#;
        let (f, examples) = ex(text);
        let r = analyse(&f, &examples);
        assert_eq!(r["candidates"]["consistent"], 1, "{r}");
        assert_eq!(r["questions"], json!([]));
        assert_eq!(
            r["draft_decision"],
            json!({"operation": "deduplicate", "key": "event_id", "clock": "event_time_ms",
                   "window_ms": 100, "boundary": "at_least", "anchor": "last_accepted",
                   "scope": "per_key", "late_event": "require_sorted"})
        );
    }

    #[test]
    fn contradicting_examples_are_reported() {
        let (f, examples) = ex(
            r#"{"operation": "deduplicate", "key": "k", "clock": "t", "window_ms": 10,
            "examples": [{"input": [0, 5], "output": [0, 5]}]}"#,
        );
        let r = analyse(&f, &examples);
        assert_eq!(r["ok"], false);
        assert!(r["error"].as_str().unwrap().contains("[0]"), "{r}");
    }

    #[test]
    fn decisions_are_read_in_both_forms_and_checked() {
        let f = frame();
        let d = read_decision(
            r#"{"operation": "deduplicate", "key": "event_id", "clock": "event_time_ms",
            "anchor": "last_accepted", "accept_when_elapsed_ms_at_least": 100, "scope": "per_key",
            "late_event": "unresolved"}"#,
            &f,
        )
        .unwrap();
        assert_eq!(d.boundary, Some(Boundary::AtLeast));
        assert_eq!(d.late, Late::Unresolved);
        assert!(d.open().is_empty());
        let d = read_decision(
            r#"{"operation": "deduplicate", "key": "event_id", "clock": "event_time_ms",
            "window_ms": 100, "boundary": "unresolved", "anchor": "last_seen", "scope": "global",
            "late_event": "drop"}"#,
            &f,
        )
        .unwrap();
        assert_eq!(d.open(), vec!["boundary"]);
        for bad in [
            r#"{"operation": "deduplicate", "key": "event_id", "clock": "event_time_ms", "window_ms": 50, "boundary": "at_least", "anchor": "last_seen", "scope": "global", "late_event": "drop"}"#,
            r#"{"operation": "deduplicate", "key": "id", "clock": "event_time_ms", "window_ms": 100, "boundary": "at_least", "anchor": "last_seen", "scope": "global", "late_event": "drop"}"#,
            r#"{"operation": "deduplicate", "key": "event_id", "clock": "event_time_ms", "window_ms": 100, "boundary": "at_least", "anchor": "last_seen", "scope": "global"}"#,
            r#"{"operation": "deduplicate", "key": "event_id", "clock": "event_time_ms", "window_ms": 100, "boundary": "at_least", "anchor": "first", "scope": "global", "late_event": "drop"}"#,
            r#"{"operation": "deduplicate", "key": "event_id", "clock": "event_time_ms", "window_ms": 100, "boundary": "at_least", "anchor": "last_seen", "scope": "global", "late_event": "drop", "extra": 1}"#,
        ] {
            assert!(read_decision(bad, &f).is_err(), "{bad}");
        }
    }

    /// Random sorted and unsorted streams with gaps around the window, through the generated
    /// program on the interpreter, against the model, for every complete policy.
    #[test]
    fn the_generated_program_does_what_the_model_says() {
        let f = frame();
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let gaps = [0, 1, 40, 60, 99, 100, 101, 150, 200];
        let mut streams: Vec<Vec<Json>> = Vec::new();
        for n in 0..60 {
            let mut t = 0i64;
            let mut s = Vec::new();
            for _ in 0..(next() % 9) {
                t += gaps[(next() % gaps.len() as u64) as usize];
                if n % 3 == 0 && next() % 5 == 0 {
                    t -= 70; // a late event
                }
                let key = ["A", "B", "C"][(next() % 3) as usize];
                s.push(event(&f, &json!(format!("{key}@{t}")), "").unwrap());
            }
            streams.push(s);
        }
        streams.push(vec![
            json!({"event_id": 7, "event_time_ms": 0}),
            json!({"event_id": "7", "event_time_ms": 10}),
        ]);
        streams.push(vec![
            json!({"event_id": "A", "event_time_ms": 0}),
            json!({"event_time_ms": 300}),
        ]);
        streams.push(vec![
            json!({"event_id": "A", "event_time_ms": 0}),
            json!({"event_id": "A", "event_time_ms": "5"}),
        ]);
        for late in [Late::RequireSorted, Late::Drop, Late::Unresolved] {
            for p in all_candidates()
                .into_iter()
                .filter(|p| p.late == Late::Drop)
            {
                let p = Policy { late, ..p };
                let code = program(&f, p);
                let func = code.split("\nprint(").next().unwrap().to_string();
                for s in &streams {
                    let doc = ahsare_lang::json_text(&Json::Array(s.clone())).unwrap();
                    let src =
                        format!("{func}\nprint(json_encode(dedup(json_decode_exact('{doc}'))))\n");
                    let run = ahsare_lang::run_source(&src);
                    match simulate(&f, p, s) {
                        Outcome::Kept(list) => {
                            assert!(run.error.is_none(), "{p:?} {doc}: {:?}", run.error);
                            assert_eq!(
                                run.stdout,
                                vec![ahsare_lang::json_text(&Json::Array(list)).unwrap()],
                                "{p:?} {doc}"
                            );
                        }
                        Outcome::Stopped { at, why } => {
                            let err = run.error.map(|e| e.to_string()).unwrap_or_default();
                            assert!(err.contains(&error_text(&f, at, why)), "{p:?} {doc}: {err}");
                        }
                    }
                }
            }
        }
    }
}
