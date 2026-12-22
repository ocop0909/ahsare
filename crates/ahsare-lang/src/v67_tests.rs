//! Tests for docs/DESIGN_V67.md: a `.py` program built to machine code prints what Python
//! prints (floats, `None`, quotes, insertion order, data classes), and has `ord`/`chr`,
//! `| & ^ -` on sets, `open(.., "a")`; text keys that begin with the mark byte stay apart
//! from the keys the mark encodes, in the interpreter and in built programs.

use crate::aot_dyn_tests::{assert_same_run, native_toolchain_ready};

fn python(src: &str) -> String {
    format!("{src}{}\n", crate::lexer::PYTHON_RULES_LINE)
}

fn out(src: &str) -> Vec<String> {
    crate::run_source(src).stdout
}

const BUILT: &[&str] = &[
    // Floats as Python writes them, None/True, quotes, nested lists and maps.
    "xs = [1.5, 0.1 + 0.2, 1e16, 1e-5, 123456789.0, -0.0, float(3), 2.5e-300]\nprint(xs)\nprint(str(1.0), repr(\"it's\"), repr('a\"b'), repr(\"x\\ny\\t\\\\\"), None, True)\nprint(f\"{2.0} {[1.0]} {None}\")\n",
    // A map keeps the order keys came in, also after a key is removed and put back.
    "d = {\"b\": 1, \"a\": [None, False, \"q\"], \"c\": {\"z\": 1.25}}\nprint(d)\nd.pop(\"b\")\nd[\"b\"] = 7\nprint(d, list(d))\ndel d[\"a\"]\nprint(d)\n",
    // ord and chr, beyond ASCII.
    "print(ord(\"é\"), chr(233), chr(65) + chr(128512), ord(\"日\"))\n",
    // Sets and numbers with | & ^ and set difference; two maps joined with |.
    "a = {1, 2, 3}\nb = {3, 4}\nprint(sorted(a | b), sorted(a & b), sorted(a ^ b), sorted(a - b))\nprint(6 | 3, 6 & 3, 6 ^ 3, True | False)\nprint({\"x\": 1} | {\"y\": 2})\n",
    // A data class prints its fields in the order the class gives them.
    "from dataclasses import dataclass\n@dataclass\nclass Item:\n    name: str\n    price: float\n    tags: list\nxs = [Item(\"pen\", 1.5, [\"a\"]), Item(\"cup\", 3.0, [])]\nprint(xs[0])\nprint(xs)\nt = 0.0\nfor it in xs:\n    t += it.price\nprint(t)\n",
    // Keys that begin with the mark byte, beside the keys the mark encodes.
    "k = {}\nk[\"\\0z\"] = 1\nk[\"z\"] = 2\nk[(1, \"\\0\")] = 3\nk[5] = 4\nprint(len(k), k.get(\"\\0z\"), k.get(\"z\"), k[(1, \"\\0\")], k[5], \"\\0z\" in k)\n",
    // A word count, as Python lays the answer out.
    "text = \"the cat and the hat and the bat\"\nfreq = {}\nfor w in text.split():\n    freq[w] = freq.get(w, 0) + 1\nprint(freq)\nprint(sorted(freq.items(), key=lambda kv: -kv[1])[:2])\n",
];

#[test]
fn built_python_programs_print_what_python_prints() {
    if !native_toolchain_ready() {
        return;
    }
    for src in BUILT {
        assert_same_run(&python(src));
    }
}

#[test]
fn the_interpreter_prints_the_same_lines() {
    assert_eq!(
        out(&python(BUILT[0])),
        [
            "[1.5, 0.30000000000000004, 1e+16, 1e-05, 123456789.0, -0.0, 3.0, 2.5e-300]",
            "1.0 \"it's\" 'a\"b' 'x\\ny\\t\\\\' None True",
            "2.0 [1.0] None",
        ]
    );
    assert_eq!(
        out(&python(BUILT[1]))[1],
        "{'a': [None, False, 'q'], 'c': {'z': 1.25}, 'b': 7} ['a', 'c', 'b']"
    );
    assert_eq!(out(&python(BUILT[5])), ["4 1 2 3 4 True"]);
}

#[test]
fn a_mark_byte_key_set_in_a_hot_loop_is_kept() {
    // The loop before it is long enough for machine code; the store of a key that begins
    // with the mark byte must not be lost on the fast path.
    let src = "freq = {}\nfor ch in \"ab\" * 5000:\n    freq[ch] = freq.get(ch, 0) + 1\nfor c in \"a\\u0000b\":\n    freq[c] = freq.get(c, 0) + 1\nprint(len(freq), sorted(freq.items()))\n";
    assert_eq!(
        out(&python(src)),
        ["3 [['\\x00', 1], ['a', 5001], ['b', 5001]]"]
    );
}

