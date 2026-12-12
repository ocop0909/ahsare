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
> - `fn` yazmadan matematik gibi tanım yapılır: `kare(n) = n * n`.
> - Her fonksiyon noktayla çağrılabilir: `n.faktoriyel`, `a.gcd(b)`.
> - `a / b else "tanımsız"` hata yedeği, dört satırlık `try`/`except` yerine geçer.
> - Sayılar ve dolu listeler/metinler koşul olabilir: `if n:`.
> - Listeler eleman bazında hesaplanır: `(sepet.price * sepet.qty).sum`.
> - Biçimlendirici sayıdan önce boşluk koymaz (`[5,2,9]`), çünkü tokenizer'da `, 5` iki token tutar.
> - Sonuç: 28 görevde Python'dan %31 az token; 28 görevin hepsinde Python'dan kısa.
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
- A call of a value function (one that returns a value and prints nothing itself, such as `double(21)`) shows its result. A call of a procedure (`hanoi(3, "A", "C", "B")`, `acc.deposit(50)`, or any function that prints) is run for its effect, and its result is not printed.
- The decision follows the function's behaviour, not the shape of its body: rewriting `f(x) = x + 1` as a block with a local variable and `return` prints the same, so a behaviour-preserving refactor cannot change a program's output.
- Effects are not shown: a line `file_read(p)` reads without printing; `print(file_read(p))` prints.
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

### 9. Functions without `fn`

`square(n) = n * n`, `grade(score) =` followed by a case list, and `hanoi(n, a, b):` followed by a block all declare functions, at top level and inside `model` blocks. A call is never followed by `=`, `:` or `->`, so the head is unambiguous. `fn` stays valid.

### 10. Every function is callable with a dot

`n.factorial` is `factorial(n)`, and `a.gcd(b)` is `gcd(a, b)`. This works for the program's functions and for built-in functions. The methods of lists, strings and maps (`join`, `split`, `push`, ...) keep their meaning, and a model field of the same name wins.

### 11. `a else b`: a value with a fallback

`a / b else "undefined"` is `a`, or `b` when evaluating `a` stops with a value error (division by zero, a missing key, a bad conversion, an error the program raises). It replaces a four-line `try`/`except`, and it is compiled as one: every backend that runs `try` runs it. `else:` after an `if` keeps its meaning.

`else` does not recover from arithmetic overflow, the execution limits, running out of memory or a failed file operation: those propagate with their own message. A short fallback must not report the wrong cause ("division by zero" for an overflow) or turn a permission error into empty data.

The decision follows the error's kind, not its text. An error the program raises is always recoverable, so a business rule that says "too many items" in any language falls back like any other; the runtime's own errors are classified by the fixed start of their message, so a key or path inside it cannot change the decision. The fallback is a filtered `try` that does not catch the rest at all, so a fallback around a fallback cannot recover an overflow either.

### 12. Conditions accept numbers and collections

A number other than zero, and a non-empty String, List or Map, are true in `if`, `while`, `a if c else b`, `where`, `not`, `and`, `or`, `all` and `any`. A model or Unit used as a condition is still an error, with a message that names its type.

### 13. Lists compute elementwise

`[1, 2] * [3, 4]` is `[3, 8]` for `-`, `*`, `/` and `%`, so `(cart.price * cart.qty).sum` needs no loop. The lists must have the same length. `+` on lists stays concatenation and `list * n` stays repetition.

### 14. Formatting that respects the tokenizer

`o200k_base` and `cl100k_base` have no token that joins a space with a digit, so `, 5` costs two tokens and `,5` costs one. `ahsare fmt` therefore writes a comma directly before a number: `[5,2,9]`, `Item("apple",50,3)`. Strings and comments are left alone. This is a choice of canonical style, made explicit so that it can be judged on its own. Without it, the 28 tasks would measure about 0.72x Python instead of 0.69x.

## Measured result

The 28 tasks from `bench/tokens` are written in this syntax. Each one runs and matches `expected.txt` on the interpreter and as a native binary. Counted with `o200k_base` over all 28 tasks:

| | Tokens | vs Python |
|---|---|---|
| Python | 1497 | 1.00x |
| Ahsare v1 | 1420 | 0.95x |
| Ahsare v2 (rules 1-8) | 1111 | 0.74x |
| Ahsare v3 (rules 1-14) | 1039 | **0.69x** |

- **Python:** 31% fewer tokens in total. The geometric mean over tasks is 0.70x, and Ahsare is shorter in all 28 tasks.
- **Other languages:** 0.54x JavaScript, 0.48x Rust, 0.29x C.
- **Closest task:** Towers of Hanoi (71 vs 74), where the program is mostly a recursive call that both languages write alike.

The numbers are regenerated by `scripts/token_bench.py`; see [bench/tokens/RESULTS.md](../bench/tokens/RESULTS.md).

## What does not change

- Units, `secret`, `uses` and the static checks.
- Native compilation and the JIT.
- Turkish keywords.

v1 programs keep running, with two visible differences:
- **Value lines show:** a line that is only a value, such as a bare `x` or `len(xs)`, now prints it.
- **No implicit return:** a block function no longer returns its last value implicitly. It needs `return`, `fn f(x) = expr` or a case list. A last line that is a call still returns that call's value.

`route` and `view` bodies keep their last value as the response.
