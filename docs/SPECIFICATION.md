# Ahsare Language Specification (`0.4.0-alpha.1`, as implemented)

> **Türkçe Özet:** Bu belge dilin **bugün gerçekten çalışan** halini tarif eder; uzun vadeli tasarım [VISION.md](VISION.md) içindedir. Buradaki her `ahsare` kod bloğu test paketinde yorumlayıcıyla çalıştırılır ve çıktısı belgede yazanla karşılaştırılır; `ahsare-reject` blokları statik denetimde reddedilmelidir. Belge ile dil ayrışırsa CI kırılır. Her anahtar sözcüğün Türkçe karşılığı vardır ve ikisi aynı programda karışık kullanılabilir.

This document describes the language that `ahsare run` executes today. The long-term design (contracts, `T ! E` results, CRDT, studio, quantum types...) lives in [VISION.md](VISION.md) and is **not** implemented.

Every block marked `ahsare` below is executed by the test `specification_examples_run_as_documented` (`crates/ahsare-lang/src/tests.rs`): the lines after `# output:` must match the program's output exactly. Blocks marked `ahsare-reject` must fail the static check with the error kind named in their first comment.

## 1. Lexical structure

- Source is UTF-8. Identifiers start with a Unicode letter or `_` and continue with letters, digits or `_` (`toplam_fiyat`, `şehir`).
- Blocks are delimited by indentation after a `:` (like Python). A block may also be written on the same line: `if x > 0: print(x)`.
- `#` starts a comment. Statements on one line can be separated by `;`.
- Integer literals may use `_` separators (`1_000`). Float literals need digits on both sides of the point (`0.5`, not `.5`). There are no exponent literals.
- Strings use double quotes with the escapes `\n`, `\t`, `\r`, `\"`, `\\`, `\{` and `\}`. `{expr}` inside a string interpolates the expression; write `\{` for a literal brace. There is no `\u` escape: write the character itself.

```ahsare
let ad = "Ayşe"
print("Merhaba {ad}! \{süslü\}", len("şeker"), 1_000 + 1)
print(-7 / 2, -7 % 2)
# output:
# Merhaba Ayşe! {süslü} 5 1001
# -3 -1
```

Keywords (English / Turkish):

| English | Turkish | English | Turkish |
|---|---|---|---|
| `fn` | `işlev` | `return` | `döndür` |
| `let` | `tanım` | `model` | `yapı` |
| `var` | `değişken` | `uses` | `yetki` |
| `if` / `elif` / `else` | `eğer` / — / `değilse` | `secret` | `gizli` |
| `while` | `döngü` | `true` / `false` | `doğru` / `yanlış` |
| `for` ... `in` | `için` ... `içinde` | `and` / `or` / `not` | `ve` / `veya` / `değil` |
| `print` / `println` | `yaz` | `sync` | `eşzamanlı` |
| `view` / `route` | `ekran` / `rota` | | |

`try`/`dene`, `except`/`yakala` and `raise`/`fırlat` are contextual: they act as keywords only in statement position (`try:`, `raise expr`), so existing programs that use them as names keep working.

## 2. Values and types

| Type | Literal / constructor | Notes |
|---|---|---|
| `Int` | `42`, `-7`, `1_000` | 64-bit signed; overflow is a runtime error, never wraps. |
| `Float` | `3.14` | IEEE-754 double. |
| `Bool` | `true`, `doğru` | |
| `String` | `"metin"` | Immutable, UTF-8; `len` counts characters. |
| `List` | `[1, 2, 3]` | Value semantics (copy on assignment). |
| `Map` | `{"a": 1}` | String keys, insertion-ordered. |
| model | `Point(x: 1, y: 2)` or `Point(1, 2)` | User-declared record, value semantics. |
| quantity | `5.0 Meter`, `20 USD` | Number with a physical/currency unit (section 6). |
| `secret(T)` | `secret("token")` | Value that may not reach observable sinks (section 7). |
| `Unit` | — | Result of statements and functions without `return`. |

Type annotations are optional (`let n: Int = 3`, `fn f(x: Int) -> Int`). When present they are checked statically; when absent the value is checked at run time.

```ahsare
let n: Int = 7
let xs = [1, 2, 3]
var ys = xs
ys.push(4)
print(len(xs), len(ys))
print("n = {n}, half = {n / 2}, float half = {float(n) / 2.0}")
# output:
# 3 4
# n = 7, half = 3, float half = 3.5
```

Integer `/` truncates toward zero and `%` keeps the sign of the dividend. Division by zero, integer overflow, out-of-range indexes and missing map keys are runtime errors.

## 3. Statements

- `let name = expr` declares a binding in the current block; `var` declares a mutable one (both may be reassigned with `=`; `var` documents intent). Several names can be bound at once: `let a, b = 1, 2`.
- `name = expr`, `name += expr`, `name -= expr`, `xs[i] = v`, `m["k"] = v`, `p.field = v`.
- `if cond:` / `elif cond:` / `else:`; `while cond:`; `for x in iterable:` over lists, strings (characters), maps (keys) and ranges `a..b` (end exclusive). `for k, v in pairs:` unpacks two-element lists.
- `return expr` / `döndür expr`. A function body whose last statement is an expression returns that value.
- `print(a, b, ...)` / `yaz(...)` prints its arguments separated by spaces.

