//! `bytes` as a kind of its own (docs/DESIGN_V90.md): each program prints what CPython prints.

use crate::{source_for_path, AhsareInterpreter};
use std::path::Path;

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
fn a_bytes_value_is_shown_indexed_and_compared_as_in_python() {
    let src = r##"b = b"\x00\xffab"
print(b, b[1], b[-1], b[1:3], len(b), list(b), b.hex(), repr(b), f"{b}")
print(bytes.fromhex("00 ff"), b + b"c", b"a" * 3, b"a" b"b", b"", b"it's", b'"\'', b"\\\n\t")
print(b"ab" in b, 97 in b, b"zz" in b, b == b"\x00\xffab", b == "ab", b"a" < b"b", [b"x"], {b"k": b"v"}, (b"t",))
print(bytes([65, 66]), bytearray(b"a"), bytes(2), bytes("é", "utf-8"), bytes(), bytearray(b"a") == b"a")
print(type(b) == bytes, isinstance(b, bytes), isinstance(b, (list, str)), isinstance("a", bytes), type(b).__name__, bool(b""))
"##;
    let told = r##"b'\x00\xffab' 255 98 b'\xffa' 4 [0, 255, 97, 98] 00ff6162 b'\x00\xffab' b'\x00\xffab'
b'\x00\xff' b'\x00\xffabc' b'aaa' b'ab' b'' b"it's" b'"\'' b'\\\n\t'
True True False True False True [b'x'] {b'k': b'v'} (b't',)
b'AB' bytearray(b'a') b'\x00\x00' b'\xc3\xa9' b'' True
True True False False bytes False
"##;
    assert_eq!(py(src).join("\n"), told.trim_end_matches('\n'));
}

#[test]
fn texts_become_bytes_and_bytes_have_their_methods() {
    let src = r##"s = "é a"
b = s.encode()
print(b, len(b), b.decode(), b.decode("utf-8") == s, s.encode("latin-1"), s.encode("ascii", "ignore"), s.encode("ascii", errors="replace"))
print(b"a,b,c".split(b","), b"a b  c".split(), b"a,b,c".split(b",", 1), b"a,b".rsplit(b",", 1), b" x\n".strip(), b"xax".strip(b"x"), b"x\n".rstrip(), b"xay".lstrip(b"x"))
print(b"abc".replace(b"b", b"--"), b"abcabc".find(b"c"), b"abc".find(b"z"), b"abcb".count(b"b"), b"abc".startswith(b"a"), b"abc".endswith((b"x", b"c")), b"aB".upper(), b"aB".lower())
print(b",".join([b"a", b"b"]), b"k=v=w".partition(b"="), b"a\nb\r\nc".splitlines(), b"abc".index(b"c"), b"pre-x".removeprefix(b"pre-"), b"12".isdigit())
print(str(b"ab", "utf-8"), b"\xff".decode("utf-8", "replace") == "\ufffd", b"\xffa".decode(errors="ignore"))
for bad in (b"a\xff", b"\xc3"):
    try:
        bad.decode()
    except UnicodeDecodeError as e:
        print(e)
try:
    "é".encode("ascii")
except UnicodeEncodeError as e:
    print(e)
"##;
    let told = r##"b'\xc3\xa9 a' 4 é a True b'\xe9 a' b' a' b'? a'
[b'a', b'b', b'c'] [b'a', b'b', b'c'] [b'a', b'b,c'] [b'a', b'b'] b'x' b'a' b'x' b'ay'
b'a--c' 2 -1 2 True True b'AB' b'ab'
b'a,b' (b'k', b'=', b'v=w') [b'a', b'b', b'c'] 2 b'x' True
ab True a
'utf-8' codec can't decode byte 0xff in position 1: invalid start byte
'utf-8' codec can't decode byte 0xc3 in position 0: unexpected end of data
'ascii' codec can't encode character '\xe9' in position 0: ordinal not in range(128)
"##;
    assert_eq!(py(src).join("\n"), told.trim_end_matches('\n'));
}

