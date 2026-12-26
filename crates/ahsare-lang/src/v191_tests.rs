//! Tests for docs/DESIGN_V191.md: an operator on objects inside machine code calls the
//! method itself, with what the instruction list gives.

use std::path::Path;

use crate::{source_for_path, AhsareInterpreter};

/// Run on a large stack: the recursion test goes to near the call limit of the test
/// profile (`limits.rs`), 64 frames, which recursion through `__py_o_add` reached at half
/// the depth.
fn py(src: &str) -> Vec<String> {
    let src = source_for_path(Path::new("t.py"), src.to_string());
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(512 << 20)
            .spawn_scoped(scope, || {
                crate::stack::declare_stack(512 << 20);
                match AhsareInterpreter::from_source(&src) {
                    Ok(i) => i.logs,
                    Err(e) => panic!("{e}\n{src}"),
                }
            })
            .expect("spawn interpreter thread")
            .join()
            .expect("interpreter thread")
    })
}

#[test]
fn recursion_through_an_operator_reaches_pythons_depth() {
    let out = py(r#"class V:
    def __init__(self, x):
        self.x = x
    def __add__(self, o):
        if self.x > 0:
            return V(self.x - 1) + o
        return V(o)
for n in (10, 40, 55):
    try:
        print(n, (V(n) + 7).x)
    except RecursionError as e:
        print(n, "RecursionError")
"#);
    let want = [
        r#"10 7"#,
        r#"40 7"#,
        r#"55 7"#,
    ];
    assert_eq!(out, want);
}

#[test]
fn operators_on_objects_in_hot_loops() {
    let out = py(r#"count = 0
class V:
    def __init__(self, x):
        self.x = x
    def __add__(self, o):
        global count
        count += 1
        return V(self.x + (o.x if isinstance(o, V) else o))
    def __mul__(self, k):
        if k == 0:
            raise ValueError("zero")
        return V(self.x * k)
    def __lt__(self, o):
        return self.x < o.x
def run(n):
    acc = V(0)
    bad = 0
    for i in range(n):
        acc = acc + V(i) * 2
        try:
            acc = acc + acc * (i % 3)
        except ValueError:
            bad += 1
        if acc < V(-1):
            bad += 100
    return acc.x, bad
print(run(2000), count)
"#);
    let want = [
        r#"(2978804746810291816544390379120451469841654667542066890551669891272701262668273916489496797521081595932220062894310647578800929995190838239091872568586668985370519167154647411504489163310415403600601730412367280009310370236186776488627948247881960863315333502363500459108236363728919128671438604828107818784385804802891903285885574174476038070397669974817680981194575369495226432270442756526729009744017487335132531615756687990509427103316048784570651332089900183333321618547052209082587398041597837477333376830014270856, 667) 3333"#,
    ];
    assert_eq!(out, want);
}
