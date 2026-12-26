//! `ahsare edit` (docs/AGENT_EDITING.md), each test on a folder of its own.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

struct Place(PathBuf);

impl Place {
    fn new(name: &str) -> Place {
        let p = std::env::temp_dir().join(format!("ahsare-edit-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Place(p)
    }

    fn put(&self, name: &str, text: &str) {
        let p = self.0.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn text(&self, name: &str) -> String {
        std::fs::read_to_string(self.0.join(name)).unwrap()
    }

    fn run(&self, args: &[&str], input: &str) -> (bool, String) {
        let mut c = Command::new(env!("CARGO_BIN_EXE_ahsare"))
            .args(args)
            .current_dir(&self.0)
            .env("AHSARE_UNDO_DIR", self.0.join(".undo"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // One that reads nothing may be gone already.
        let _ = c.stdin.take().unwrap().write_all(input.as_bytes());
        let o = c.wait_with_output().unwrap();
        let mut out = String::from_utf8(o.stdout).unwrap();
        out.push_str(&String::from_utf8_lossy(&o.stderr));
        (o.status.success(), out.replace('\\', "/"))
    }

    fn good(&self, changes: &str) -> String {
        let (ok, out) = self.run(&["edit"], changes);
        assert!(ok, "{out}");
        out
    }

    fn bad(&self, changes: &str) -> String {
        let (ok, out) = self.run(&["edit"], changes);
        assert!(!ok, "{out}");
        out
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const SHOP: &str = "\"\"\"A shop.\"\"\"

RATE = 3


class Cart:
    def __init__(self, items):
        self.items = items

    @property
    def size(self):
        return len(self.items)

    def total(self, off):
        n = 0
        for item in self.items:
            n += item
        return n - off


class Box:
    def total(self):
        return 0


def bill(cart):
    return cart.total(1)
";

#[test]
fn changes_of_every_kind_in_one_call() {
    let p = Place::new("kinds");
    p.put("src/shop.py", SHOP);
    let out = p.good(
        "@ src/shop.py Cart.total
s/self, off/self, off, rate=RATE/
- for item in self.items:
-     n += item
+ n = sum(self.items)
@ src/shop.py Box
+
+     def empty(self):
+         return True
@ src/shop.py
s/RATE = 3/RATE = 4/
= def bill(cart):
+     \"\"\"What is to be paid.\"\"\"
@ src/new.py
+ from shop import Cart

+ X = Cart([])
",
    );
    let shop = p.text("src/shop.py");
    assert!(shop.contains("    def total(self, off, rate=RATE):\n        n = 0\n        n = sum(self.items)\n        return n - off\n"), "{shop}");
    assert!(shop.contains("        return 0\n\n    def empty(self):\n        return True\n\n\ndef bill(cart):\n    \"\"\"What is to be paid.\"\"\"\n    return cart.total(1)\n"), "{shop}");
    assert!(shop.contains("\nRATE = 4\n"), "{shop}");
    assert_eq!(p.text("src/new.py"), "from shop import Cart\n\nX = Cart([])\n");
    assert!(out.contains("`total` takes other arguments now; called in src/shop.py:"), "{out}");
    // All of it goes back.
    let (ok, out) = p.run(&["undo"], "");
    assert!(ok, "{out}");
    assert_eq!(p.text("src/shop.py"), SHOP);
    assert!(!p.0.join("src/new.py").exists());
}

#[test]
fn what_fits_is_done_and_the_rest_is_named() {
    let p = Place::new("rest");
    p.put("a.py", SHOP);
    let out = p.bad(
        "@ a.py Cart.size
s/len/count/
@ a.py total
s/n/m/
@ a.py Cart.total
s/item/x/
- for item in self.item:
+ pass
@ a.py nothing
+ x
@ b.py
s/a/b/
",
    );
    assert!(p.text("a.py").contains("return count(self.items)"));
    assert_eq!(p.text("a.py"), SHOP.replace("len(", "count("));
    for said in [
        "a.py: lines 12 (+1 -1)",
        "The rest is done; send only these again:",
        "a.py has `total` 2 times (lines 14, 22): name it with what holds it, as `Class.total`",
        "`item` is 3 times in a.py Cart.total (lines 16, 17): say more of it, or end with /g",
        "not in a.py Cart.total: for item in self.item:. The nearest is line 16: for item in self.items:",
        "a.py has no definition `nothing`; it has RATE, Cart, __init__, size, total, Box, bill",
        "b.py is not there",
    ] {
        assert!(out.contains(said), "no `{said}` in:\n{out}");
    }
}

#[test]
fn spellings_that_models_use() {
    let p = Place::new("spellings");
    // As `sed` wants it, with ends and `.*`; a new line in the new text.
    p.put("a.py", SHOP);
    p.good(
        "@ a.py\ns/len\\(self.items\\)$/len(self.items) + 1/\ns/^RATE.*$/RATE = 5\\nMOST = 9/\ns|return n - off|return '\\n' * off|\n",
    );
    let a = p.text("a.py");
    assert!(a.contains("return len(self.items) + 1\n"), "{a}");
    assert!(a.contains("RATE = 5\nMOST = 9\n"), "{a}");
    assert!(a.contains("return '\\n' * off\n"), "{a}");
    // As `diff` writes it; the lines between are skipped.
    p.put("a.py", SHOP);
    p.good("@ a.py Cart.total\n-        n = 0\n-...\n-        return n - off\n+        return sum(self.items) - off\n");
    assert!(p.text("a.py").contains("    def total(self, off):\n        return sum(self.items) - off\n\n\nclass Box"));
    // The old lines without their indentation, the new ones with it; and both without.
    for new in ["+         if off:\n+             return 1", "+ if off:\n+     return 1"] {
        p.put("a.py", SHOP);
        p.good(&format!("@ a.py Cart.total\n- return n - off\n{new}\n"));
        assert!(p.text("a.py").contains("            n += item\n        if off:\n            return 1\n"), "{new}");
    }
    // Part of a line, taken out and put back, is the whole line.
    p.put("a.py", SHOP);
    p.good("@ a.py Cart.total\n- n = 0\n- for item in\n+ n = 1\n+ for item in\n");
    assert!(p.text("a.py").contains("        n = 1\n        for item in self.items:\n"));
    // Two changes that only together are Python; the name of the definition changes first.
    p.put("a.py", SHOP);
    p.good("@ a.py Cart.total\ns/total/sum/\n- for item in self.items:\n+ if off:\n+     for item in self.items:\n- n += item\n+                 n -= item\n");
    assert!(p.text("a.py").contains("    def sum(self, off):\n        n = 0\n        if off:\n            for item in self.items:\n                n -= item\n"));
}

#[test]
fn python_stays_python_and_other_files_keep_their_form() {
    let p = Place::new("form");
    p.put("a.py", SHOP);
    let out = p.bad("@ a.py Cart.size\n- return len(self.items)\n+ return (len(self.items)\n");
    assert!(out.contains("a.py would no longer be Python: line 12: a bracket is not closed: return (len(self.items)"), "{out}");
    assert_eq!(p.text("a.py"), SHOP);
    p.put("a.js", "class A {\r\n  one() {\r\n    return 1;\r\n  }\r\n}\r\n");
    p.good("@ a.js A\n+ \n+   two() {\n+     return 2;\n+   }\n@ a.js A.one\ns/1/3/\n");
    assert_eq!(p.text("a.js"), "class A {\r\n  one() {\r\n    return 3;\r\n  }\r\n\r\n  two() {\r\n    return 2;\r\n  }\r\n}\r\n");
    p.put("a.rs", "struct A;\n\nimpl A {\n    fn one(&self) -> u8 {\n        1\n    }\n}\n\nfn main() {\n    A.one();\n}");
    let out = p.good("@ a.rs A.one\ns/one/two/\n@ a.rs\n+ // the end\n");
    assert!(p.text("a.rs").ends_with("    A.one();\n}\n// the end"), "{}", p.text("a.rs"));
    assert!(out.contains("`one` is gone; still called in a.rs:10"), "{out}");
    let (ok, out) = p.run(&["edit"], "");
    assert!(!ok && out.contains("s/old/new/"), "{out}");
    let (ok, _) = p.run(&["edit", "a.rs"], "s/A.one/A.two/\n");
    assert!(ok && p.text("a.rs").contains("    A.two();"));
}

#[test]
fn lines_that_stay_need_not_follow_each_other() {
    let p = Place::new("apart");
    p.put("a.js", "function one() {\n  const a = 1;\n  const b = 2;\n  const c = 3;\n  return a;\n}\n");
    p.good("@ a.js\n= function one() {\n= const c = 3;\n+   const d = 4;\n- return a;\n+   return d;\n");
    assert_eq!(
        p.text("a.js"),
        "function one() {\n  const a = 1;\n  const b = 2;\n  const c = 3;\n  const d = 4;\n  return d;\n}\n"
    );
    // The same line to say where and to take out; a part of it first, the whole one next.
    p.good("@ a.js\n= const a = 1;\n- const a = 1;\n+   const a = 5;\n- const b\n= const b = 2;\n+   const e = 6;\n");
    assert!(p.text("a.js").contains("  const a = 5;\n  const b = 2;\n  const e = 6;\n"), "{}", p.text("a.js"));
    // As `sed` wants it.
    p.good("@ a.js\ns/return d;/return a \\&\\& d;/\n");
    assert!(p.text("a.js").contains("  return a && d;\n"), "{}", p.text("a.js"));
    p.good("@ a.js\ns/const a = 5/const a = 1/\n");
    // What is taken out is never more than what is said.
    let out = p.bad("@ a.js\n- const a = 1;\n- const c = 3;\n");
    assert!(out.contains("do not follow each other"), "{out}");
}

#[test]
fn threshold_preview_apply_and_undo() {
    let p = Place::new("threshold");
    let source = "fn free(premium: Bool, amount: Int) -> Bool:\r\n    return premium and amount >= 500 # keep 500\r\n";
    p.put("shop.ahs", source);
    let args = ["delta", "shop.ahs", "free", "amount>=500", "300"];
    let (ok, preview) = p.run(&args, "");
    assert!(ok, "{preview}");
    assert_eq!(p.text("shop.ahs"), source);
    let rev = preview.split_whitespace().next().unwrap();
    let mut apply = args.to_vec();
    apply.extend(["--apply", rev]);
    p.put("shop.ahs", &format!("{source}# changed\n"));
    assert!(!p.run(&apply, "").0);
    assert_eq!(p.text("shop.ahs"), format!("{source}# changed\n"));
    p.put("shop.ahs", source);
    let (ok, report) = p.run(&apply, "");
    assert!(ok, "{report}");
    assert_eq!(p.text("shop.ahs"), source.replacen("500", "300", 1));
    assert!(p.run(&["undo"], "").0);
    assert_eq!(p.text("shop.ahs"), source);
}

#[test]
fn use_the_attached_jsdoc_shown_by_look_without_widening_substitutions() {
    let p = Place::new("jsdoc");
    let source = "class Text {\n  /**\n  * Same as replace, on every match.\n  */\n  replaceAll(s) {\n    return replace(s);\n  }\n}\n";
    p.put("text.mjs", source);
    p.good("@ text.mjs Text.replaceAll\n= * Same as replace\n+ * Limit the count.\n");
    let expected = source.replace("  */", "  * Limit the count.\n  */");
    assert_eq!(p.text("text.mjs"), expected);
    p.good("@ text.mjs Text.replaceAll\ns/replace(s)/apply(s)/\n");
    assert_eq!(
        p.text("text.mjs"),
        expected.replace("return replace", "return apply")
    );
    p.put("text.mjs", source.replace("  */", "  */\n").as_str());
    p.bad("@ text.mjs Text.replaceAll\n= * Same as replace\n+ * No.\n");
    assert!(!p.text("text.mjs").contains("No."));
}

#[test]
fn pack_uses_only_the_required_context_and_never_writes() {
    let p = Place::new("pack");
    let before = "a\n  abc\n  same\nb\n  abc\n  same\n";
    let after = "a\n  abc\n  same\nb\n  abc\n  ödeme\n";
    p.put("sample.txt", before);
    let (ok, edit) = p.run(&["edit", "--pack", "sample.txt"], after);
    assert!(ok, "{edit}");
    assert_eq!(edit, "@ sample.txt\n= b\n=   abc\n-   same\n+   ödeme\n");
    assert_eq!(p.text("sample.txt"), before);
    assert!(p.run(&["edit"], &edit).0);
    assert_eq!(p.text("sample.txt"), after);
    assert!(p.run(&["undo"], "").0);
    assert_eq!(p.text("sample.txt"), before);
}

#[test]
fn pack_rejects_unrepresentable_requests_and_preserves_crlf() {
    let p = Place::new("pack-reject");
    p.put("a.txt", "a\r\nb\r\na\r\n");
    let args = ["edit", "--pack", "a.txt"];
    for invalid in ["a\r\nb\r\na\r\n", "x\r\nb\r\na\r\n", "b\n", "a\nx\na\n"] {
        assert!(!p.run(&args, invalid).0);
    }
    let after = "a\r\nx\r\na\r\n";
    let (ok, edit) = p.run(&args, after);
    assert!(ok, "{edit}");
    assert!(p.run(&["edit"], &edit).0);
    assert_eq!(p.text("a.txt"), after);
}

#[test]
fn pack_round_trips_insertions_deletions_and_resized_replacements() {
    let p = Place::new("pack-resize");
    for (before, after) in [
        ("a\nb\n", "head\na\nb\n"),
        ("a\nb\n", "a\nb\n\n"),
        ("a\n\nb\n", "a\nb\n"),
        ("a\nb\n", "a\nx\n\ny\nb\n"),
        ("a\nb\n", "a\nb\nson\n"),
        ("a\nb", "a\nb\nlast"),
        ("one\r\ntwo\r\n", "one\r\nüç\r\ntwo\r\n"),
        ("one\ntwo\nthree\n", "one\nthree\n"),
        ("x\ny\nz\n", "a\nb\ny\nz\n"),
        ("a\nx\nb\nx\n", "a\nx\nb\nx\nend\n"),
    ] {
        p.put("notes.txt", before);
        let (ok, edit) = p.run(&["edit", "--pack", "notes.txt"], after);
        assert!(ok, "{before:?} -> {after:?}: {edit}");
        assert_eq!(p.text("notes.txt"), before);
        p.good(&edit);
        assert_eq!(p.text("notes.txt"), after);
        assert!(p.run(&["undo"], "").0);
        assert_eq!(p.text("notes.txt"), before);
    }
}

#[test]
fn pack_still_rejects_unbounded_or_ambiguous_insertions() {
    let p = Place::new("pack-resize-reject");
    p.put("a.txt", "a\nb\na\n");
    for after in [
        "new\na\nb\na\n".to_string(),
        format!("a\n{}b\na\n", "new\n".repeat(33)),
        "a\nb\na".to_string(),
    ] {
        assert!(!p.run(&["edit", "--pack", "a.txt"], &after).0);
        assert_eq!(p.text("a.txt"), "a\nb\na\n");
    }
}
