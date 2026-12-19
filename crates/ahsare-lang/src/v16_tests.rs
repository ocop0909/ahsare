//! Tests for docs/DESIGN_V16.md: the pass that tells a host which tool calls a loop is about
//! to make. Each test runs a program twice, with and without a host that listens, and looks
//! at what the host heard; what the program prints and the calls it makes are the same both
//! times, whatever was announced.

use crate::{run_source, set_tool_host, set_tool_lookahead};
use std::cell::RefCell;
use std::rc::Rc;

type Heard = Vec<(String, Vec<String>)>;

/// Answers every call with a small record made from the call itself.
fn answer(name: &str, args: &str) -> String {
    match name {
        "shop.customers" => r#"[{"id": "C1", "city": "Izmir", "page": 3}, {"id": "C2", "city": "Bursa", "page": 4}, {"id": "C3", "city": "Izmir", "page": 5}]"#.to_string(),
        _ => format!(r#"{{"tool": "{name}", "args": {args}, "items": [1, 2]}}"#),
    }
}

/// Runs `src` and answers what it printed, its error, the calls it made and, when `listen`,
/// what was announced.
fn run(src: &str, listen: bool) -> (Vec<String>, Option<String>, Vec<String>, Heard) {
    let calls = Rc::new(RefCell::new(Vec::new()));
    let heard: Rc<RefCell<Heard>> = Rc::new(RefCell::new(Vec::new()));
    {
        let calls = calls.clone();
        set_tool_host(Some(Box::new(move |name, args| {
            calls.borrow_mut().push(format!("{name} {args}"));
            Ok(answer(name, args))
        })));
    }
    if listen {
        let heard = heard.clone();
        set_tool_lookahead(Some(Box::new(move |name, list, after| {
            let name = match after {
                Some((first, firsts)) => format!("{name} after {first} {}", firsts.join(" ")),
                None => name.to_string(),
            };
            heard.borrow_mut().push((name, list));
        })));
    }
    let run = run_source(src);
    set_tool_host(None);
    set_tool_lookahead(None);
    let made = calls.borrow().clone();
    let announced = heard.borrow().clone();
    (
        run.stdout,
        run.error.map(|e| e.to_string()),
        made,
        announced,
    )
}

/// What was announced for `src`, after checking that listening changes nothing else.
fn announced(src: &str) -> Heard {
    let (out, err, calls, heard) = run(src, true);
    let (out0, err0, calls0, none) = run(src, false);
    assert_eq!((&out, &err, &calls), (&out0, &err0, &calls0), "{src}");
    assert!(none.is_empty());
    heard
}

fn one(src: &str) -> (String, Vec<String>) {
    let mut heard = announced(src);
    assert_eq!(heard.len(), 1, "{heard:?}");
    heard.remove(0)
}

const HEAD: &str = "cs = tool(\"shop.customers\", {})\n";

#[test]
fn a_plain_loop_announces_its_calls_in_order() {
    let (name, calls) = one(&format!(
        "{HEAD}for c in cs:\n    o = tool(\"shop.orders\", {{\"customer\": c[\"id\"], \"status\": \"paid\"}})\n    print(o[\"args\"][\"customer\"])\n"
    ));
    assert_eq!(name, "shop.orders");
    assert_eq!(
        calls,
        [
            r#"{"customer":"C1","status":"paid"}"#,
            r#"{"customer":"C2","status":"paid"}"#,
            r#"{"customer":"C3","status":"paid"}"#
        ]
    );
}

#[test]
fn names_set_on_the_way_and_names_set_before_the_loop_are_followed() {
    let (_, calls) = one(&format!(
        "{HEAD}cfg = {{\"st\": [\"open\", \"paid\"]}}\nfor c in cs:\n    cid = c[\"id\"]\n    key = \"k-{{cid}}-{{c[\"page\"] + 1}}\"\n    o = tool(\"shop.orders\", {{\"customer\": cid, \"key\": key, \"status\": cfg[\"st\"][1], \"deep\": [c[\"page\"] - 1, true]}}) else ()\n"
    ));
    assert_eq!(
        calls[0],
        r#"{"customer":"C1","deep":[2,true],"key":"k-C1-4","status":"paid"}"#
    );
    assert_eq!(calls.len(), 3);
}

#[test]
fn a_condition_keeps_the_elements_the_loop_reaches() {
    // `if`, `else`, `continue` and a comprehension's own condition.
    let (_, calls) = one(&format!(
        "{HEAD}for c in cs:\n    if c[\"city\"] == \"Izmir\" and c[\"id\"] != \"C3\":\n        tool(\"shop.orders\", {{\"customer\": c[\"id\"]}})\n"
    ));
    assert_eq!(calls, [r#"{"customer":"C1"}"#]);
    let (_, calls) = one(&format!(
        "{HEAD}for c in cs:\n    if c[\"city\"] == \"Izmir\":\n        print(c[\"id\"])\n    else:\n        tool(\"shop.orders\", {{\"customer\": c[\"id\"]}})\n"
    ));
    assert_eq!(calls, [r#"{"customer":"C2"}"#]);
    let (_, calls) = one(&format!(
        "{HEAD}skip = [\"C1\"]\nfor c in cs:\n    if c[\"id\"] in skip:\n        continue\n    tool(\"shop.orders\", {{\"customer\": c[\"id\"]}})\n"
    ));
    assert_eq!(calls, [r#"{"customer":"C2"}"#, r#"{"customer":"C3"}"#]);
    let (_, calls) = one(&format!(
        "{HEAD}n = [tool(\"shop.orders\", {{\"customer\": c[\"id\"]}})[\"items\"].len for c in cs if c[\"page\"] > 3]\nprint(n)\n"
    ));
    assert_eq!(calls, [r#"{"customer":"C2"}"#, r#"{"customer":"C3"}"#]);
}

#[test]
fn a_condition_the_pass_cannot_ask_ahead_only_widens_the_guess() {
    // `seen` changes inside the loop, and `far()` is the program's own function.
    let (_, calls) = one(&format!(
        "fn far(c):\n    return c[\"city\"] == \"Bursa\"\n\n{HEAD}seen = {{}}\nfor c in cs:\n    if not seen.contains(c[\"city\"]) and far(c):\n        seen[c[\"city\"]] = tool(\"shop.city\", {{\"name\": c[\"city\"]}})\n"
    ));
    assert_eq!(
        calls,
        [
            r#"{"name":"Izmir"}"#,
            r#"{"name":"Bursa"}"#,
            r#"{"name":"Izmir"}"#
        ]
    );
}

#[test]
fn a_condition_that_fails_leaves_the_loop_without_a_guess_and_the_program_alone() {
    // `cfg["zz"]` does not exist; the loop never asks it for `C1`, the only element.
    let src = "cfg = {\"a\": 1}\ncs = [{\"id\": \"C1\"}]\nfor c in cs:\n    if c[\"id\"] != \"C1\" and cfg[\"zz\"] == 1:\n        tool(\"shop.orders\", {\"customer\": c[\"id\"]})\nprint(\"done\")\n";
    assert!(announced(src).is_empty());
    let (out, err, _, _) = run(src, true);
    assert_eq!((out, err), (vec!["done".to_string()], None));
}

#[test]
fn the_programs_own_functions_are_followed() {
    let heard = announced(&format!(
        "fn orders_of(id, st) uses Tools:\n    page = 1\n    out = []\n    while page != ():\n        r = tool(\"shop.orders\", {{\"customer\": id, \"status\": st, \"page\": page}})\n        out.push(r)\n        page = ()\n    return out\n\nfn first(c) uses Tools:\n    if c[\"city\"] == \"Bursa\":\n        return []\n    return orders_of(c[\"id\"], \"paid\")\n\n{HEAD}for c in cs:\n    print(first(c).len)\n"
    ));
    // The first page of each customer the function asks for: `page` is 1 on the way in.
    assert_eq!(
        heard,
        [(
            "shop.orders".to_string(),
            vec![
                r#"{"customer":"C1","page":1,"status":"paid"}"#.to_string(),
                r#"{"customer":"C3","page":1,"status":"paid"}"#.to_string()
            ]
        )]
    );
}

#[test]
fn ranges_maps_and_nested_loops() {
    let (_, calls) = one(
        "n = 3\nfor i in 1..n + 1:\n    pass\nfor i in 1..n:\n    tool(\"shop.orders\", {\"customer\": \"C{i}\", \"page\": i + 1})\n",
    );
    assert_eq!(
        calls,
        [
            r#"{"customer":"C1","page":2}"#,
            r#"{"customer":"C2","page":3}"#
        ]
    );
    let (_, calls) = one(
        "m = {\"a\": [1, 2], \"b\": [3]}\nfor k, v in m:\n    tool(\"shop.orders\", {\"customer\": k, \"n\": v[0]})\n",
    );
    assert_eq!(
        calls,
        [r#"{"customer":"a","n":1}"#, r#"{"customer":"b","n":3}"#]
    );
    // The loop inside announces each time it starts, with the outer element as a fixed name.
    let heard = announced(
        "m = {\"a\": [1, 2], \"b\": [3]}\nfor k, v in m:\n    for x in v:\n        tool(\"shop.orders\", {\"customer\": k, \"n\": x})\n",
    );
    assert_eq!(heard.len(), 2);
    assert_eq!(
        heard[0].1,
        [r#"{"customer":"a","n":1}"#, r#"{"customer":"a","n":2}"#]
    );
    assert_eq!(heard[1].1, [r#"{"customer":"b","n":3}"#]);
}

#[test]
fn what_the_pass_cannot_tell_is_not_announced() {
    for body in [
        // The same call for every element.
        "    tool(\"shop.orders\", {\"customer\": \"C1\"})\n",
        // The arguments come from an answer.
        "    a = tool(\"shop.customers\", {})\n    tool(\"shop.orders\", {\"customer\": a[0][\"id\"]})\n",
        // A name that changes from pass to pass.
        "    last += 1\n    tool(\"shop.orders\", {\"n\": last})\n",
        // A tool name that is not written out.
        "    tool(\"shop.\" + c[\"id\"], {\"customer\": c[\"id\"]})\n",
        // Arguments that are not a written-out map.
        "    tool(\"shop.orders\", c)\n",
    ] {
        let src = format!("{HEAD}last = 0\nfor c in cs:\n{body}");
        let heard = announced(&src);
        assert!(heard.is_empty(), "{src}: {heard:?}");
    }
    // A program with its own `tool` is left alone.
    let heard = announced(
        "fn tool(a, b):\n    return 1\n\nfor c in [{\"id\": 1}]:\n    tool(\"x\", {\"n\": c[\"id\"]})\n",
    );
    assert!(heard.is_empty());
}

#[test]
fn an_element_whose_arguments_cannot_be_built_is_left_out() {
    // The second element has no `id`; the loop itself fails there, as it does without a host.
    let src = "cs = [{\"id\": \"C1\"}, {\"name\": \"x\"}, {\"id\": \"C3\"}]\nfor c in cs:\n    tool(\"shop.orders\", {\"customer\": c[\"id\"]})\n";
    let (_, calls) = one(src);
    assert_eq!(calls, [r#"{"customer":"C1"}"#, r#"{"customer":"C3"}"#]);
    let (_, err, made, _) = run(src, true);
    assert!(
        err.unwrap().contains("Key `id` not found"),
        "the loop fails"
    );
    assert_eq!(made.len(), 1);
}

#[test]
fn a_long_loop_announces_only_its_start() {
    let (_, calls) = one(
        "n = 0\nfor i in 0..1000000:\n    if i % 2 == 0:\n        tool(\"shop.orders\", {\"n\": i})\n    n += 1\n    if n > 2:\n        break\n",
    );
    assert_eq!(calls.len(), 2048, "half of the first 4096 elements");
    let (_, calls) =
        one("for i in 5..9223372036854775807:\n    tool(\"shop.orders\", {\"n\": i})\n    break\n");
    assert_eq!(calls.len(), 4096);
}

#[test]
fn an_error_on_the_loops_line_shows_the_same_names() {
    let src = "cfg = {\"st\": \"paid\"}\nm = {\"a\": 1}\nfor c in m[\"cs\"]:\n    tool(\"shop.orders\", {\"customer\": c[\"id\"], \"status\": cfg[\"st\"]})\n";
    let report = |listen: bool| {
        if listen {
            set_tool_lookahead(Some(Box::new(|_, _, _| {})));
        }
        let run = run_source(src);
        set_tool_lookahead(None);
        let names: Vec<String> = run
            .fault
            .map(|f| {
                f.frames
                    .iter()
                    .flat_map(|frame| frame.here.iter().map(|v| v.name.clone()))
                    .collect()
            })
            .unwrap_or_default();
        (run.error.map(|e| e.to_string()), run.error_line, names)
    };
    assert_eq!(report(true), report(false));
    assert_eq!(report(true).1, Some(3));
}

#[test]
fn a_call_that_follows_from_an_answer_is_announced_with_the_call_it_follows() {
    // The ticket's answer names the customer the next call asks for.
    let heard = announced(&format!(
        "{HEAD}for c in cs:\n    t = tool(\"shop.ticket\", {{\"id\": c[\"id\"]}}) else ()\n    who = t[\"args\"][\"id\"]\n    cu = tool(\"shop.customer\", {{\"id\": who, \"city\": c[\"city\"], \"deep\": [t[\"items\"][0]]}})\n"
    ));
    assert_eq!(heard.len(), 2, "{heard:?}");
    assert_eq!(heard[0].0, "shop.ticket");
    assert_eq!(
        heard[1].0,
        r#"shop.customer after shop.ticket {"id":"C1"} {"id":"C2"} {"id":"C3"}"#
    );
    assert_eq!(
        heard[1].1[1],
        r#"{"city":"Bursa","deep":[{"$answer":["items",0]}],"id":{"$answer":["args","id"]}}"#
    );

    // Keys taken where the answer is named, and a condition both calls stand under.
    let heard = announced(&format!(
        "{HEAD}for c in cs:\n    if c[\"city\"] == \"Izmir\":\n        who = tool(\"shop.ticket\", {{\"id\": c[\"id\"]}})[\"args\"]\n        tool(\"shop.customer\", {{\"id\": who[\"id\"]}})\n"
    ));
    assert_eq!(heard.len(), 2, "{heard:?}");
    assert_eq!(
        heard[1],
        (
            r#"shop.customer after shop.ticket {"id":"C1"} {"id":"C3"}"#.to_string(),
            vec![r#"{"id":{"$answer":["args","id"]}}"#.to_string(); 2]
        )
    );
}

#[test]
fn a_call_the_loop_may_not_reach_after_the_first_is_not_announced() {
    for rest in [
        // Under a condition of its own.
        "    if t[\"items\"].len > 5:\n        tool(\"shop.customer\", {\"id\": t[\"args\"][\"id\"]})\n",
        // After a line that may leave the pass.
        "    if t[\"items\"].len > 5:\n        continue\n    tool(\"shop.customer\", {\"id\": t[\"args\"][\"id\"]})\n",
        // Part of a text, which the host cannot put together.
        "    tool(\"shop.customer\", {\"id\": \"x-{t[\"args\"][\"id\"]}\"})\n",
        // An answer of an answer.
        "    u = tool(\"shop.customer\", {\"id\": t[\"args\"][\"id\"]})\n    tool(\"shop.city\", {\"name\": u[\"tool\"]})\n",
    ] {
        let src = format!("{HEAD}for c in cs:\n    t = tool(\"shop.ticket\", {{\"id\": c[\"id\"]}})\n{rest}");
        let heard = announced(&src);
        let after: Vec<&String> = heard
            .iter()
            .map(|h| &h.0)
            .filter(|name| name.contains(" after ") && !name.starts_with("shop.customer after"))
            .collect();
        assert!(after.is_empty(), "{src}: {heard:?}");
        let direct = heard.iter().filter(|h| h.0.contains(" after ")).count();
        // Only the last body has a call that follows directly (`shop.customer`).
        assert_eq!(direct, usize::from(rest.contains("u = tool")), "{src}: {heard:?}");
    }
}
