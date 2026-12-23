//! Tests for docs/DESIGN_V65.md: `heapq.heappush(h, v)` and `heapq.heappop(h)` on a name are
//! the list methods themselves, and a heap compares numbers and texts without copies.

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
fn a_heap_in_a_function_and_in_a_map() {
    let src = "import heapq\ndef add_all(h, xs):\n    for x in xs:\n        heapq.heappush(h, x)\n    return len(h)\nh = []\nprint(add_all(h, [5, 3, 8, 1]), h[0])\nhs = {'a': []}\nheapq.heappush(hs['a'], 4)\nheapq.heappush(hs['a'], 2)\nprint(heapq.heappop(hs['a']), hs['a'])\n";
    assert_eq!(out(&python(src)), ["4 1", "2 [4]"]);
}

#[test]
fn pairs_of_numbers_and_texts_come_out_in_order() {
    let src = "import heapq\nh = []\nfor p in [(3, 'c'), (1, 'z'), (1, 'a'), (2.5, 'q'), (2, 'b')]:\n    heapq.heappush(h, p)\nwhile h:\n    d, name = heapq.heappop(h)\n    print(d, name)\nw = []\nfor t in ['pear', 'apple', 'fig']:\n    heapq.heappush(w, t)\nprint(heapq.heappop(w), heapq.heappop(w))\n";
    assert_eq!(
        out(&python(src)),
        ["1 a", "1 z", "2 b", "2.5 q", "3 c", "apple fig"]
    );
}

#[test]
fn pairs_whose_first_numbers_tie_are_ordered_by_the_second() {
    // The comparison reads two whole numbers or two Floats where they lie; on a tie it goes
    // on to the next item, and anything else takes the general comparison.
    let src = "import heapq\nh = []\nfor p in [(2, 9), (2, 1), (1.5, 7), (1.5, 2), (-0.0, 3), (0.0, 1), (2, 1, 'b'), (2, 1, 'a'), (3,), (2, 0.5)]:\n    heapq.heappush(h, p)\nout = []\nwhile h:\n    out.append(heapq.heappop(h))\nprint(out)\n";
    assert_eq!(
        out(&python(src)),
        ["[(0.0, 1), (-0.0, 3), (1.5, 2), (1.5, 7), (2, 0.5), (2, 1), (2, 1, 'a'), (2, 1, 'b'), (2, 9), (3,)]"]
    );
}