#[test]
fn appending_to_a_file_keeps_what_was_there() {
    if !native_toolchain_ready() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("ahsare-v67-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("log.txt");
    let p = path.to_string_lossy().replace('\\', "/");
    let src = format!(
        "with open(\"{p}\", \"w\") as f:\n    f.write(\"one\\n\")\nwith open(\"{p}\", \"a\") as f:\n    f.write(\"two\\n\")\nprint(open(\"{p}\").read().split())\n"
    );
    assert_same_run(&python(&src));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn many_number_tuple_and_text_keys_with_removals_match_the_interpreter() {
    if !native_toolchain_ready() {
        return;
    }
    // Long keys take the eight-bytes-a-step hash, short ones the byte-by-byte one; enough
    // entries for the table to be built again several times, and removals in between.
    let src = "m = {}\nfor i in range(3000):\n    m[(i * 7919) % 10007] = i\n    m[(i, i % 7)] = i\n    m[str(i)] = i\n    m[\"key-number-\" + str(i)] = i\nfor i in range(0, 3000, 3):\n    del m[(i * 7919) % 10007]\n    m.pop((i, i % 7))\n    if i % 2 == 0:\n        del m[\"key-number-\" + str(i)]\ns = 0\nfor i in range(3000):\n    s += m.get((i * 7919) % 10007, 0) + m.get((i, i % 7), 0) + m.get(\"key-number-\" + str(i), 0)\nprint(len(m), s)\nst = set()\nfor i in range(5000):\n    st.add(-i * 31)\n    st.add(float(i) + 0.5)\nprint(len(st), (-31 * 500) in st, 7.5 in st, 7.25 in st)\n";
    assert_same_run(&python(src));
}

#[test]
fn json_dumps_in_a_built_program_writes_what_python_writes() {
    if !native_toolchain_ready() {
        return;
    }
    // Insertion order, sort_keys, indent as a number and as a text, ensure_ascii, separators,
    // a key that is a number, text beyond U+FFFF.
    let src = "import json\nd = {\"b\": [1, 2.5, None, True], \"a\": {\"x\": \"é\\n\\\"q\\\"\", \"y\": []}, \"c\": {}, \"3\": \"three\", \"emoji\": \"😀\\t\"}\nprint(json.dumps(d))\nprint(json.dumps(d, sort_keys=True))\nprint(json.dumps(d, indent=2).replace(\"\\n\", \"|\"))\nprint(json.dumps(d, indent=\"\\t\", ensure_ascii=False).replace(\"\\n\", \"|\"))\nprint(json.dumps([1, [2, [3, {}]], 1e20, 0.1], separators=(\",\", \":\")))\nprint(json.dumps(\"x\"), json.dumps(None), json.dumps([]), json.dumps({\"k\": False}), json.dumps({5: 1}))\n";
    assert_same_run(&python(src));
    assert_eq!(
        out(&python(src))[0],
        "{\"b\": [1, 2.5, null, true], \"a\": {\"x\": \"\\u00e9\\n\\\"q\\\"\", \"y\": []}, \"c\": {}, \"3\": \"three\", \"emoji\": \"\\ud83d\\ude00\\t\"}"
    );
}

#[test]
fn error_fields_asdict_and_int_with_a_base_in_a_built_program() {
    if !native_toolchain_ready() {
        return;
    }
    let src = "from dataclasses import dataclass, asdict\nclass AppError(Exception):\n    def __init__(self, code, what):\n        super().__init__(what)\n        self.code = code\n        self.what = what\nclass NotFound(AppError):\n    pass\ndef find(k):\n    if k > 2:\n        raise NotFound(404, \"no \" + str(k))\n    return k\ntotal = 0\nfor k in range(6):\n    try:\n        total += find(k)\n    except NotFound as e:\n        print(\"missing\", e.code, e.what, str(e))\n@dataclass\nclass P:\n    name: str\n    tags: list\n    inner: dict\nps = [P(\"a\", [1, 2], {\"x\": 1}), P(\"b\", [], {})]\nprint(asdict(ps[0]), [asdict(p) for p in ps])\nprint(int(\"ff\", 16), int(\"0x1F\", 0), int(\" -101 \", 2), int(\"z\", 36))\ntry:\n    int(\"12a\", 10)\nexcept ValueError as e:\n    print(\"bad:\", e)\nprint(total)\n";
    assert_same_run(&python(src));
    assert_eq!(out(&python(src))[3], "{'name': 'a', 'tags': [1, 2], 'inner': {'x': 1}} [{'name': 'a', 'tags': [1, 2], 'inner': {'x': 1}}, {'name': 'b', 'tags': [], 'inner': {}}]");
}

#[test]
fn csv_rows_read_and_written_in_a_built_program() {
    if !native_toolchain_ready() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("ahsare-v67-csv-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("o.csv").to_string_lossy().replace('\\', "/");
    let src = format!(
        "import csv, io, os\ntext = 'name,age,note\\nAda,36,\"likes \"\"tea\"\", cake\"\\r\\nBob,,\"two\\nlines\"\\n\\nÇetin;x,5,é\\n'\nprint(list(csv.reader(io.StringIO(text))))\nprint(list(csv.reader(io.StringIO(\"a;b;'c;d'\\n\"), delimiter=\";\", quotechar=\"'\")))\nf = open(\"{path}\", \"w\", newline=\"\")\nw = csv.writer(f)\nw.writerow([\"a\", 1, 2.5, None, \"x,y\", 'q\"r', \"\"])\nw.writerow([\"\"])\nw = csv.writer(f, quoting=csv.QUOTE_NONNUMERIC)\nw.writerow([\"a\", 1, 2.5])\nf.close()\nprint(open(\"{path}\").read().split())\nprint(os.path.isabs(\"/tmp\"), os.path.isabs(\"rel/x\"))\n"
    );
    assert_same_run(&python(&src));
    let _ = std::fs::remove_dir_all(&dir);
}