#[test]
fn numbers_bytearrays_and_names_of_one_value() {
    let src = r##"print(int.from_bytes(b"\x01\x02", "big"), int.from_bytes(b"\x01\x02", byteorder="little"), int.from_bytes(b"\xff", "big", signed=True))
print((258).to_bytes(2, "big"), (1).to_bytes(4, byteorder="little"), (-1).to_bytes(2, "big", signed=True))
a = bytearray()
a.append(65)
a.extend(b"bc")
a += b"d"
c = a
c.append(33)
print(a, bytes(a), a.decode(), len(a))
k = b"x"
t = k
t += b"y"
print(k, t, {b"a": 1, b"b": 2}[b"b"], sorted([b"b", b"a"]), {b"q"}, sum(b"\x01\x02"), max(b"az"))
total = 0
for n in b"abc":
    total += n
print(total, [hex(n) for n in b"\x0f"], b"abc"[::-1])
"##;
    let told = r##"258 513 -1
b'\x01\x02' b'\x01\x00\x00\x00' b'\xff\xff'
bytearray(b'Abcd!') b'Abcd!' Abcd! 5
b'x' b'xy' 2 [b'a', b'b'] {b'q'} 3 122
294 ['0xf'] b'cba'
"##;
    assert_eq!(py(src).join("\n"), told.trim_end_matches('\n'));
}

#[cfg(unix)]
#[test]
fn the_library_takes_and_gives_bytes() {
    let src = r##"import hashlib, base64, json, subprocess, sys
print(hashlib.sha256(b"abc").hexdigest()[:12], hashlib.md5("x".encode()).hexdigest()[:12], hashlib.sha1(b"a").digest()[:3])
h = hashlib.sha256()
h.update(b"ab")
h.update(b"c")
print(h.hexdigest()[:12])
e = base64.b64encode(b"hi\xff")
print(e, e.decode(), base64.b64decode(e), base64.b64decode("aGk="), base64.urlsafe_b64encode(b"\xfb\xff"))
print(json.loads(b'{"a": [1]}'))
r = subprocess.run(["printf", "a\\nb"], capture_output=True)
print(r.stdout, r.stdout.decode().splitlines(), r.stderr)
print(subprocess.check_output(["printf", "x"]), subprocess.check_output(["printf", "x"], text=True))
print(subprocess.run(["cat"], input=b"in\xff", capture_output=True).stdout)
try:
    hashlib.md5("text")
except TypeError as e:
    print("TypeError", e)
"##;
    let told = r##"ba7816bf8f01 9dd4e461268c b'\x86\xf7\xe4'
ba7816bf8f01
b'aGn/' aGn/ b'hi\xff' b'hi' b'-_8='
{'a': [1]}
b'a\nb' ['a', 'b'] b''
b'x' x
b'in\xff'
TypeError Strings must be encoded before hashing
"##;
    assert_eq!(py(src).join("\n"), told.trim_end_matches('\n'));
}

#[test]
fn a_binary_file_gives_and_takes_bytes() {
    let src = r##"from pathlib import Path
import os, tempfile
d = tempfile.mkdtemp()
p = Path(d) / "f.bin"
print(p.write_bytes(b"\x00\xff\nrest\n"), p.read_bytes(), p.read_bytes()[:2] == b"\x00\xff")
with open(p, "rb") as f:
    data = f.read()
    print(data, f.read())
with open(p, "rb") as f:
    print(f.readline(), [line for line in f])
with open(p, "wb") as f:
    f.write(b"new\xfe")
with open(p, "ab") as f:
    f.write(b"!")
print(p.read_bytes(), os.path.getsize(p))
with open(p, "w") as f:
    f.write("")
with open(p, "rb") as f:
    print(f.read(), f.readline())
try:
    with open(p, "wb") as f:
        f.write("text")
except TypeError as e:
    print(e)
with open(p) as f:
    print(repr(f.read()))
"##;
    let told = r##"8 b'\x00\xff\nrest\n' True
b'\x00\xff\nrest\n' b''
b'\x00\xff\n' [b'rest\n']
b'new\xfe!' 5
b'' b''
a bytes-like object is required, not 'str'
''
"##;
    assert_eq!(py(src).join("\n"), told.trim_end_matches('\n'));
}

