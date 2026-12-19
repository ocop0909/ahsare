//! Tests for docs/DESIGN_V13.md: the `tool` built-in and its host, the file switch, what a
//! host can read of a program's calls before it runs, and the two changes that came from
//! watching models write tool scripts (two names over a map in a comprehension; `model`,
//! `view`, `route` and `page` as ordinary names).

use crate::{run_source, set_file_access, set_tool_host, tool_call_sites, ArgKind, ToolError};
use std::cell::RefCell;
use std::rc::Rc;

/// Runs `src` with a host that records every call and answers with `answer`.
fn with_host(
    src: &str,
    answer: impl Fn(&str, &str) -> Result<String, ToolError> + 'static,
) -> (Vec<String>, Option<String>, Vec<(String, String)>) {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    set_tool_host(Some(Box::new(move |name, args| {
        log.borrow_mut().push((name.to_string(), args.to_string()));
        answer(name, args)
    })));
    let run = run_source(src);
    set_tool_host(None);
    let calls = seen.borrow().clone();
    (run.stdout, run.error.map(|e| e.to_string()), calls)
}

fn soft(message: &str) -> ToolError {
    ToolError {
        message: message.into(),
        fatal: false,
    }
}

#[test]
fn a_call_sends_json_and_gets_values_back() {
    let (out, err, calls) = with_host(
        "r = tool(\"shop.list\", {\"city\": \"Izmir\", \"n\": 2, \"deep\": [1, {\"a\": true}]})\n\
         print(r[\"items\"].len, r[\"items\"][1][\"name\"], r[\"next\"] == (), r[\"total\"] + 0.5)\n\
         print(tool(\"shop.ping\"))\n",
        |name, _| {
            Ok(match name {
                "shop.list" => {
                    r#"{"items": [{"name": "a"}, {"name": "b"}], "next": null, "total": 2}"#.into()
                }
                _ => "\"pong\"".into(),
            })
        },
    );
    assert_eq!(err, None);
    assert_eq!(out, ["2 b true 2.5", "pong"]);
    assert_eq!(
        calls,
        [
            (
                "shop.list".to_string(),
                r#"{"city":"Izmir","deep":[1,{"a":true}],"n":2}"#.to_string()
            ),
            ("shop.ping".to_string(), "{}".to_string()),
        ]
    );
}

#[test]
fn a_failed_call_can_be_handled_and_a_stopped_run_cannot() {
    let src = "a = tool(\"x.missing\", {}) else \"fallback\"\n\
               print(a)\n\
               try:\n    tool(\"x.missing\", {})\nexcept e:\n    print(e)\n";
    let (out, err, _) = with_host(src, |_, _| Err(soft("no such record")));
    assert_eq!(err, None);
    assert_eq!(out, ["fallback", "Tool `x.missing` failed: no such record"]);

    let stop = |_: &str, _: &str| {
        Err(ToolError {
            message: "the run made 3 tool calls, which is its limit".into(),
            fatal: true,
        })
    };
    let (out, err, _) = with_host(src, stop);
    assert!(out.is_empty());
    let err = err.expect("the run stops");
    assert!(
        err.contains("Tool run stopped: the run made 3 tool calls"),
        "{err}"
    );
    let (out, err, calls) = with_host(
        "for i in 0..5:\n    try:\n        tool(\"x.y\", {})\n    except e:\n        print(\"went on\")\n",
        stop,
    );
    assert!(out.is_empty(), "a `try` does not take it either");
    assert!(err.is_some());
    assert_eq!(calls.len(), 1);
}

#[test]
fn without_a_host_a_call_stops_the_run() {
    set_tool_host(None);
    let run = run_source("x = tool(\"a.b\", {}) else 1\nprint(x)\n");
    let err = run.error.expect("no host").to_string();
    assert!(
        err.contains("Tool run stopped: no tools are connected"),
        "{err}"
    );
    assert!(run.stdout.is_empty());
}

#[test]
fn the_arguments_are_a_map_and_never_a_secret() {
    let (_, err, calls) = with_host("tool(\"a.b\", [1, 2])\n", |_, _| Ok("1".into()));
    let err = err.expect("a list is not a map");
    assert!(err.contains("takes the tool's arguments as a map"), "{err}");
    assert!(calls.is_empty());

    let (_, err, calls) = with_host(
        "key = secret(\"k\")\ntool(\"a.b\", {\"key\": key})\n",
        |_, _| Ok("1".into()),
    );
    assert!(err.expect("a secret does not leave").contains("secret"));
    assert!(calls.is_empty());

    let (_, err, _) = with_host("tool(\"a.b\", {}, 3)\n", |_, _| Ok("1".into()));
    assert!(err.expect("three arguments").contains("expects"));
}

#[test]
fn a_function_that_calls_a_tool_says_so() {
    let (_, err, calls) = with_host(
        "fn load(id):\n    return tool(\"a.get\", {\"id\": id})\nprint(load(1))\n",
        |_, _| Ok("1".into()),
    );
    let err = err.expect("the function does not declare the capability");
    assert!(err.contains("load") && err.contains("TOOLS"), "{err}");
    assert!(calls.is_empty());

    for word in ["Tools", "TOOLS", "ARAÇLAR"] {
        let src = format!(
            "fn load(id) uses {word}:\n    return tool(\"a.get\", {{\"id\": id}})\n\
             fn twice(id) uses {word}:\n    return load(id) + load(id)\nprint(twice(4))\n"
        );
        let (out, err, calls) = with_host(&src, |_, _| Ok("21".into()));
        assert_eq!(err, None, "{word}");
        assert_eq!(out, ["42"]);
        assert_eq!(calls.len(), 2);
    }
}