```ahsare
fn classify(n):
    if n % 15 == 0:
        return "FizzBuzz"
    elif n % 3 == 0:
        return "Fizz"
    elif n % 5 == 0:
        return "Buzz"
    return str(n)

var parts = []
for i in 1..16:
    parts.push(classify(i))
print(parts[14], parts[2], parts[4], len(parts))
# output:
# FizzBuzz Fizz Buzz 15
```

Turkish keywords give the same program:

```ahsare
işlev topla(liste):
    değişken t = 0
    için x içinde liste:
        t += x
    döndür t

yaz(topla([1, 2, 3, 4]))
# output:
# 10
```

## 4. Functions and models

Functions are declared at top level with `fn name(params) -> ReturnType:`. Parameters may carry types; recursion is allowed (the interpreter limits nesting depth and reports a runtime error instead of overflowing the stack). If the program defines `main` or `ana`, `ahsare run` calls it after the top-level statements.

Models are records with typed fields and optional defaults:

```ahsare
model Item:
    name: String
    price: Int
    qty: Int = 1

let cart = [Item("elma", 50, 3), Item(name: "ekmek", price: 225)]
var total = 0
for item in cart:
    total += item.price * item.qty
print("Toplam: {total}")
# output:
# Toplam: 375
```

## 5. Built-in functions and methods

Core: `abs`, `min`, `max`, `len`, `sum`, `sorted`, `reversed`, `int`, `float`, `str`, `gcd`, `lcm`, `counts`, `zip`, `enumerate`, `any`, `all`, `json_encode`, `json_decode`.
File access (needs `uses FS`, section 8): `file_read`, `file_write`. In-memory tables: `table_insert`, `table_all`, `table_count` (process-local, no capability needed; there is no database).
List methods: `push`/`append`, `pop`, `sort`, `reverse`, `len`, `contains`. Map methods: `keys`, `contains`, `len`. String methods: `upper`, `lower`, `trim`, `split`, `contains`, `len`.

`upper`/`lower` use full Unicode case mapping (`"ışık".upper()` is `IŞIK`, `"ΟΣ".lower()` is `ος`). `int("12")` and `float("2.5")` parse the whole string and fail on anything else. `json_decode` accepts RFC 8259 JSON only.

```ahsare
let words = "elma armut elma kiraz elma".split(" ")
let c = counts(words)
print(c["elma"], sorted(c.keys()))
print("ışık".upper(), json_encode({"a": [1, 2.5, true]}))
# output:
# 3 ["armut", "elma", "kiraz"]
# IŞIK {"a":[1,2.5,true]}
```

## 6. Units of measure

A number followed by a unit name is a quantity. Base units: `Meter` (`m`, `Metre`), `Kilogram` (`kg`), `Second` (`s`, `Saniye`), `Ampere` (`A`, `Amper`), `Kelvin` (`K`), `USD` (`Dolar`), `Byte` (`Bayt`). Units can be used as types (`fn f(d: Meter)`). Multiplication and division combine dimensions; `+`, `-` and comparisons require equal dimensions. Mismatches the checker can see are rejected before the program runs; the rest fail at run time.

```ahsare
fn speed(d: Meter, t: Second):
    return d / t

let v = speed(100.0 Meter, 20.0 Second)
let total = 12.5 USD + 35.0 USD
print(v, total)
# output:
# 5 Meter/Second 47.5 USD
```

```ahsare-reject
# dimension_mismatch
let a = 1.0 Meter
let b = 2.0 Second
print(a + b)
```

## 7. Secrets

`secret(expr)` / `gizli(expr)` wraps a value. Arithmetic on secrets produces secrets. `==` between two secrets is a constant-time comparison whose `Bool` result is public, so a password check can branch on it. Every other flow of a secret to an observable sink is rejected: printing, string interpolation, branching (`if`/`while`) on a secret, returning one from a route, `raise`, file and table writes. The static checker rejects these when the value's type is known (a `secret(...)` expression, an annotated variable or parameter); a secret reaching a sink through an unannotated function result is stopped at run time instead.

```ahsare
let token = secret("abc")
if token == secret("abc"):
    print("yetkili")
# output:
# yetkili
```

```ahsare-reject
# secret_leak
let token = secret("abc")
print("token: {token}")
```

## 8. Capabilities

Functions that touch the outside world declare it: `fn save(x) uses FS:` (Turkish: `yetki DOSYA`). Names: `NET`/`AĞ`, `FS`/`DOSYA`, `CLOCK`/`SAAT`, `DB`/`VERİTABANI` (plus reserved `ENCLAVE`, `ACCEL`, `QUANTUM`, `MESH`, which no built-in uses yet). A function must declare every capability its callees use; top-level code may use any.

```ahsare-reject
# capability
fn hostname():
    return file_read("/etc/hostname")
print(hostname())
```

## 9. Error handling

