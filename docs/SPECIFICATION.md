# Ahsare Language Specification (`0.4.0-alpha.14`, as implemented)

> **Türkçe Özet:** Bu belge dilin **bugün gerçekten çalışan** halini tarif eder; uzun vadeli tasarım [VISION.md](VISION.md) içindedir. Buradaki her `ahsare` kod bloğu test paketinde yorumlayıcıyla çalıştırılır ve çıktısı belgede yazanla karşılaştırılır; `ahsare-reject` blokları statik denetimde reddedilmelidir. Belge ile dil ayrışırsa CI kırılır. Her anahtar sözcüğün Türkçe karşılığı vardır ve ikisi aynı programda karışık kullanılabilir.

This document describes the language that `ahsare run` executes today. The long-term design (`T ! E` results, CRDT, studio, quantum types...) lives in [VISION.md](VISION.md) and is **not** implemented; contract lines and their proofs are (sections 4 and 12).

Python's spellings (`def`, `True` / `None`, f-strings, `range`, `lambda`, `class`, default and keyword arguments, `with open(..)`, several `except` lines) and files named `.py` are read by the front end as the forms this document describes, before any engine sees the program. What each becomes is described in [DESIGN_V21.md](DESIGN_V21.md), [DESIGN_V22.md](DESIGN_V22.md), [DESIGN_V24.md](DESIGN_V24.md), [DESIGN_V25.md](DESIGN_V25.md), [DESIGN_V26.md](DESIGN_V26.md), [DESIGN_V28.md](DESIGN_V28.md) and [DESIGN_V30.md](DESIGN_V30.md), and the one-page list is in [QUICK_REFERENCE.md](QUICK_REFERENCE.md).

Every block marked `ahsare` below is executed by the test `specification_examples_run_as_documented` (`crates/ahsare-lang/src/tests.rs`): the lines after `# output:` must match the program's output exactly. Blocks marked `ahsare-reject` must fail the static check with the error kind named in their first comment.

## 1. Lexical structure