#[test]
fn a_program_keeps_its_own_function_named_tool() {
    let (out, err, calls) = with_host(
        "fn tool(a, b):\n    return a + b\nprint(tool(1, 2))\n",
        |_, _| Ok("0".into()),
    );
    assert_eq!(err, None);
    assert_eq!(out, ["3"]);
    assert!(calls.is_empty());
    assert_eq!(
        tool_call_sites("fn tool(a, b):\n    return a + b\nprint(tool(1, 2))\n").unwrap(),
        []
    );
}

#[test]
fn a_bare_call_line_prints_nothing() {
    let (out, err, _) = with_host(
        "tool(\"a.note\", {\"text\": \"x\"})\nprint(tool(\"a.note\", {\"text\": \"y\"}))\n",
        |_, _| Ok("7".into()),
    );
    assert_eq!(err, None);
    assert_eq!(out, ["7"]);
}

#[test]
fn the_file_switch_closes_the_file_built_ins() {
    set_file_access(false);
    let run = run_source("print(file_read(\"Cargo.toml\"))\n");
    // A `try` takes a failed file call as it always did; the file stays closed.
    let tried = run_source(
        "try:\n    print(file_read(\"Cargo.toml\"))\nexcept e:\n    print(\"caught\")\n",
    );
    let write = run_source("file_write(\"ahsare_v13_never_written.txt\", \"x\")\n");
    set_file_access(true);
    let err = run.error.expect("no file access").to_string();
    assert!(
        err.contains("file_read failed for `Cargo.toml`: this run has no file access"),
        "{err}"
    );
    assert!(run.stdout.is_empty());
    assert_eq!(tried.stdout, ["caught"]);
    assert!(write.error.is_some());
    assert!(!std::path::Path::new("ahsare_v13_never_written.txt").exists());
}

#[test]
fn the_calls_of_a_program_can_be_read_without_running_it() {
    let sites = tool_call_sites(
        "ids = [1, 2]\n\
         a = tool(\"crm.find\", {\"city\": \"Izmir\", \"limit\": 5, \"deep\": {\"x\": 1.5}, \"tags\": ids, \"on\": true, \"l\": [1]})\n\
         fn close(id) uses Tools:\n    return tool(\"crm.close\", {\"id\": id, \"note\": \"n {id}\"})\n\
         name = \"crm.\" + \"x\"\n\
         b = tool(name, {\"k\": 1})\n\
         c = tool(\"crm.ping\")\n\
         d = [tool(\"crm.get\", m) for m in [{}]]\n",
    )
    .unwrap();
    let names: Vec<Option<&str>> = sites.iter().map(|s| s.name.as_deref()).collect();
    assert_eq!(
        names,
        [
            Some("crm.find"),
            Some("crm.close"),
            None,
            Some("crm.ping"),
            Some("crm.get")
        ]
    );
    assert_eq!(sites[0].line, 2);
    assert_eq!(
        sites[0].args.as_deref().unwrap(),
        [
            ("city".to_string(), ArgKind::Str),
            ("limit".to_string(), ArgKind::Int),
            ("deep".to_string(), ArgKind::Map),
            ("tags".to_string(), ArgKind::Other),
            ("on".to_string(), ArgKind::Bool),
            ("l".to_string(), ArgKind::List),
        ]
    );
    assert_eq!(
        sites[1].args.as_deref().unwrap(),
        [
            ("id".to_string(), ArgKind::Other),
            ("note".to_string(), ArgKind::Str)
        ]
    );
    assert_eq!(sites[3].args.as_deref(), Some(&[][..]));
    assert_eq!(sites[4].args, None);
    assert!(tool_call_sites("x = = 1\n").is_err());
}

fn printed(src: &str) -> Vec<String> {
    let run = run_source(src);
    assert!(run.error.is_none(), "{:?}\n{src}", run.error);
    run.stdout
}

#[test]
fn a_comprehension_takes_two_names_over_a_map() {
    assert_eq!(
        printed(
            "m = {\"b\": 2, \"a\": 5, \"c\": 1}\n\
             print([\"{k}={v}\" for k, v in m if v > 1])\n\
             print([a + b for a, b in [[1, 2], [3, 4]]])\n\
             print([k for k in m])\n"
        ),
        ["[\"a=5\", \"b=2\"]", "[3, 7]", "[\"a\", \"b\", \"c\"]"]
    );
}

#[test]
fn declaration_words_are_names_everywhere_else() {
    for word in [
        "page", "view", "route", "model", "sayfa", "ekran", "rota", "yapı",
    ] {
        let src = format!(
            "{word} = 1\n{word} += 1\nfn next({word}):\n    return {word} + 1\n\
             m = {{\"{word}\": next({word})}}\nwhile {word} < 4:\n    {word} += 1\n\
             print({word}, m[\"{word}\"], [{word} for x in 0..2])\n"
        );
        assert_eq!(printed(&src), ["4 3 [4, 4]"], "{word}");
    }
    // The declarations themselves are as before, also beside a name of the same word.
    assert_eq!(
        printed("model Point(x, y)\nmodel = Point(3, 4)\nprint(model.x + model.y)\n"),
        ["7"]
    );
    assert_eq!(
        printed("yapı Nokta(x, y)\nyapı = Nokta(3, 4)\nprint(yapı.x)\n"),
        ["3"]
    );
    let run = run_source(
        "view V():\n    VStack:\n        Title(\"t\")\nview = 2\npage = view + 1\nprint(view, page)\n",
    );
    assert!(run.error.is_none(), "{:?}", run.error);
    assert_eq!(run.stdout, ["2 3"]);
    let run = run_source("route GET \"/hi\":\n    return \"hi\"\nroute = \"r\"\nprint(route)\n");
    assert!(run.error.is_none(), "{:?}", run.error);
    assert_eq!(run.stdout, ["r"]);
}
