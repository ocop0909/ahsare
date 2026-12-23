//! What stopped an agent that was told nothing about Ahsare but "run your Python with it"
//! (docs/DESIGN_V97.md).

fn python(src: &str) -> Vec<String> {
    let run = crate::run_source(&format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE));
    assert!(run.error.is_none(), "{src}\n{:?}", run.error);
    run.stdout
}

/// The answers beside the program are CPython's.
#[test]
fn a_defaultdict_keeps_its_default_wherever_it_goes() {
    let wanted: Vec<&str> = include_str!("default_maps.out").lines().collect();
    let got = python(include_str!("default_maps.py")).join("\n");
    let got: Vec<&str> = got.lines().collect();
    for (k, line) in wanted.iter().enumerate() {
        assert_eq!(got.get(k), Some(line), "line {}", k + 1);
    }
    assert_eq!(got.len(), wanted.len());
}

#[test]
fn a_key_is_put_in_only_when_it_is_read() {
    let src = "from collections import defaultdict\ng = defaultdict(list)\nif 'a' in g and g['a']:\n    print('no')\nx = g['b'] if 'b' in g else 0\nprint(len(g), x)\nif g['c'] or g['d']:\n    print('no')\nprint(sorted(g))\n";
    assert_eq!(python(src), ["0 0", "['c', 'd']"]);
}

#[test]
fn an_error_in_a_python_program_speaks_of_python() {
    let shown = |src: &str| {
        let src = format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE);
        let run = crate::run_source(&src);
        run.error.expect("an error")
    };
    let import = format!("{:?}", shown("import nowhere\nprint(1)\n"));
    assert!(import.contains("Ahsare has no module `nowhere`"), "{import}");
    let missing = format!("{:?}", shown("import os\nprint(os.setxattr('a'))\n"));
    assert!(
        missing.contains("`os.setxattr` is not in Ahsare's library; `os` has: "),
        "{missing}"
    );
}