#[test]
fn in_a_program_of_ahsare_s_encode_still_gives_a_text() {
    let i = AhsareInterpreter::from_source("s = \"ab\"\nprint(s.encode())\n").expect("it runs");
    assert_eq!(i.logs, ["ab"]);
}

#[test]
fn a_running_digest_and_its_faults() {
    let src = "import hashlib\nh = hashlib.sha256(b'ab')\nh.update(b'cd')\nprint(h.hexdigest() == hashlib.sha256(b'abcd').hexdigest(), h.digest()[:2], len(h.digest()))\ntry:\n    hashlib.new('nope', b'x').hexdigest()\nexcept Exception as e:\n    print(type(e).__name__)\na = bytearray(b'a')\nb = a\na.extend([66, 67])\nprint(b)\n";
    assert_eq!(
        py(src),
        ["True b'\\x88\\xd4' 32", "ValueError", "bytearray(b'aBC')"]
    );
}

#[test]
fn numbers_past_64_bits_go_to_bytes_and_back() {
    assert_eq!(
        py("n = 2 ** 100 + 5\nb = n.to_bytes(13, 'big')\nprint(b, int.from_bytes(b, 'big') == n)\ntry:\n    n.to_bytes(4, 'big')\nexcept OverflowError as e:\n    print(e)\n"),
        ["b'\\x10\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x05' True", "int too big to convert"]
    );
}

#[test]
fn an_empty_tuple_in_a_file_of_nothing_else() {
    let src = r##"x = ()
print(type(x), len(x), [()], repr(()))
"##;
    let told = r##"<class 'tuple'> 0 [()] ()
"##;
    assert_eq!(py(src).join("\n"), told.trim_end_matches('\n'));
}

#[test]
fn what_was_different_without_a_word() {
    let src = r##"class Money:
    def __init__(self, n):
        self.n = n
    def __str__(self):
        return "M"
    def __format__(self, spec):
        return "<" + spec + ">" + str(self.n)
m = Money(5)
print(m, f"{m}", f"{m:>8}", format(m, "x"), str(m), f"{3:>4}|{2.5}|{'a'}|{[1]}|{m!s}|{5!s:4}|{m!s:>3}|{str(m)}")
for key in ("k", 5, "it's", "a\nb"):
    try:
        {}[key]
    except KeyError as e:
        print(e.args, repr(e), e.args[0] == key)
try:
    raise ValueError("'q'")
except ValueError as e:
    print(e.args)
print(range(3), range(1, 4), range(0, 9, 2), str(range(2)), f"{range(5)}", list(range(3)))
print(type(int), type(()), type(3))
print("Straße".casefold(), "ΟΔΟΣ".casefold(), "ıİI".casefold() == "ıi̇i", "ŉẞ".casefold(), "Abc1".casefold())
def show(list):
    print(type(list))
show([1])
b = b"abcdef"
print(b[::2], b[::-2], b[4:0:-1], bytearray(b)[::3])
"##;
    let told = r##"M <>5 <>8>5 <x>5 M    3|2.5|a|[1]|M|5   |  M|M
('k',) KeyError('k') True
(5,) KeyError(5) True
("it's",) KeyError("it's") True
('a\nb',) KeyError('a\nb') True
("'q'",)
range(0, 3) range(1, 4) range(0, 9, 2) range(0, 2) range(0, 5) [0, 1, 2]
<class 'type'> <class 'tuple'> <class 'int'>
strasse οδοσ True ʼnss abc1
<class 'list'>
b'ace' b'fdb' b'edcb' bytearray(b'ad')
"##;
    assert_eq!(py(src).join("\n"), told.trim_end_matches('\n'));
}
