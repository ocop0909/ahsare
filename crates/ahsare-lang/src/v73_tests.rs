//! `ahsare why` (docs/DESIGN_V73.md).

use crate::{run_and_ask, run_source, source_for_path};
use std::path::Path;

fn deep<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(512 << 20)
            .spawn_scoped(scope, || {
                crate::stack::declare_stack(512 << 20);
                f()
            })
            .expect("a thread")
            .join()
            .expect("the thread ends")
    })
}

fn why(src: &str, of: Option<&str>) -> String {
    let src = source_for_path(Path::new("t.py"), src.to_string());
    deep(|| run_and_ask(&src, of, false).1.expect("an answer"))
}

const SHOP: &str = "def price(row):\n    p = row['price']\n    if row['sale']:\n        p = p / 2\n    return p\nrows = [{'price': 100, 'sale': False}, {'price': 10, 'sale': True}, {'price': 7, 'sale': False}]\nskipped = 0\ntotal = 0\nfor row in rows:\n    if row['price'] == 7:\n        skipped += 1\n        continue\n    total += price(row)\nprint('skipped', skipped)\nprint('total', total)\n";

#[test]
fn a_line_is_traced_to_what_made_it() {
    assert_eq!(
        why(SHOP, None),
        "total 105.0
 line 15: print('total', total)
  line 13: total += price(row)   -> total = 105.0   (2 times: 100, 105.0)
   because of line 10: if row['price'] == 7:   (2 of 3 times)
   line 5: return p   -> gives 5.0   (2 times: 100, 5.0)
    line 4: p = p / 2   -> p = 5.0
     because of line 3: if row['sale']:   (1 of 2 times)
     line 1: given to `price`   -> row = {'price': 10, 'sale': True}   (the last of 2)
    line 2: p = row['price']   -> p = 10   (2 times: 100, 10)
   line 9: for row in rows:   -> row = {'price': 10, 'sale': True}   (the last of 2)
    line 6: rows = [{'price': 100, 'sale': False}, {'price': 10, 'sale': True}, {'price': 7, 'sale': …   -> rows = [{'price': 100, 'sale': False}, {'price': 10, '…
   line 8: total = 0   -> total = 0
"
    );
    let skipped = why(SHOP, Some("skipped"));
    assert!(
        skipped.contains("line 11: skipped += 1   -> skipped = 1\n"),
        "{skipped}"
    );
    assert!(!skipped.contains("total +="), "{skipped}");
}

#[test]
fn an_object_changed_under_another_name() {
    let a = why(
        "a = []\nb = a\ndef put(xs, v):\n    xs.append(v)\nput(a, 5)\nprint(b)\n",
        None,
    );
    assert!(a.contains("line 4: xs.append(v)   -> xs = [5]"), "{a}");
}

#[test]
fn an_error_is_traced_too() {
    let a = why(
        "rows = [{'a': 1}, {'b': 2}]\nfor r in rows:\n    x = r['a']\n    print(x)\n",
        None,
    );
    assert!(
        a.starts_with(" line 3: x = r['a']\n  line 2: for r in rows:   -> r = {'b': 2}"),
        "{a}"
    );
}

/// The notes change nothing the program does: every program of the habits collection prints
/// what it prints without them.
#[test]
fn a_noted_program_prints_the_same() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bench/habits/programs");
    let mut seen = 0;
    for e in std::fs::read_dir(&dir).expect("the collection").flatten() {
        let path = e.path();
        if path.extension().is_none_or(|x| x != "py") {
            continue;
        }
        let src = source_for_path(&path, std::fs::read_to_string(&path).unwrap());
        // The clock and chance differ from run to run; and no program writes into the
        // repository, which would make a build of it a changed one.
        if ["time", "random", "input(", "open("]
            .iter()
            .any(|w| src.contains(w))
        {
            continue;
        }
        let (plain, noted) = deep(|| (run_source(&src), run_and_ask(&src, None, false).0));
        assert_eq!(noted.stdout, plain.stdout, "{}", path.display());
        assert_eq!(
            noted.error.is_some(),
            plain.error.is_some(),
            "{}",
            path.display()
        );
        seen += 1;
    }
    assert!(seen > 100, "{seen}");
}
