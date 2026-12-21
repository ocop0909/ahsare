//! Tests for docs/DESIGN_V61.md: `heapq.heappush` and `heapq.heappop` of a `.py` file run as
//! list methods that change the list in place.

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
fn a_heap_of_numbers_and_of_tuples() {
    let src = "import heapq\nh = []\nfor v in [5, 1, 4, 1, 3]:\n    heapq.heappush(h, v)\nprint([heapq.heappop(h) for _ in range(5)])\nq = []\nfor p in [(2, 'b'), (1, 'z'), (2, 'a'), (1, 'y')]:\n    heapq.heappush(q, p)\nwhile q:\n    d, name = heapq.heappop(q)\n    print(d, name)\n";
    assert_eq!(
        out(&python(src)),
        ["[1, 1, 3, 4, 5]", "1 y", "1 z", "2 a", "2 b"]
    );
}

#[test]
fn an_empty_heap_and_heapify() {
    let src = "import heapq\nh = [9, 2, 7]\nheapq.heapify(h)\nprint(heapq.heappop(h), len(h))\ntry:\n    heapq.heappop([])\nexcept IndexError:\n    print('empty')\n";
    assert_eq!(out(&python(src)), ["2 2", "empty"]);
}