`try:` / `dene:` runs a block; if it raises a runtime error, the `except name:` / `yakala ad:` handler runs with the error message bound to `name` as a `String` (the name is optional). `raise expr` / `fırlat expr` raises a runtime error whose message is `expr` converted to text. Output printed before the error is kept. Secret leaks and capability violations are static errors and can never be caught.

```ahsare
fn parse_age(s):
    let n = int(s)
    if n < 0:
        raise "negatif yaş: " + s
    return n

for s in ["42", "-3", "abc"]:
    try:
        print(parse_age(s))
    except e:
        print("hata")
# output:
# 42
# hata
# hata
```

There is no exception type hierarchy and no `finally`. A runtime error inside a function called from the `try` body is caught too, and every value created up to the error is released (native binaries unwind with `setjmp`/`longjmp` and a root stack of live values; the sanitizer tests check that nothing leaks). `raise [1, 2]` is read as indexing a variable named `raise`; write `raise ([1, 2])` to raise a list literal.

## 10. Modules

`import "path"` / `al "path"` at column 0 loads another file. The path is relative to the importing file; `.ahs` is added when it has no extension. An imported module may contain only `fn` and `model` declarations (plus its own imports); each file is loaded once however often it is imported, so cycles are harmless. Errors in a module are reported with that module's file and line, by `run`, `build`, `check` and `check --json` alike.

There are three forms:

- **Plain:** `import "lib/geo"`. The module's names join the program's one shared namespace. A function or model declared in two such files is an error that names both places.
- **Namespaced:** `import "lib/geo" as geo` / `al "lib/geo" olarak geo`. The names stay in the module's own namespace and are written `geo.alan(...)`, `geo.Nokta(...)` and `p: geo.Nokta`. Two namespaced modules may declare the same names. The alias is reserved in the importing file: using `geo` other than as `geo.name` is an error.
- **Selective:** `import "lib/geo" (alan, Nokta)`. Only the listed names become usable, unqualified, in the importing file.

A module must be imported the same way (plain or namespaced) everywhere. Diagnostics show namespaced names as written (`geo.alan`). Names starting with `__ns` are reserved.

```text
# lib/geo.ahs
fn alan(w, h):
    return w * h

# main.ahs
import "lib/geo" as geo
print(geo.alan(3, 4))        # 12
```

### Packages

A package is a directory with an `ahsare.toml`:

```toml
[package]
name = "geo"
version = "0.1.0"
lib = "lib.ahs"          # what `import "@geo"` loads (default lib.ahs)

[dependencies]
sayi = { path = "../sayi", version = "0.2" }
```

- **Importing from a package:** `import "@sayi"` loads the dependency's `lib` file, and `import "@sayi/vektor"` its `vektor.ahs`. All three import forms work with package paths.
- **Resolving dependencies:** the dependency must be listed in the manifest nearest to the importing file, so each package resolves its own dependencies.
- **Local paths only:** only `path` dependencies exist; nothing is downloaded and there is no registry.
- **Version requirements:** a `version`, when given, must be compatible with the dependency's version. That means the same major version (the same minor for `0.x`) and not older.
- **The lock file:** `ahsare pkg lock` writes `ahsare.lock`, next to the program's manifest, with a BLAKE3 hash of every dependency's `.ahs` files and manifest; line endings do not count. While it exists, `run`, `build` and `check` refuse any package that changed since the lock was written, or that the lock does not list.

Imports work only for programs loaded from a file, not in the REPL.

## 11. Views and routes

`view Name:` / `ekran Ad:` declares a text UI (title, text, badge, button blocks) that `ahsare run` renders and updates with hot reload; `route "/path":` / `rota` declares an HTTP-style handler used by the interpreter's route dispatch. Both are interpreter-only features.

## 12. Tooling contract

- `ahsare run file.ahs` — interpreter; supports everything in this document.
- `ahsare run --jit file.ahs` — Cranelift JIT for integer/bool programs (functions, recursion, `if`/`while`/`for`, arithmetic, `print`). Output, errors and limits match the interpreter, which runs anything outside that subset after a one-line note on stderr.
- `ahsare build file.ahs -o out` — native binary through C99 and `clang -O3`. Integer/bool programs use a typed backend; others use a small reference-counted C runtime. Not supported natively: secrets, file and table built-ins, tensors, views/routes. CI runs every benchmark task through both and requires identical output.
- `ahsare check file.ahs [--json]` — static check without running the program. `--json` prints a versioned report (`report_version`, `ok`, `diagnostics[]` with `kind`, `line`, `message`, `help`, `declarations`, `native_build.supported`/`reason`) for editors and AI agents.
- `ahsare fmt`, `ahsare trace`, `ahsare repl` — formatter, execution tracer, interactive shell.
- `ahsare pkg init [dir]`, `pkg add <name> --path <dir> [--version V]`, `pkg tree`, `pkg lock` — package manifest, local dependencies, dependency tree, lock file (§10).

## 13. Not implemented

A package registry (only local path dependencies exist), generics, closures/lambdas, user-defined methods, `finally`, integer exponent operators, a standard I/O library beyond the built-ins above, concurrency, and everything in [VISION.md](VISION.md).