- Source is UTF-8. Identifiers start with a Unicode letter or `_` and continue with letters, digits or `_` (`toplam_fiyat`, `şehir`).
- Blocks are delimited by indentation after a `:` (like Python). A block may also be written on the same line: `if x > 0: print(x)`.
- `#` starts a comment, and so does `//`, except after a value when what follows reads as the rest of an expression over names the program binds: then it is Python's floor division (`7 // 2` is `3`, `-7 // 2` is `-4`). `x = 5 // five` keeps the comment, and `check` warns about it (`comment_after_value`). Statements on one line can be separated by `;`.
- `model`, `view` and `route` (and their Turkish spellings, and `page` / `sayfa`) open a declaration only as the first word of a line with the declared name (or a page's title) after them. Everywhere else they are ordinary names: `page = 1`, `model = load()`, `fn show(view):`.
- Integer literals may use `_` separators (`1_000`). Float literals need digits on both sides of the point (`0.5`, not `.5`). A literal with an exponent is a Float: `1e3`, `2.5e-3`.
- Strings use double quotes with the escapes `\n`, `\t`, `\r`, `\"`, `\\`, `\{` and `\}`. `{expr}` inside a string interpolates the expression; write `\{` for a literal brace. `{expr:format}` also says how the value is written (`{price:.2f}`, `{name:>10}`; section 5). There is no `\u` escape: write the character itself.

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

`try`/`dene`, `except`/`yakala` and `raise`/`fırlat` are contextual: they act as keywords only in statement position (`try:`, `raise expr`), so existing programs that use them as names keep working. So are `break`/`kır`, `continue`/`devam` and `pass`/`geç`, which are statements only when they stand alone, and the contract words of section 4: `requires`/`gerektirir`, `ensures`/`sağlar` and `example`/`örnek` at the head of a function, `result`/`sonuç` and `old`/`eski` inside an `ensures` line.

## 2. Values and types

| Type | Literal / constructor | Notes |
|---|---|---|
| `Int` | `42`, `-7`, `1_000` | 64-bit signed; overflow is a runtime error, never wraps. |
| `Float` | `3.14` | IEEE-754 double. |
| `Bool` | `true`, `doğru` | |
| `String` | `"metin"` | Immutable, UTF-8; `len` counts characters. |
| `List` | `[1, 2, 3]` | Value semantics (copy on assignment); a function changes the list it is given (section 4). |
| `Map` | `{"a": 1}` | Keys are strings, numbers, Bools or lists of these (`d[3]`, `d[(1, 2)]`); a map is walked in the order of its keys, numbers before strings. |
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

- `name = expr` declares `name` in the current block when no enclosing scope has it, and reassigns it otherwise. `let name = expr` / `var name = expr` declare explicitly (`var` documents intent). Several names can be bound at once: `a, b = 1, 2`.
  - **Names set on every way:** a name that every way of an `if` ... `else` (or of a `try` ... `except`) assigns belongs to the block around the statement, so it can be read after it. A way that always leaves (`return`, `raise`, `break`, `continue`) does not count. A name set on one way only, or without an `else`, still ends with its block; the unknown-name error then says to give it a first value before the block. `let name` inside a way keeps the name in that way.
- `name = expr`, `xs[i] = v`, `m["k"] = v`, `p.field = v`, and the compound forms `+=`, `-=`, `*=`, `/=`, `%=`.
- `if cond:` / `elif cond:` / `else:`; `while cond:`; `for x in iterable:` over lists, strings (characters), maps (keys) and ranges.
  - **Ranges:** `a..b` excludes the end; `a..=b` and `a to b` (`a ila b`) include it.
  - **Leaving early:** `break` / `kır` ends the nearest loop and `continue` / `devam` starts its next iteration. Outside a loop they are a parse error. Iterations a loop never ran do not count toward the loop limit.
  - **Empty blocks:** `pass` / `geç` alone on a line does nothing.
  - **Unpacking:** `for k, v in pairs:` unpacks two-element lists and walks a map as its `[key, value]` items.
  - **Nameless loops:** `for xs:` with no `name in` binds each element to `it`.
  - **Repetition:** `repeat n:` (`tekrarla n:`) runs its body `n` times.
  - **One-line bodies:** a block with a single statement may follow the `:` on the same line.
- `return expr` / `döndür expr`. A function body whose last statement is a call returns that call's value.
- **Conditions:** `if`, `while`, `a if c else b`, `where`, `not`, `and`, `or`, `all` and `any` accept any of these:
  - a Bool;
  - a number (true unless zero);
  - a String, List or Map (true unless empty).

  Other values used as a condition are an error.
- **Operators**, loosest first: `or`; `and`; the word `not`; the comparisons `==`, `!=`, `<`, `<=`, `>`, `>=`, `in`, `not in`; `+`, `-`; `*`, `/`, `%`, `@`; a sign or `!`; `**`.
  - The word `not` covers the comparison after it: `not a == b` is `not (a == b)` and `not x in xs` is `x not in xs`. The symbol `!` binds only to the value after it.
  - Ordering comparisons chain: `a < b <= c` is `a < b and b <= c` (in a `.py` file the middle may be a call too; it is worked out once). The middle operand is read twice, so it may hold names, literals, fields, indexes and operators but no call; a call there is a parse error that says to store it first.
  - `a ** b` is a power. It binds tighter than a sign on its left (`-2 ** 2` is `-4`) and groups to the right (`2 ** 3 ** 2` is `2 ** 9`). Two Ints give an exact Int, or the overflow error; a negative Int exponent is an error (write `2.0 ** -1`); a Float on either side gives a Float. That Float is the same on every engine and platform, for whole and fractional exponents alike (`x ** 1.5`), because it is computed only with operations IEEE 754 rounds exactly and never with the platform's `pow`. A negative Float base with a fractional exponent is an error.
- **Fallback:** `a else b` is `a`, or `b` when evaluating `a` stops with a value error: division or modulo by zero, a missing key, an index out of range, a failed conversion or parse, or an error the program raises. Arithmetic overflow, the execution limits (call depth, loop iterations, sizes), running out of memory and failed file operations are not value errors: they propagate unchanged, so a default value never hides them, and an outer `else` does not recover them either. The decision follows the error's kind, never its text: an error raised with `raise` is always a value error, whatever its message says or whatever language it is written in, and data inside a runtime message (a key, a path) cannot change it. `try`/`except` still catches every catchable error; an error re-raised from an `except` handler is the program's own.
- `print(a, b, ...)` / `yaz(...)` prints its arguments separated by spaces.
- **A line that is a value shows it.** These print their value:
  - a literal, template, arithmetic or conditional expression;
  - a field;
  - a call of a built-in function or non-mutating method (`xs.sorted`, `json_encode(m)`);
  - a call of a value function: one that returns a value (`f(x) = ...`, or a block with `return value`) and prints nothing itself. The rule follows the function's behaviour, not the shape of its body, so rewriting `f(x) = x + 1` as a block with a local variable prints the same. It is decided before the program runs: a function with a `print` anywhere in it, or calling one that prints, is a procedure even if that branch never runs. Write `print(f(x))` to show a value whatever the function contains.

  These run without printing:
  - a call of a procedure: a function with no `return value`, or one that prints (its result, such as a status code, is not shown);
  - `print`;
  - an effect such as `file_write` or `file_read` (write `print(file_read(p))` to show a file);
  - a list mutation such as `xs.push(1)`.

  `route` and `view` bodies are not affected; their last value is the response.

```ahsare
xs = [3, 1, 2]
"sorted: {xs.sorted}"
xs.len
for 1 to 3: it * 10
repeat 2: "tick"
1 to 10 where it.even
for k, v in {"b": 2, "a": 1}: "{k}={v}"
# output:
# sorted: [1, 2, 3]
# 3
# 10
# 20
# 30
# tick
# tick
# [2, 4, 6, 8, 10]
# a=1
# b=2
```

```ahsare
found = -1
for i in 0..=1000:
    if i % 2 == 0: continue
    if i * i > 200:
        found = i
        break
n = 3
n *= 4
n %= 7
print(found, n, 2 ** 10, -2 ** 2, 2 ** 3 ** 2, 2.0 ** -1, 1e3)
print(1 < n <= 5, not n == 5, not n in [1, 2], !true or n != 5)
# output:
# 15 5 1024 -4 512 0.5 1000
# true false true false
```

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

**The script's names.** A function can read every name the script binds at its top level, whether the binding is written before or after the function. Inside a function:

- `name += expr` (and `-=`, `*=`, `/=`, `%=`), `name[i] = v`, `name.field = v` and mutating methods such as `name.push(v)` update the script's variable;
- a plain `name = expr` makes a local variable, unless the script declared the name with `let` or `var`, in which case it assigns the script's variable;
- `count = count + 1`, where `count` is only the script's and was not declared with `let` or `var`, is a check error: it would read the script's value and then make a local. Write `count += 1`.

A function that is called before the script reaches the binding it reads fails with the unknown-name error. The JIT and the typed C backend leave programs whose functions use script names to the interpreter and the dynamic C runtime.

```ahsare
total = 0
seen = []
var limit = 2
fn add(n):
    total += n
    seen.push(n)
    limit = limit * 2
    scratch = n * 100
add(3)
add(4)
print(total, seen, limit)
# output:
# 7 [3, 4] 8
```

**Arguments.** A function that changes a list, map or record it was given changes the caller's: `xs.push(v)`, `xs[i] = v`, `m[k] = v`, `p.field = v`, a block method, or passing the parameter on to a function that does one of these. The argument may be a variable, an element or a field (`fill(grid[0], 3)`, `stock(shop.bag, 1)`). Nothing else changed:

- `b = a` still gives `b` a value of its own. A loop over a variable, element or field that changes its loop variable (`for row in grid: row[0] = v`, `for p in ps: p.x = v`, `for ps where it.x > 9: it.x = 0`) changes the element; one that gives it a new value (`for x in xs: x = 0`), or goes over anything else (`for x in xs by it`), does not;
- a function that only reads its arguments, or gives its parameter a new value (`xs = []`, `xs += [1]`), leaves the caller's variable as it is. After such an assignment the parameter is the function's own name: the caller keeps what the variable held at that moment;
- numbers, strings and Bools are never changed through a parameter.

A parameter is not a second name of the variable: the function works on the value and the variable gets it back when the call ends, also when the call ends with an error. So one variable cannot be changed in two ways during one call. Passing the same variable for two parameters the function changes, or changing a script variable by its own name while it is also being changed as an argument, stops with ``error: `xs` was changed in two ways during the call of `f` ...``. The dynamic C runtime follows the same rules; the JIT and the typed C backend do not compile lists and leave these programs to the other two engines.

```ahsare
fn fill(xs, n):
    for i in 0..n:
        xs.push(i * i)

fn mark(grid, r, c):
    grid[r][c] = "x"

fn count(seen, word):
    seen[word] = (seen[word] else 0) + 1

squares = []
fill(squares, 4)
grid = [[".", "."], [".", "."]]
mark(grid, 1, 0)
fill(grid[0], 1)
seen = {}
for w in ["a", "b", "a"]: count(seen, w)
other = squares
other.push(99)
print(squares, grid, seen, other.len)
# output:
# [0, 1, 4, 9] [[".", ".", 0], ["x", "."]] {"a": 2, "b": 1} 5
```

```ahsare-reject
# semantic
count = 0
fn bump():
    count = count + 1
bump()
```

`fn` may be left out: `square(n) = n * n` and `hanoi(n, a, b):` declare functions too (a call is never followed by `=`, `:` or `->`). `fn name(params) = expr` returns `expr`. A case list follows a trailing `=`: each line is `value if condition`, the first true line wins, and the last line, without `if`, is the default.

```ahsare
fn factorial(n) = 1 if n <= 1 else n * factorial(n - 1)

fn grade(score) =
    "A" if score >= 90
    "B" if score >= 80
    "F"

for [95, 85, 40]: "{it}: {grade(it)}"
factorial(10)
# output:
# 95: A
# 85: B
# 40: F
# 3628800
```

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

`model Name(a, b, c)` declares a record on one line. Either form may be followed by a block of methods:
- **Fields:** a method sees the fields as plain names.
- **Block methods** (`fn name(params):`) update the record. `acc.deposit(50)` on its own line stores the updated record back into `acc`, which may also be a field or an element. A block method cannot return a value or be used inside an expression.
- **Value methods** (`fn name(params) = expr`) compute a value. Without arguments they can be called without parentheses: `acc.rich`.
- **Same name in several models:** the method is chosen by the record's model, `type(x)`. It must take the same parameters, and be of the same kind, in every model that declares it.

```ahsare
model Account(owner, balance):
    fn deposit(amount):
        balance += amount
        "{owner}: {balance}"

    fn rich() = balance > 120

model Square(side):
    fn rich() = side > 10

acc = Account("Ayse", 100)
acc.deposit(50)
acc.rich
for [acc, Square(3)]: "{type(it)} {it.rich}"
# output:
# Ayse: 150
# true
# Account true
# Square false
```

### Contract lines

A block function may start with lines that say what it needs and what it gives back. They stand at the head of the body, before its first statement, one condition per line:

- `requires cond` / `gerektirir cond`: must hold when the function is called. It reads the parameters and the script's names.
- `ensures cond` / `sağlar cond`: must hold when the function returns, on every way out. `result` / `sonuç` is the returned value; `old(expr)` / `eski(expr)` is the value `expr` had when the function was entered (for a list, map or record the function changes).
- `example cond` / `örnek cond`: a call of the function with its expected answer. A normal run does not evaluate it; `ahsare test` does (§12). An `example` line may also stand at the top level of a file.

```ahsare
fn withdraw(balance: Int, amount: Int) -> Int:
    requires amount > 0
    requires amount <= balance
    ensures result == balance - amount
    example withdraw(100, 30) == 70
    return balance - amount

fn add_all(xs, extra):
    ensures len(xs) == old(len(xs)) + len(extra)
    for v in extra:
        xs.push(v)

print(withdraw(120, 20))
items = [1]
add_all(items, [2, 3])
print(items)
# output:
# 100
# [1, 2, 3]
```

A line that does not hold stops the program with a runtime error that names the function, the line as written, where it is written and the values it read:

```text
error: Requirement not met: `withdraw` requires amount <= balance (line 3); here amount = 500, balance = 120
  --> bank.ahs:12
```

- `Requirement not met` is the caller's fault: the diagnostic points at the line of the call. `Guarantee broken` is the function's own fault: the diagnostic points at the `return` it left through.
- Neither `try` nor `a else b` takes these errors: a broken contract is a mistake in the program, not a condition to recover from. (A function that wants to refuse bad input in a way the caller can handle uses `raise`.)
- A call whose arguments are all written out as literals is checked before the program runs, when the function has no `uses` clause and its `requires` lines read only its parameters and call only built-in functions. `ahsare check` and `ahsare run` report it at the line of the call and nothing is executed:

```ahsare-reject
# contract
fn withdraw(balance: Int, amount: Int) -> Int:
    requires amount <= balance
    return balance - amount

print("start")
print(withdraw(120, 500))
```

- The conditions are ordinary expressions and are evaluated on every call, so they cost what they compute: `requires len(xs) > 0` is cheap, `ensures result == sorted(xs)` sorts on every call. `ahsare run --no-contracts` and `ahsare build --no-contracts` leave every contract line out.
- A method of a model may carry `requires` and `ensures` lines (`self.field` in them reads the record). One-line functions (`f(x) = ...`) have no head and take none.
- The five words are not reserved. `requires`, `ensures` and `example` start a contract line only at the head of a function (or, for `example`, at the top level), and only when a condition follows the word; `requires = 3`, `example[0]`, `example in xs` and `print(result)` mean what they meant before. In a program that declares a function or a model named `requires`, `ensures` or `example`, that word is never a contract word. `result` and `old(...)` have their meaning only inside an `ensures` line; a parameter named `result` is hidden there. When the condition itself starts with a name that is also a word operator (`by`, `to`, `in`, `where`) followed by a value, write it in parentheses: `requires (by in [1, 2])`.

### Loop lines

The body of a `while` or `for` loop written on lines of its own may start with lines about the loop, before its first statement:

- `invariant cond` / `değişmez cond`: holds at the start of every pass and where the loop ends without `break`. In a `for i in a..b` loop it is read at the end with `i` one past the last pass (`a` when no pass ran); in a `for x in list` loop a line that names `x` is read at the start of each pass only.
- `decreases amount` / `azalır amount`: a whole number that is 0 or more at the start of every pass and smaller than at the start of the pass before. It is the reason the loop ends.

```ahsare
fn halvings(n: Int) -> Int:
    requires n >= 1
    count = 0
    while n > 1:
        invariant n >= 1 and count >= 0
        decreases n
        n = n / 2
        count += 1
    return count

halvings(1000)
# output:
# 9
```

- A loop line that does not hold stops the program like a broken contract line (`Invariant broken: the loop on line 4 keeps n >= 1 (line 5); here n = 0`, `Loop does not get closer to its end: ...`); neither `try` nor `a else b` takes it. `--no-contracts` leaves loop lines out too.
- The words are not reserved: `invariant`, `decreases`, `değişmez` and `azalır` start a loop line only as the first word of a line at the head of a loop body, and only when a condition follows; everywhere else they are names. Written anywhere else as a line (`invariant x > 0` after the loop's first statement) they are a parse error that says where such lines stand.
- `ahsare prove` (§12) proves contract and loop lines for every input. A line it proves is left out of the run-time checks by `ahsare run` and `ahsare build` (`--all-checks` keeps it): the line cannot fail, so the program behaves the same.
- A parameter or return type may name what a list holds: `xs: List[Int]`, `rows: List[List[Int]]`. The program runs as with `List`; `ahsare prove` reads the elements as whole numbers.

## 5. Built-in functions and methods

Core: `abs`, `min`, `max`, `round`, `floor`, `ceil`, `sqrt`, `pow`, `len`, `sum`, `sorted`, `reversed`, `int`, `float`, `str`, `gcd`, `lcm`, `counts`, `zip`, `enumerate`, `any`, `all`, `json_encode`, `json_decode`, `json_decode_exact`, `even`, `odd`, `digits`, `type`, `csv`, `matmul` (also written `a @ b`).

**Paren-less calls:** `x.name` without parentheses calls a one-argument built-in (`xs.len`, `xs.sum`, `n.digits`, `n.even`) or a zero-argument method (`text.upper`, `text.lines`, `text.split`, `m.keys`). A model field of the same name takes precedence everywhere in the program.

**Dot calls:** `x.f` and `x.f(a, b)` call `f(x)` and `f(x, a, b)` for any function of the program and for built-in functions (`12.gcd(18)`). The methods of lists, strings and maps keep their meaning, and a model field of the same name wins.

**Elementwise lists:** `-`, `*`, `/` and `%` between two lists of the same length work element by element. `+` concatenates and `list * n` repeats.

**Keys and columns:** on a map, `m.key` reads a key. On a list, `rows.field` reads that field of every element.

**Data built-ins:**
- `csv(text)` returns the rows after the header line, each as a map keyed by the header. Unquoted integer and decimal cells become numbers.
- Strings in single quotes take neither escapes nor interpolation, which suits pasted JSON.
- `xs where cond` (`olan`) keeps the elements for which `cond` holds, with the element bound to `it`.
- `xs by key` (`göre`) gives the elements in the order of `key`, with the element bound to `it`: `people by it.age`, `words by -it.len`, `rows by [it.team, -it.score]` (lists order element by element). Elements with equal keys keep their order. Keys must be all numbers, all strings, all Bools or all lists of those. `reversed(xs by key)` gives the opposite order.
- **Formats:** `"{value:format}"` and `fmt(value, format)` write a value in a set form. A format is `[[fill]side][0][width][.places f]`:
  - `.2f` writes a number with exactly that many decimal places (0 to 15), rounded as `round(x, places)` rounds, so halves go away from zero (`{2.5:.0f}` is `3`); `f` alone means six places;
  - a width fills the text up to that many characters; `<`, `>` and `^` put the value left, right or in the middle, and a character before the side is the filler (`{name:*^9}`). Without a side a number goes right and anything else left;
  - `0` before the width fills a number with zeros after its sign (`{n:05}`);
  - `d` asks for an Int and `s` changes nothing.
  - inside a string a format may take a part from a value: `"{name:>{width}}"`, `"{x:.{places}f}"`. Such a format is put together and checked when the line runs.

  A format the language does not know is an error that lists these forms; inside a string it is found when the program is read. A program's own function named `fmt` does not change `{value:format}`. The output is the same on every engine and platform.
Tools of the host (needs `uses TOOLS`, section 8): `tool("server.name", {"key": value})` calls a tool of an MCP server the run was started with (`ahsare run --tools <config.json>`) and gives its result as lists, maps, numbers and text; `tool("server.name")` passes no arguments. A failed call is a value error (`tool(..) else fallback`); a stop by the host (the call limit, a change that is not allowed or not in the approved plan) ends the run and neither `else` nor `try` takes it. Without a tools file every `tool` call stops the run. A line that is only a `tool(..)` call prints nothing. Only the interpreter runs `tool`: `ahsare build` refuses the program. A program's own function named `tool` takes the built-in's place. See [DESIGN_V13.md](DESIGN_V13.md).
File access (needs `uses FS`, section 8): `file_read`, `file_write`. In-memory tables: `table_insert`, `table_all`, `table_count` (process-local, no capability needed; there is no database).
List methods: `push`/`append`, `pop`, `insert`, `remove`, `sort`, `reverse`, `len`, `contains`, `count`. Map methods: `keys`, `contains`, `remove`, `len`. String methods: `upper`, `lower`, `trim`, `split`, `contains`, `count`, `len`. The Python names run too, among them `d.get(k)`, `d.items()`, `d.values()`, `d.update(m)`, `d.pop(k)`, `d.setdefault(k, v)`, `s.strip()`, `s.replace(a, b)` and `s.startswith(p)` ([QUICK_REFERENCE.md](QUICK_REFERENCE.md) lists them).

- **Taking out and putting in:** `xs.pop()` removes and gives the last element and `xs.pop(i)` the one at index `i` (negative indexes count from the end). `xs.insert(i, v)` puts `v` before index `i`; a position past either end is moved to that end. `xs.remove(v)` removes the first element equal to `v` and `m.remove(key)` removes a key; a value or key that is not there is a value error, so `xs.remove(v) else 0` ignores it.
- **Counting:** `xs.count(v)` is the number of elements equal to `v`; `text.count(part)` is the number of non-overlapping occurrences.
- **Slices:** `xs[a..b]`, `xs[a..=b]` and `xs[a to b]` are the same slices as `xs[a:b]`, on lists and strings; `xs[a:]` and `xs[:b]` leave an end open.
- **Numbers:** `round(x)` is the nearest Int, with halves away from zero (`round(2.5)` is `3`, `round(-2.5)` is `-3`); `round(x, places)` is a Float. `floor` and `ceil` give an Int. `sqrt` gives a Float and fails on a negative number. `pow(a, b)` is `a ** b`.

```ahsare
xs = [5, 6, 7, 8, 9]
print(xs[1..3], xs[0..=1], xs.pop(0), xs.pop(), xs)
xs.insert(0, 1)
xs.remove(7)
print(xs, xs.count(6), "abcabca".count("a"), xs.remove(42) else "absent")
m = {"a": 1, "b": 2}
m.remove("a")
print(m, round(2.5), round(-2.5), round(3.14159, 2), floor(-1.5), ceil(1.2), sqrt(2.25), pow(2, 5))
# output:
# [6, 7] [5, 6] 5 9 [6, 7, 8]
# [1, 6, 8] 1 3 absent
# {"b": 2} 3 -3 3.14 -2 2 1.5 32
```

`upper`/`lower` use full Unicode case mapping (`"ışık".upper()` is `IŞIK`, `"ΟΣ".lower()` is `ος`). `int("12")` and `float("2.5")` parse the whole string and fail on anything else. `json_decode` accepts RFC 8259 JSON only.

**Numbers in JSON** (the same in every engine; `json_numbers.rs` and the C runtime follow one written rule):

- `json_encode` writes a finite Float with the shortest digits that read back to the same double and always with a decimal point or an exponent, so it reads back as a Float at every magnitude: `1e16`, `1.5e-7`, `100.0`, `-0.0`. Integers stay integers. Plain notation is used while the number has at most 16 digits before the point and the exponent is above -5. Non-finite floats cannot be encoded.
- `json_decode` is approximate: an integer outside the 64-bit `Int` range becomes the nearest Float, a number that underflows becomes `0.0`, and a repeated key keeps its last value.
- Reading is one parser written twice (the interpreter's `json_numbers.rs` and the C runtime), so every engine accepts the same documents and refuses the others with the same message at the same byte: `JSON decoding failed at byte N` for text that is not JSON, `JSON number out of range at byte N` for a number beyond the Float range, and `JSON nesting too deep` past 128 levels (the last one cannot be caught).
- `json_decode_exact` is the exact profile: it refuses all three with a recoverable error naming the byte (`JSON integer out of Int range at byte N`, `JSON number underflows to zero at byte N`, ``Duplicate JSON key `k` at byte N``). Use it for ids, counters and money. Choosing the approximate reading is an explicit choice of `json_decode`.

```ahsare
factorial(n) = 1 if n <= 1 else n * factorial(n - 1)

model Item(price, qty)
cart = [Item(50,3), Item(120,2)]
"{5.factorial} {12.gcd(18)} {(cart.price * cart.qty).sum}"
for a, b in [[10,2],[5,0]]: "{a} / {b} = {a / b else "undefined"}"
n = 3
while n:
    n -= 1
"{n} {"full" if [1] else "empty"} {[10, 20] - [1, 2]}"
# output:
# 120 6 390
# 10 / 2 = 5
# 5 / 0 = undefined
# 0 full [9, 18]
```

```ahsare
rows = csv("name,qty\napple,3\npear,5")
for rows: "{it.name}: {it.qty}"
"total: {rows.qty.sum}"
json_decode('{"users": [{"age": 30}, {"age": 25}]}').users.age
[[1, 2], [3, 4]] @ [[5, 6], [7, 8]]
"{12345.digits.sum} {"Ahsare".upper} {7.odd}"
# output:
# apple: 3
# pear: 5
# total: 8
# [30, 25]
# [[19, 22], [43, 50]]
# 15 AHSARE true
```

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

Functions that touch the outside world declare it: `fn save(x) uses FS:` (Turkish: `yetki DOSYA`). Names: `NET`/`AĞ`, `FS`/`DOSYA`, `TOOLS`/`ARAÇLAR` (the built-in `tool`), `CLOCK`/`SAAT`, `DB`/`VERİTABANI` (plus reserved `ENCLAVE`, `ACCEL`, `QUANTUM`, `MESH`, which no built-in uses yet). A function must declare every capability its callees use; top-level code may use any.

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

A broken contract line (§4, `Requirement not met` and `Guarantee broken`) is not taken by `try` or by `else`, like the limit errors.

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

- `ahsare run file.ahs` — interpreter; supports everything in this document. An uncaught error prints `error: message`, then `--> file:line` and the source line (the interpreter and the JIT; a native binary prints the `error:` line only), and a `= help:` line when the mistake has a known Ahsare spelling. After those lines the interpreter adds what it recorded on the error's way out (docs/DESIGN_V11.md): `= here:` with the value of every name on the failing line, of the `for` variables around it and of the parameters of its function (a secret shows as `<secret>`, a long value is cut and says its length); one `= called from line N:` line per call that led there, with the values of that line (deep recursion keeps the innermost calls and the outermost, and counts the rest); and a `= fix:` line when the values and the program text say what to change (the closest key a map has, the valid indexes, the fields of a model, the declared parameters, the function that ended without `return` when a value is `()`). The message itself, which `except e` receives, is unchanged. `AHSARE_PLAIN_ERRORS=1` prints the diagnostic without these lines. `ahsare run --caught file.ahs` also prints, on stderr and after the program's output, the report of each runtime error a `try` block took that the program did not raise itself (at most 12; `a else b` is not reported); the output and the exit status stay the same.
- `ahsare run --no-contracts file.ahs` — the same without the contract lines of §4 (`ahsare build --no-contracts` for a native binary).
- `ahsare test file.ahs [--json] [--seed N] [--calls N] [--steps N]` — checks the contract lines of a program by calling its functions; exit status 0 exactly when nothing failed.
  - The program is started without output: its top-level statements run once, its entry function (`main`) is not called.
  - Every `example` line is evaluated. One that does not hold is reported with both sides of its comparison (`left`, `right`), or with the error that stopped it.
  - For every function with a `requires` or `ensures` line (methods excepted) the command looks for a **counterexample**: an input that meets every `requires` line and still breaks an `ensures` line (`kind: "guarantee"`), breaks a `requires` line of a function it calls (`"requirement"`) or stops with a runtime error (`"error"`). Input is made up from the parameter types (`Int`, `Float`, `Bool`, `String`, `List`, `Map`) and from the literal arguments the program itself passes to the function: edge values first (0, 1, -1, the empty text, the empty list, a list with one element, with a repeat, in falling order), then random ones from a fixed seed. An input that does not meet the `requires` lines is not called and is counted. A found input is cut down to a smaller one that still fails, and printed as a call that can be pasted into the program: `median([])`.
  - A function's own `raise` is an answer, not a failure. A call stopped by the step budget (`--steps`, 200000 function entries and loop passes by default) or by a limit of the language is too large for a test call and is left out; a function none of whose calls came to an end is reported as failed.
  - A function is skipped, with the reason, when it has a `uses` clause (the test never touches files), when a parameter is a record, a quantity or a secret, when a parameter has no type and no call in the program shows one, or when no made-up input met its `requires` lines.
  - The same seed makes the same calls (`--seed`, 1 by default; `--calls`, 300 per function by default). No counterexample after those calls is evidence, not proof.
  - `--json` prints one record (`kind: "test"`, `test_report_version` 1): `ok`, `seed`, the counts `failed`, `passed`, `skipped`, `examples[]` (`line`, `text`, `function`, `ok`, `left`, `right`, `error`) and `functions[]` (`name`, `line`, `status` of `ok`, `failed` or `skipped`, `calls`, `inputs_not_meeting_requires`, `raised`, `too_large_to_finish`, `counterexample` with `call`, `kind`, `message`, `line` and `note`, and `reason` when skipped); `file` on a line that belongs to an imported file.
- `ahsare prove file.ahs [--json] [--strict] [--faults] [--fix] [--seed N] [--calls N] [--steps N]` — settles the contract lines (§4) and loop lines of every function for every input; exit status 0 exactly when nothing failed (`--strict`: and nothing is open). See [DESIGN_V15.md](DESIGN_V15.md).
  - Each function with `requires` / `ensures` lines or loop lines gets one verdict. **proved**: every `ensures`, `invariant` and `decreases` line of the function holds for every input of the declared parameter types that meets its `requires` lines. **failed**: an input was found, the program was run on it, and it broke a line or stopped the function; it is printed as a call. **open**: neither. An open function is then called with made-up input as `ahsare test` does.
  - A `while` loop with no `decreases` line is reported as ending (``the `while` loop on line N ends: `amount` is 0 or more and smaller after every pass``; `loops_end` in the JSON record) when an amount read off its condition shows it: for each part of an `and`, `hi - lo` for `lo < hi` (and `hi < lo` read the other way), `hi - lo + 1` for `lo <= hi`, both differences for `!=`, the first that is 0 or more where a pass starts and smaller where every pass that goes on ends. Nothing is said of a loop for which none does.
  - A proved function may also be reported as free of errors (`no such input stops it with an error`): no index, division, `pop`, call or line of the function can fail for such input. `(unless a number leaves 64 bits)` is added when overflow could not be ruled out. The limits of the execution profile are outside both claims.
  - The analysis reads `Int`, `Bool`, `List[Int]` and `List`, arithmetic with `+ - *`, division and remainder by a constant exactly, comparisons, `and`/`or`/`not`, `if`, loops, `len`, `abs`, `min`, `max`, indexing, `push`/`pop`, calls (a function with contract lines is read by its lines, a small one without them is followed) and `try` / `a else b`. Anything else is an unknown value: lines that depend on it stay open, they are never reported as proved.
  - In a `requires`, `ensures` or `invariant` line, `all([cond for x in xs])`, `all([cond for j in a..b])`, `any([..])` over the same and `xs == xs.sorted` (either way round) are read as statements about every element (`any`: about at least one), for lists of whole numbers. `cond` may read literals, names, `+ - *`, comparisons, `and`/`or`/`not`, `a if c else b`, `xs[index]`, `len(xs)`, `abs`, `min`, `max` and another `all([..])` or `any([..])`; with anything else the line stays open. Such a line is proved only together with the fact that it can be read at every position it speaks of (no index outside its list, no number outside 64 bits). What is known of every element follows a list through `xs[i] = v`, `push` and `pop`. An empty list literal that a loop only pushes whole numbers to is read as a list of whole numbers. See [DESIGN_V23.md](DESIGN_V23.md).
  - `sorted(a) == sorted(b)` (`a.sorted == b.sorted`) in such a line, for two lists, is read as "the same elements, each as many times": every value is counted as often in one as in the other. Counts follow a list through `xs[i] = v`, `push`, `pop()`, `sort()`, `reverse()`, `copy()` and the places where the paths of an `if` meet. A loop that changes a list only by storing at an index is tried with "the list holds the elements it had before the loop" as a loop fact, kept where every pass keeps it. See [DESIGN_V32.md](DESIGN_V32.md).
  - A proof reads a parameter as the type it declares. Types are not enforced when a program runs, so the run-time checks of proved lines are left out only in a program in which every call the analysis sees passes values of the declared types, and only for lines whose own arithmetic cannot overflow.
  - `--json` prints one record (`kind: "prove"`, `prove_report_version` 1): `ok`, `seed`, the counts `proved`, `failed`, `open`, `examples[]` as in the test report, and `functions[]` (`name`, `line`, `status`, `for_every`, `lines[]` with `kind`, `text`, `line`, `status`, `no_error`, `numbers_in_range`, `counterexample`, `test_calls`, `reason`, `hints`).
  - `--faults` plants faults in every function that is proved (and whose `requires` lines some input can meet): one comparison turned into its neighbour (`<` and `<=`, `>` and `>=`, `==` and `!=`), `+` and `-` exchanged, `and` and `or` exchanged, a whole-number literal raised by one, `+=` and `-=` exchanged, or a statement that only changes something left out; one at a time, at most 40 per function, never in a contract or loop line. A fault is noticed by a line when the changed function is no longer proved with the same claims. Otherwise it is noticed by an `example` line when one that calls the function holds as written and not with the change; otherwise up to 400 made-up calls (the same seed, the same calls) are given to both bodies and the first on which they differ is reported, with the result or the list argument that differs. The report adds a `faults` line per proved function and, with `--json`, `faults` (`planted`, `noticed`, `noticed_by_example`, `not_noticed[]` with `line`, `change`, `tried`, `witness`). Faults do not change the exit status. See [DESIGN_V20.md](DESIGN_V20.md).
  - A fault that is not noticed and whose witness differs in the returned value comes with the `example` line that notices it (`add: example count_positive([0]) == 0`; `example` in the JSON record): the call of the witness with what the function as written returns. `--fix` (which implies `--faults`) writes these lines into the given file, after the contract lines at the head of each function and in the function's own spelling (`example` / `örnek`), at most six per function, never into an imported file; it then proves the file again, takes out any added line that does not hold, and reports on the file as it is. Where the new text would not load, the file is left as it was. The JSON record lists them as `examples_added`. A second pass adds nothing.
  - A proved function whose `requires` lines cannot all hold for any input is reported with `but no input meets the `requires` lines together` (`no_input: true`).
- `ahsare skill [language|proving|errors]` — prints the skill page for models that write Ahsare, or one of its reference pages; `ahsare skill --install <dir>` writes them to `<dir>/ahsare/SKILL.md` and `<dir>/ahsare/references/`.
- `ahsare run --all-checks file.ahs` — also checks the lines `ahsare prove` proves (`ahsare build --all-checks` for a native binary).
- `ahsare guide` — prints the one-page reference, [QUICK_REFERENCE.md](QUICK_REFERENCE.md).
- `ahsare run --jit file.ahs` — Cranelift JIT for integer/bool programs (functions, recursion, `if`/`while`/`for`, arithmetic, `print`). Output, errors and limits match the interpreter, which runs anything outside that subset after a one-line note on stderr. Every `--jit` run first prints one machine-readable stderr line, `ahsare: backend requested=jit actual=jit|interpreter compile_us=N reason="..."`; `--require-jit` fails instead of falling back. `--no-return-value` leaves out the `Return value: ...` line, so stdout is exactly the program's output.
- `ahsare profile` — the execution limits every engine enforces (below).
- `ahsare build file.ahs -o out` — native binary through C99 and `clang -O3`. Integer/bool programs use a typed backend; others, and every program with contract or loop lines that are not all proved, use a small reference-counted C runtime (`--jit` leaves a program with contract lines to the interpreter). Not supported natively: secrets, file and table built-ins, tensors, views/routes. CI runs every benchmark task through both and requires identical output.
- `ahsare check file.ahs [--json]` — static check without running the program. `--json` prints a versioned report (`report_version` 6, `kind: "snapshot"`) for editors and AI agents:
  - `ok`, `counts` (`errors`, `warnings`), and `diagnostics[]` with `id`, `severity` (`error` or `warning`), `phase` (`parse`, `check` or `lint`), `symbol` (the enclosing function, `route <path>` or `<top>`), `kind`, `line`, `message` and `help`;
  - each `id` names one instance: kind, file, symbol and message, not the line, so it survives code moving; the same diagnostic repeated in one symbol gets `-2`, `-3`, ... in line order. Paths enter the id relative to the entry file's directory, so `main.ahs`, `proj/main.ahs`, an absolute path and the MCP tool give the same ids;
  - up to three independent errors (`--max-errors N`); after an error the failing statement is set aside and the rest is checked. An error that only follows from it (a name it would have defined, used later in the same block) is counted in `suppressed`; the same name in another block or function is reported;
  - what was checked: `completed_phases`, `truncated` (more independent errors exist than were listed) and `complete` (every phase ran to the end and nothing was cut);
  - warnings that never fail the check, reported with or without errors (the text mode of `ahsare check` prints them too, as `warning:` lines): `missing_return` (a function that returns a value on one path and can reach its end on another, where a call gives `()`), `value_not_returned` (a function without `return value` whose call is used as a value; its last line, when that is a value, prints instead of returning), `local_hides_script_name` (`name = value` in a function that read the script's `name` before: the assignment makes a local), `call_result_printed` (a line that is only a call of a function which returns a value and changes what it is given: the result is printed; `_ = f(x)` calls without printing), `shadowed_it` (a nameless loop inside another one), `unused_assignment` (a name assigned and never read while a name one edit away is read) and `comment_after_value` (`total // count`, where `//` starts a comment and the division a Python reader sees is never done);
  - `help` names the Ahsare spelling when the error comes from a habit the language does not take: braces around a block, `x++`, `null`, `.length` and `.size()`, `elif` variants, `function`, `*args`, `nonlocal`, `import name` for a module it does not know, lower-case type names and the like (Python's own `def`, `True` / `None`, `lambda`, `class` and default parameters run);
  - `declarations` (a function with contract lines lists them as written under `requires`, `ensures` and `examples`), `limits` (the execution profile), `options` (`native`, `max_errors`), `report_id` (the identity of the findings: a hash of the version, file, phases and diagnostic ids, shared by two sources with the same diagnostics) and `source_id` (the identity of the source: a BLAKE3 hash of the entry file and every module it resolved, with paths relative to the entry directory; any edit, a comment included, changes it; `null` when an import could not be read);
  - `native_build` only with `--native`, because that analysis runs the code generators; a quick check generates no code;
  - `--since old.json` prints a `kind: "diff"` report against a full report of the same file and report version; a diff, another file's report, an older report or other JSON is refused with an error. It carries `previous_report_id`, `report_id`, `previous_source_id`, `source_id`, `source_changed`, `ok`, `executed`, `complete`, `truncated`, `completed_phases`, `counts`, `suppressed`, the `unchanged` count and five lists:
    - `new`: diagnostics the old report did not have although it had checked that phase completely;
    - `first_seen`: diagnostics the old report did not have because it was cut short (a parse error, or `--max-errors`);
    - `closed`: ids the new report no longer has after checking their phase completely;
    - `unknown`: ids the new report did not recheck; never counted as closed;
    - `ambiguous`: base ids of a diagnostic repeated in one symbol whose count changed (`before`, `after`), because instance numbers cannot tell which one was fixed or added; none of the group's instances is listed in `new`, `first_seen`, `closed` or `unknown`, or counted as `unchanged`;
  - `--save-report new.json` writes the full report of the same run, so one check gives the diff and the next baseline. The file is replaced atomically (written to a temporary file, flushed, read back as JSON, renamed), so it holds the old or the new complete report, never a part. It refuses the program file itself, and when it is also the `--since` file it refuses to overwrite a baseline that changed after it was read.
- `ahsare verify file.ahs --cases cases.json` — checks the program, runs every case and compares; one JSON record (`kind: "verify"`, `verify_report_version` 1) whose `ok` agrees with the exit code (0 exactly when `ok` is true):
  - the cases file is `{"cases": [...]}`; a case has a unique `name`, optional `files` (relative path → content, written into a new empty directory the case runs in), exactly one of `stdout` (exact text) and `stdout_file` (relative to the cases file) unless it gives `error`, an optional `error` (a text the program's stderr must contain, with a non-zero exit) and an optional `timeout_ms`;
  - each case runs in its own process under its time limit (`--timeout-ms`, 10000 by default). `--engine interpreter` (default) runs `ahsare run --no-return-value`; `--engine native` builds once and runs the binary;
  - a case's `status` is `passed`, `timeout`, `nonzero_exit`, `missing_error`, `wrong_error`, `wrong_stdout` (with the first differing `line`, `expected`, `actual`), `unexpected_stderr`, `expected_unreadable`, `setup_failed` or `build_failed` (with the reason). `\r\n` reads as `\n` on both sides;
  - the record carries `source_id`, `cases_id` (the cases file and every `stdout_file`), `execution_id` (source, version, commit, engine, platform, cases and time limit), `check` (`ok`, `report_id`, `counts`, and the diagnostics when it failed; no case runs then) and `counts`. A cases file that cannot be used gives a record with `error`;
  - `--since old.json` prints a `kind: "verify_diff"`: `changed` cases with their previous status and full new record, the names of cases `still_failing` with the same result, the `still_passing` count, `removed` cases and `source_changed`. `--save-report` writes the full record as `check` does.
- `ahsare rule dedup examples.json [--decision d.json] [--emit DIR]` — a deduplication rule from examples and decisions instead of code. The examples file is `{"operation": "deduplicate", "key": F, "clock": F, "window_ms": N, "examples": [...]}`; an example has an `input` stream and either the kept `output` or an `error` (`late`, `missing_clock`, `not_integer`, `missing_key`, with an optional event index `at`). An event is an object, a bare integer (key `a` at that time) or `"K@T"`. The candidates are the 16 combinations of `boundary` (`at_least`: an event exactly `window_ms` later is kept; `more_than`), `anchor` (`last_seen`, `last_accepted`), `scope` (`per_key`, `global`) and `late_event` (`require_sorted`: stop at the first event earlier than one before it; `drop`). The record lists how many candidates the examples allow, the decisions they fix, one question per open decision (the shortest sorted stream of up to four events over keys `A`, `B` on which the choices differ, with each choice's output), the late-event decision (`unresolved` unless an example has a late event, with a late stream as its question), the search size and time, what the search does not cover, and a `draft_decision`:
  - `--decision d.json` reads a decision (`operation`, `key`, `clock`, `window_ms` with `boundary`, or the single field `accept_when_elapsed_ms_at_least`/`_more_than`, `anchor`, `scope`, `late_event`; any of them may be `"unresolved"`) and refuses one that contradicts an example, naming the example and what the decision gives;
  - `--emit DIR` (only when boundary, anchor and scope are decided) writes `dedup.ahs`, `cases.json` (the examples, one case per decision, same time, other key, late event, empty stream, missing or non-integer clock, missing key), `decision.json` and `EXPLANATION.md`. Expected outputs come from the tool's reference model, not from running the program. A `late_event` left `unresolved` emits a program that stops at the first late event and an explanation that says the decision is open. Emitting over an earlier `decision.json` lists `changed_cases` (input, before, after);
  - exit status 0 unless the examples contradict every candidate, the decision contradicts an example, or `--emit` is asked with an open decision.
- `ahsare version [--json]` — the version and git commit; `--json` prints the build's capabilities (`schema: "ahsare.capabilities.v1"`): version, commit, check and verify report versions, engines available on this machine, limits, and the semantics that differ from Python.
- **Browser:** `scripts/build_web.sh` builds `crates/ahsare-web` for `wasm32-unknown-unknown` into `target/web`: `ahsare_web.wasm` (no imports), the loader `ahsare.js` (`run`, `check`, `version` over UTF-8 buffers), a playground page and the single file `ahsare.html`. It runs the interpreter and the checker with the same output, errors and limits; file built-ins fail with their usual error, there are no imports or native builds, and `tensor_t158_bench` has no clock. `web/test.mjs` compares it with the desktop CLI with the network off.
- `ahsare mcp` — a stdio MCP server. `ahsare_capabilities` returns the same capabilities object; `ahsare_check_program` takes `source` (with an optional `file` name) or the `path` of a `.ahs` file inside `AHSARE_MCP_ROOT` and returns the same report and ids as `check --json`, also as `structuredContent`. No tool runs a program.

### Execution limits

Every engine (interpreter, JIT, typed C backend, dynamic C runtime) enforces the same profile, with the same messages:

- **Call depth:** at most 1000 active frames, counting the root frame (the script, or the entry function). The next call fails with ``Maximum call depth (1000) exceeded calling `f` ``. The browser build stops at 200 frames with the same message, because a page cannot size its stack.
- **Loops:** one execution of a `while` or `for` loop runs its body at most 10000000 times; the next iteration fails with `Loop iteration limit (10000000) exceeded`. A comprehension over more elements fails the same way, and a range value `a..b` with more elements fails with `Range size exceeds limit (10000000)`.
- **Expression nesting** (20000 active evaluations; 1000 in the browser, where plain recursion reaches 200 calls and a function with nested blocks around its recursive call about 80) bounds the interpreter's stack. The `ahsare` command runs programs on a 256 MiB stack; a program embedded through the library on a smaller thread stops with an error before the thread's stack ends (`ahsare_lang::stack`); the JIT leaves programs that could reach it to the interpreter, and the C backends have no such limit.
- `ahsare fmt`, `ahsare trace`, `ahsare repl` — formatter, execution tracer, interactive shell. `fmt` indents by four spaces and writes a comma directly before a number literal (`[5,2,9]`), leaving strings and comments unchanged.
- `ahsare pkg init [dir]`, `pkg add <name> --path <dir> [--version V]`, `pkg tree`, `pkg lock` — package manifest, local dependencies, dependency tree, lock file (§10).

## 13. Not implemented

A package registry (only local path dependencies exist), generics, a function as a value of its own kind (the Python spelling makes it the function's name, [DESIGN_V24.md](DESIGN_V24.md)), `nonlocal`, `*args`, `yield`, contract lines on a whole model (invariants) and made-up records as `ahsare test` input, proofs about text, Floats, maps or records, a standard I/O library beyond the built-ins above and the Python file built-ins, concurrency, and everything in [VISION.md](VISION.md).
