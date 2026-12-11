# Ahsare v2: a language that says less

> **Türkçe özet:** Ahsare v2'nin amacı, aynı programı Python'dan belirgin biçimde az token ile ve daha okunaklı yazmaktır.
> - Değer olan satır kendini gösterir; `print` gerekmez.
> - Tek satırlık fonksiyon (`fn kare(x) = x * x`) ve koşul listeli fonksiyon yazılabilir.
> - Değişkensiz `for liste:` döngüsünde öğe `it` adıyla gelir.
> - `1 to 15` kapsayıcı aralıktır, `repeat 12:` döngüsü vardır.
> - `xs where koşul` ile süzme yapılır; `xs.len`, `metin.upper` gibi parantezsiz çağrılar yazılabilir.
> - Listede alan erişimi döngüsüzdür: `satırlar.qty.sum`.
> - `a @ b` matris çarpımıdır; `csv(...)` ve `json_decode(...)` sonuçlarına `.alan` ile erişilir.
> - Tek satırlık `model Item(name, price, qty)` ve alanlara doğrudan erişen metotlar vardır.
> - Eski sözdizimi geçerli kalır. Ölçüm aynı 28 görevde, gerçek tokenizer ile yapılır.

## Why

The v1 syntax is Python with a different coat: across the 28 benchmark tasks it saved about 5% of tokens against Python. An AI pays for every token it reads and writes, and most of those tokens are ceremony, such as:
- `print(...)` around every output;
- `for name in` before every loop;
- `def` / `return` around one-expression functions;
- `self.` before every field;
- explicit loops to pull one column out of a table.

v2 removes the ceremony and keeps the meaning on the page. Each rule below was kept only if it reads at least as clearly as the Python it replaces.

## Rules

### 1. A line that is a value shows it

```
"Hello, world!"
[5, 2, 9, 1, 5, 6].sorted
for [10, 20]: "{it}! = {factorial(it)}"
```

- An expression statement that is not a call is printed: a literal, a template, arithmetic, a field, a paren-less method such as `.sorted`, or a conditional.
- A call with parentheses (`hanoi(3, "A", "C", "B")`, `acc.deposit(50)`) is run for its effect, and its result is not printed.
- `print(...)` still works.
- The rule is static, so every backend compiles it to the same `print`.

### 2. One-expression functions and case lists

```
fn factorial(n) = 1 if n <= 1 else n * factorial(n - 1)

fn grade(score) =
    "A" if score >= 90
    "B" if score >= 80
    "F"
```

- `fn f(x) = expr` returns `expr`.
- In a case list, each line is `value if condition`, and the first true line wins.
- The last line has no condition; it is the default and is required.

### 3. Loops without names

```
for 1 to 15: "FizzBuzz" if it % 15 == 0 else it
repeat 12: tick()
```

- `for <list>:` with no `name in` binds each element to `it`.
- `for a, b in pairs:` and `for x in xs:` are unchanged.
- `repeat n:` runs its body `n` times.
- `a to b` is the inclusive range: `1 to 15` is `1..16`. The Turkish form is `a ila b`.

### 4. Filtering without comprehensions

```
primes = 2..100 where all(it % d != 0 for d in 2..it if d * d <= it)
"{("Programming in Ahsare".lower where it in "aeiou").len} vowels"
```

- `xs where cond` keeps the elements for which `cond` holds, with the element bound to `it`.
- The Turkish form is `xs olan cond`.

### 5. Paren-less calls and column access

```
xs.len   xs.sum   xs.min   text.upper   text.lines   n.digits   n.even
rows.qty.sum            # each row's qty, summed
users.age.sum / users.len
```

`x.name` without parentheses is resolved at run time, in this order:
1. a model field or map key named `name`;
2. a zero-argument method `x.name()`;
3. a one-argument builtin `name(x)`;
4. on a list, `name` applied to every element (column access).

### 6. Data in one step

- `csv(text)` turns CSV text into a list of maps keyed by the header row. Cells that are integers or decimals become numbers.
- Strings in single quotes take no escapes and no interpolation, so JSON can be pasted as is: `json_decode('{"a": 1}')`.
- Inside `{...}` a template may contain double-quoted strings: `"{xs.join(" ")}"`.
- `a @ b` multiplies two matrices given as lists of rows.

### 7. Records with behaviour

```
model Item(name, price, qty)

model Account(owner, balance):
    fn deposit(amount):
        balance += amount
        "Deposited {amount}, balance {balance}"

acc = Account("Ayse", 100)
acc.deposit(50)
```

- `model Name(fields)` declares a record on one line.
- A method declared inside a model sees the fields as plain names, and assigning to them updates the receiver.

### 8. Names appear when first assigned

`total = 0` declares `total` if no enclosing scope has it; `let` / `var` stay valid. A name assigned for the first time inside a block belongs to that block.

## Measured result

The 28 tasks from `bench/tokens` were rewritten in v2. Each one runs and matches `expected.txt` on the interpreter and as a native binary. Counted with `o200k_base` over all 28 tasks:

| | Tokens | vs Python |
|---|---|---|
| Python | 1497 | 1.00x |
| Ahsare v1 | 1420 | 0.95x |
| Ahsare v2 | 1111 | **0.74x** |

- **Python:** the geometric mean over tasks is 0.75x, and Ahsare is shorter in 26 of 28 tasks.
- **Ties and losses:** it ties on sorting and is one token longer on Towers of Hanoi.
- **Other languages:** 0.57x JavaScript, 0.51x Rust, 0.31x C.
- **Target:** this is 26% fewer tokens than Python, so the 30–40% target is not reached.
- **Where the rest is:** in programs that are mostly control flow (recursion, `try`), where Python is already terse.

The numbers are regenerated by `scripts/token_bench.py`; see [bench/tokens/RESULTS.md](../bench/tokens/RESULTS.md).

## What does not change

- Units, `secret`, `uses` and the static checks.
- Native compilation and the JIT.
- Turkish keywords.

v1 programs keep running, with two visible differences:
- **Value lines show:** a line that is only a value, such as a bare `x` or `len(xs)`, now prints it.
- **No implicit return:** a block function no longer returns its last value implicitly. It needs `return`, `fn f(x) = expr` or a case list. A last line that is a call still returns that call's value.

`route` and `view` bodies keep their last value as the response.
