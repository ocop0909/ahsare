//! Python's everyday modules and the forms around them (docs/DESIGN_V64.md). The expected
//! lines are what CPython 3.12 prints.

use crate::{source_for_path, AhsareInterpreter};
use std::path::Path;

fn py(src: &str) -> Vec<String> {
    let src = source_for_path(Path::new("t.py"), src.to_string());
    match AhsareInterpreter::from_source(&src) {
        Ok(i) => i.logs,
        Err(e) => panic!("{e}\n{src}"),
    }
}

fn py_err(src: &str) -> String {
    let src = source_for_path(Path::new("t.py"), src.to_string());
    match AhsareInterpreter::from_source(&src) {
        Ok(i) => panic!("ran: {:?}", i.logs),
        Err(e) => e.to_string(),
    }
}

/// A folder of its own for a test, removed at the end.
struct Folder(std::path::PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("ahsare-v64-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Folder(p)
    }

    fn text(&self) -> String {
        self.0.to_string_lossy().replace('\\', "/")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_name_given_what_a_function_makes_of_it_leaves_its_twin_alone() {
    // Each of these printed the new value under both names, or lost it, without an error.
    assert_eq!(
        py("def new(x):\n    return [9]\na = [1]\nb = a\na = new(a)\nprint(a, b)\n"),
        ["[9] [1]"]
    );
    assert_eq!(
        py("def new(x):\n    return [9]\ndef f(x):\n    v = x\n    if x == 3:\n        v = new(x)\n    return v\nprint(f(3), f(4))\n"),
        ["[9] 4"]
    );
    assert_eq!(
        py("def grow(x):\n    x.append(5)\n    return [9]\nd = {'k': [1]}\nh = d['k']\nh = grow(h)\nprint(d, h)\n"),
        ["{'k': [1, 5]} [9]"]
    );
    assert_eq!(
        py("a = b = []\na.append(1)\na = a + [2]\nprint(a, b)\n"),
        ["[1, 2] [1]"]
    );
}

#[test]
fn a_name_put_into_a_container_still_names_its_element() {
    assert_eq!(
        py("out = []\ncur = []\nout.append(cur)\ncur.append(1)\ncur.append(2)\nprint(out)\n"),
        ["[[1, 2]]"]
    );
    assert_eq!(
        py("a = [1]\nc = a\nd = {'k': a, 'm': [4]}\nd['m'] = [5]\na = [9]\nc.append(2)\nprint(a, c, d)\n"),
        ["[9] [1, 2] {'k': [1, 2], 'm': [5]}"]
    );
    assert_eq!(
        py("a = [1]\nd = {'k': a}\nd['m'] = a\na.append(2)\npair = [a, 0]\na.append(3)\nprint(d, pair)\n"),
        ["{'k': [1, 2, 3], 'm': [1, 2, 3]} [[1, 2, 3], 0]"]
    );
}

#[test]
fn a_floor_division_is_never_a_comment_in_a_python_file() {
    assert_eq!(
        py("s = 125\nm = s // 60 if s is not None else 0\nprint(m)\n"),
        ["2"]
    );
}

#[test]
fn a_chain_of_calls_that_give_self_changes_the_object() {
    assert_eq!(
        py("class Q:\n    def __init__(self):\n        self.xs = []\n    def add(self, x):\n        self.xs.append(x)\n        return self\nq = Q()\nq.add(1).add(2)\nr = Q().add(3).add(4)\nprint(q.xs, r.xs)\n"),
        ["[1, 2] [3, 4]"]
    );
}

#[test]
fn with_enters_and_leaves() {
    let class = "class T:\n    def __enter__(self):\n        print('in')\n        self.n = 1\n        return self\n    def __exit__(self, kind, value, trace):\n        self.n = 2\n        print('out', kind is not None)\n";
    assert_eq!(
        py(&format!(
            "{class}with T() as t:\n    print(t.n)\nprint(t.n)\n"
        )),
        ["in", "1", "out False", "2"]
    );
    assert_eq!(
        py(&format!("{class}try:\n    with T():\n        raise ValueError('x')\nexcept ValueError as e:\n    print(e)\n")),
        ["in", "out True", "x"]
    );
}

#[test]
fn operators_properties_and_class_functions() {
    assert_eq!(
        py("class V:\n    unit = 'm'\n    def __init__(self, x):\n        self.x = x\n    def __add__(self, o):\n        return V(self.x + o.x)\n    def __lt__(self, o):\n        return self.x < o.x\n    def __eq__(self, o):\n        return self.x == o.x\n    def __repr__(self):\n        return f'V({self.x})'\n    @property\n    def twice(self):\n        return self.x * 2\n    @classmethod\n    def of(cls, x):\n        return cls(x)\n    @staticmethod\n    def ok(x):\n        return x > 0\nvs = [V(3), V.of(1)]\nprint(V(1) + V(2), sorted(vs), max(vs), V(1) == V(1), V(1) != V(2), vs[0].twice, V.ok(1), V.unit)\n"),
        ["V(3) [V(1), V(3)] V(3) True True 6 True m"]
    );
    assert_eq!(
        py("class C:\n    def __init__(self):\n        self.d = {}\n    def __getitem__(self, k):\n        return self.d[k]\n    def __setitem__(self, k, v):\n        self.d[k] = v\n    def __len__(self):\n        return len(self.d)\n    def __iter__(self):\n        return iter(self.d)\nc = C()\nc['a'] = 1\nc['b'] = 2\nprint(c['a'], len(c), [k for k in c], list(c))\nfor k in c:\n    print(k)\n"),
        ["1 2 ['a', 'b'] ['a', 'b']", "a", "b"]
    );
}

#[test]
fn an_error_class_keeps_its_message_and_its_attributes() {
    assert_eq!(
        py("class Refused(Exception):\n    def __init__(self, code, why='no'):\n        super().__init__(f'refused: {why}')\n        self.code = code\ntry:\n    raise Refused(7, why='late')\nexcept Refused as e:\n    print(e, e.code, type(e).__name__)\n"),
        ["refused: late 7 Refused"]
    );
}

#[test]
fn generators_give_what_they_yield() {
    assert_eq!(
        py("def parts(xs, n):\n    for i in range(0, len(xs), n):\n        yield xs[i:i + n]\nprint(list(parts([1, 2, 3], 2)), next(parts([1], 1)))\nfor p in parts([1, 2, 3], 2):\n    print(p)\n"),
        ["[[1, 2], [3]] [1]", "[1, 2]", "[3]"]
    );
    assert!(
        py_err("def n():\n    i = 0\n    while True:\n        yield i\n        i += 1\nprint(list(n()))\n")
            .contains("never ends")
    );
    // One that never ends and changes what it is given cannot be run again (DESIGN_V90).
    assert!(
        py_err("def n(xs):\n    while True:\n        xs.append(1)\n        yield 1\n")
            .contains("never ends")
    );
    assert!(py_err("def n():\n    print('a')\n    yield 1\n").contains("prints between"));
}

#[test]
fn the_else_of_a_loop_runs_when_nothing_broke_it() {
    assert_eq!(
        py("def find(xs, v):\n    for x in xs:\n        if x == v:\n            break\n    else:\n        return 'none'\n    return 'found'\nprint(find([1, 2], 2), find([1], 5))\nfor a in [1]:\n    for b in [1]:\n        break\nelse:\n    print('all')\n"),
        ["found none", "all"]
    );
}

#[test]
fn names_in_brackets_take_apart_what_is_inside() {
    assert_eq!(
        py("x, (y, z) = 1, (2, 3)\n(a, b), c = [4, 5], 6\np, (q, (r, s)) = 1, [2, [3, 4]]\nprint(x, y, z, a, b, c, p, q, r, s)\n"),
        ["1 2 3 4 5 6 1 2 3 4"]
    );
}

#[test]
fn a_sum_of_conditions_counts() {
    assert_eq!(
        py("xs = [5, 3, 8]\nprint(sum(n > 4 for n in xs), sum(1 for n in xs if n > 4), sum('a' in w for w in ['ab', 'c']), sum(n > 3 and n < 8 for n in xs), sum(w.startswith('a') for w in ['ab', 'c']))\n"),
        ["2 2 1 1 1"]
    );
}

#[test]
fn formats_as_python_writes_them() {
    assert_eq!(
        py("n = 1234567\nx = 0.256\nprint(f'{n:,} {x:.1%} {5:+d} {255:#x} {n=} {\"a\"!r} {1500.0:.2e}')\nprint('%+.1f %e' % (2.25, 1500), '{:>9,}'.format(1234))\nprint(hex(255), bin(5), int('ff', 16), format(3.14159, '.2f'))\n"),
        ["1,234,567 25.6% +5 0xff n=1234567 'a' 1.50e+03", "+2.2 1.500000e+03     1,234", "0xff 0b101 255 3.14"]
    );
}

#[test]
fn json_text_as_python_lays_it_out() {
    assert_eq!(
        py("import json\nprint(json.dumps({'b': [1, {}], 'a': 'é'}, indent=2, sort_keys=True))\nprint(json.dumps({'a': [1, 2]}, separators=(',', ':')), json.dumps('é', ensure_ascii=False))\n").join("\n"),
        "{\n  \"a\": \"\\u00e9\",\n  \"b\": [\n    1,\n    {}\n  ]\n}\n{\"a\":[1,2]} \"é\""
    );
}

#[test]
fn paths_files_and_folders() {
    let f = Folder::new("paths");
    let root = f.text();
    assert_eq!(
        py(&format!("from pathlib import Path\nimport os, glob, shutil\nroot = Path('{root}')\n(root / 'a' / 'b').mkdir(parents=True)\np = root / 'a' / 'x.txt'\np.write_text('one\\ntwo\\n')\n(root / 'a' / 'b' / 'y.md').write_text('q')\nprint(p.name, p.stem, p.suffix, p.parent.name, p.exists(), len(p.read_text().splitlines()))\nprint([q.name for q in sorted(root.rglob('*.*'))], [str(q.relative_to(root)) for q in root.glob('a/*.txt')])\nfor here, dirs, files in os.walk(root):\n    print(os.path.relpath(here, root), dirs, files)\nshutil.copy(p, root / 'z.txt')\nprint(sorted(os.listdir(root)), os.path.getsize(root / 'z.txt'), [os.path.basename(g) for g in glob.glob(f'{{root}}/**/*.md', recursive=True)])\nshutil.rmtree(root / 'a')\nprint((root / 'a').exists())\n")),
        ["x.txt x .txt a True 2", "['y.md', 'x.txt'] ['a/x.txt']", ". ['a'] []", "a ['b'] ['x.txt']", "a/b [] ['y.md']", "['a', 'z.txt'] 8 ['y.md']", "False"]
    );
}

#[test]
fn the_digest_of_a_file_that_is_no_text() {
    let f = Folder::new("digest");
    std::fs::write(f.0.join("b"), [0xff, 0x00, 0xfe]).unwrap();
    assert_eq!(
        py(&format!("import hashlib\nfrom pathlib import Path\nprint(hashlib.md5(Path('{}/b').read_bytes()).hexdigest())\n", f.text())),
        ["13a18f27d9e54107c1d22c7d67f55018"]
    );
}

#[test]
fn paths_sort_by_their_parts() {
    let f = Folder::new("order");
    let root = f.text();
    for name in ["a/x", "a-b/x", "a.txt"] {
        let p = f.0.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, "").unwrap();
    }
    assert_eq!(
        py(&format!("from pathlib import Path\nr = Path('{root}')\nprint([str(p.relative_to(r)) for p in sorted(r.rglob('*'))])\n")),
        ["['a', 'a/x', 'a-b', 'a-b/x', 'a.txt']"]
    );
}

#[test]
fn tables_with_csv() {
    let f = Folder::new("csv");
    let p = format!("{}/t.csv", f.text());
    assert_eq!(
        py(&format!("import csv\nwith open('{p}', 'w', newline='') as f:\n    w = csv.DictWriter(f, fieldnames=['n', 'note'])\n    w.writeheader()\n    w.writerow({{'n': 1, 'note': 'a, \"b\"'}})\nwith open('{p}') as f:\n    r = csv.DictReader(f)\n    for row in r:\n        print(row['n'], row['note'])\nwith open('{p}') as f:\n    r = csv.reader(f)\n    print(next(r), len(list(r)))\n")),
        ["1 a, \"b\"", "['n', 'note'] 1"]
    );
}

#[test]
fn dates_and_spans() {
    assert_eq!(
        py("from datetime import datetime, date, timedelta\nd = datetime.strptime('2024-02-28 23:30', '%Y-%m-%d %H:%M')\nprint(d + timedelta(hours=1), (date(2024, 3, 1) - date(2024, 2, 1)).days, d.strftime('%d %b %Y'), d.isoformat(), d.month)\nprint(datetime(2024, 1, 2) - datetime(2024, 1, 1, 12), timedelta(days=1) > timedelta(hours=3), f'{d:%H.%M}', sorted([date(2024, 5, 1), date(2023, 5, 1)])[0], 10 - 3)\n"),
        ["2024-02-29 00:30:00 29 28 Feb 2024 2024-02-28T23:30:00 2", "12:00:00 True 23.30 2023-05-01 7"]
    );
}

#[test]
fn random_numbers_are_pythons_for_a_seed() {
    assert_eq!(
        py("import random\nrandom.seed(42)\nxs = [1, 2, 3, 4, 5]\nprint(random.randint(1, 100), random.choice(xs), random.random())\nrandom.shuffle(xs)\nprint(xs, random.sample(range(100), 3))\n"),
        ["82 1 0.025010755222666936", "[4, 5, 1, 2, 3] [94, 13, 86]"]
    );
}

#[test]
fn the_small_modules() {
    assert_eq!(
        py("import hashlib, base64, itertools, textwrap, string\nfrom urllib.parse import urlparse, quote\nfrom functools import reduce\nprint(hashlib.sha256(b'abc').hexdigest()[:12], hashlib.md5('x'.encode()).hexdigest()[:6], base64.b64encode(b'hello').decode())\nprint(len(list(itertools.combinations(range(5), 3))), [k for k, g in itertools.groupby('aab')], reduce(lambda a, b: a + b, [1, 2, 3]))\nu = urlparse('https://a.com:80/p?q=1#f')\nprint(u.netloc, u.port, u.path, u.query, quote('a b/c'), textwrap.dedent('  a\\n    b'), string.digits)\n"),
        ["ba7816bf8f01 9dd4e4 aGVsbG8=", "10 ['a', 'b'] 6", "a.com:80 80 /p q=1 a%20b/c a\n  b 0123456789"]
    );
}

#[test]
fn command_lines_with_argparse() {
    assert_eq!(
        py("import argparse\np = argparse.ArgumentParser()\np.add_argument('files', nargs='+')\np.add_argument('-n', '--count', type=int, default=1)\np.add_argument('--dry-run', action='store_true')\na = p.parse_args(['a', 'b', '-n3', '--dry-run'])\nprint(a.files, a.count + 1, a.dry_run)\n"),
        ["['a', 'b'] 4 True"]
    );
}

#[cfg(unix)]
#[test]
fn other_programs_run_and_their_lines_keep_their_place() {
    assert_eq!(
        py("import subprocess\nprint('first')\nsubprocess.run(['echo', 'second'])\nr = subprocess.run('cat; exit 3', shell=True, input='in', capture_output=True, text=True)\nprint(r.stdout, r.returncode)\ntry:\n    subprocess.run(['false'], check=True)\nexcept subprocess.CalledProcessError as e:\n    print(e.returncode)\n"),
        ["first", "second", "in 3", "1"]
    );
}

#[test]
fn a_run_without_files_reaches_nothing() {
    for line in [
        "import os\nprint(os.listdir('.'))\n",
        "import subprocess\nsubprocess.run(['true'])\n",
        "import os\nprint(os.environ.get('HOME'))\n",
        "from pathlib import Path\nprint(Path('x').exists())\n",
        "import shutil\nshutil.rmtree('x')\n",
    ] {
        crate::set_file_access(false);
        let e = py_err(line);
        crate::set_file_access(true);
        assert!(e.contains("no file access"), "{line}: {e}");
    }
}

#[test]
fn what_is_not_there_says_what_is() {
    let e = py_err("import itertools\nprint(itertools.tee([1]))\n");
    assert!(
        e.contains("`itertools.tee` is not in Ahsare's library") && e.contains("chain"),
        "{e}"
    );
    // A program's own variable of a module's name is its own.
    assert_eq!(
        py("from datetime import date\ndef f(date):\n    return date + 1\nprint(f(2), date(2024, 1, 2).year)\n"),
        ["3 2024"]
    );
}

#[test]
fn enums_named_tuples_and_dataclasses() {
    assert_eq!(
        py("from enum import Enum\nfrom collections import namedtuple\nfrom dataclasses import dataclass, field, asdict\nclass C(Enum):\n    RED = 'r'\n    BLUE = 'b'\nP = namedtuple('P', 'x y')\n@dataclass\nclass T:\n    name: str\n    tags: list = field(default_factory=list)\n    a: int = 0\nt = T('n')\nt.tags.append(1)\nprint(C.RED, C('b').name, [c.value for c in C], P(1, y=2), t, asdict(t), T('m').tags)\n"),
        ["C.RED BLUE ['r', 'b'] P(x=1, y=2) T(name='n', tags=[1], a=0) {'name': 'n', 'tags': [1], 'a': 0} []"]
    );
}
