//! Tests for docs/DESIGN_V62.md: in a `.py` file a loop's name is the function's (or the
//! script's) one name, so after the loop it holds the last element, as in Python.

use super::*;

fn out(src: &str) -> Vec<String> {
    match AhsareInterpreter::from_source_keeping_output(src) {
        Ok(interp) => interp.logs().to_vec(),
        Err((e, logs)) => panic!("program failed: {e}\nafter output {logs:?}\n{src}"),
    }
}

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

#[test]
fn a_name_set_before_the_loop_holds_the_last_element() {
    let src = "i = 5\nfor i in range(3):\n    pass\nprint(i)\nx = 'a'\nfor x in ['p', 'q']:\n    print(x)\nprint(x)\n";
    assert_eq!(out(&python(src)), ["2", "p", "q", "q"]);
}

#[test]
fn two_loops_over_one_name_and_a_loop_inside_a_loop() {
    let src = "for i in range(2):\n    pass\nfor i in range(10, 13):\n    pass\nprint(i)\nfor j in range(3):\n    for j in range(7, 9):\n        pass\n    print(j)\nprint(j)\n";
    assert_eq!(out(&python(src)), ["12", "8", "8", "8", "8"]);
}

#[test]
fn a_loop_over_a_parameter_and_a_name_read_after_the_loop() {
    let src = "def f(i, n):\n    for j in range(n):\n        i += j\n    for i in range(2):\n        pass\n    return [i, j]\nprint(f(3, 2))\ndef g(xs):\n    for x in xs:\n        if x > 2:\n            break\n    return x\nprint(g([1, 3, 5]))\n";
    assert_eq!(out(&python(src)), ["[1, 1]", "3"]);
}

#[test]
fn a_function_name_that_the_script_also_has_is_the_functions_own() {
    // The script's `j` is 0; the function sets its own `j` in the loop and returns it.
    let src = "j = 0\ndef f(n):\n    for k in range(n):\n        j = k\n    return j\nprint(f(3), j)\ndef g(n):\n    for j in range(n):\n        pass\n    return j\nprint(g(4), j)\n";
    assert_eq!(out(&python(src)), ["2 0", "3 0"]);
}

#[test]
fn a_global_line_still_sets_the_scripts_name() {
    let src = "total = 0\ndef add(n):\n    global total\n    for k in range(n):\n        total = total + k\nadd(4)\nprint(total)\n";
    assert_eq!(out(&python(src)), ["6"]);
}

#[test]
fn an_ahsare_program_keeps_its_own_loop_names() {
    // Without Python's rules a loop's name belongs to the loop.
    let src = "i = 5\nfor i in 0..3:\n    print(i)\nprint(i)\n";
    assert_eq!(out(src), ["0", "1", "2", "5"]);
}
