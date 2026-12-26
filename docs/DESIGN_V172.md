# Ahsare 0.4: two recursive calls side by side

> **Türkçe özet:** `ahsare run`'da kendini çağıran bir işlevin `return` satırında hiçbir şeyi değiştirmeyen iki çağrı varsa (`return weight(n.left) + weight(n.right)`, `return merge(msort(sol), msort(sag))`, `return qs(az) + esit + qs(cok)`) bu iki çağrı özyinelemenin üst katlarında iki çekirdekte aynı anda yapılıyor; alt katlar yine yazıldığı gibi çalışıyor.
> - **Yapılan.** Şimdiye kadar çok çekirdek yalnızca döngülerde ve liste kavrayışlarında kullanılıyordu; böl ve yönet türü işlevler (ağaç gezme, birleştirerek sıralama) tek çekirdekte kalıyordu. Artık ilk on iki kat içinde boşta bir iş parçacığı varsa ilk çağrı ona veriliyor, ikincisi burada yapılıyor. Bir yerde iki çağrının kısa sürdüğü görülürse orada bir daha bölünmüyor. Çağrılardan biri hata verirse satır tek çekirdekteki gibi baştan çalışıyor, böylece hata da aynı kalıyor.
> - **Ölçülen.** 4 çekirdekli makinede yeni ölçüm programı (`bench/parallel/divide.py`, nesne ağacı toplamı ve birleştirerek sıralama): `ahsare run` yaklaşık 280 ms'den 196 ms'ye (Python yaklaşık 530 ms). Ağaç toplamı tek başına 190 ms'den 106 ms'ye.
> - **Sınır.** Yalnızca sayılarla çalışan işlevler (fib gibi) yazıldığı gibi kalıyor, çünkü onları zaten makine koduna çeviren hızlı yol var; derlenen programlarda bu henüz yok; iki çağrının iki ayrı satırda olduğu biçim (`a = f(x)`, `b = f(y)`) alınmıyor.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

Every core was used for loops and comprehensions only. A function that calls itself on two halves, the shape of tree walks, merge sorts and most divide and conquer, ran on one core however big its input.

## How

`par::fork_stmts`, for each function that calls itself (and works on more than plain numbers: those are compiled to machine code as they run, which the new statement would prevent; `par::numbers_only`): a `return` whose value holds two calls of the program's own functions that change nothing, among the operands of `a + b + ..` or the arguments of a call, the rest changing nothing either (`par::fork_pair`). It becomes

```text
if __par_fork_try():
    fk = __par_fork("__par_fork_N", [captured])
    if fk[0]:
        return <value with fk[1] and fk[2] for the calls>
    else:
        return <value as written>
else:
    return <value as written>
```

with `__par_fork_N(side)` made to give the first call or the second. `__par_fork_try` is cheap: true at call depth 12 or less, with threads allowed and one idle, so the deep levels run as written. `__par_fork` sets an idle kept thread aside (`interpreter::forks`: a queue served by threads kept for it; a call is queued only when a thread is idle for it, so a thread that hands over a call itself cannot wait on itself), makes the first call there and the second here, and waits for both. Two calls seen to take under 0.3 ms at one place and depth are made one after the other there from then on. When either call fails, `__par_fork` says so and the statement runs as written, so the error is the one one core gives; the calls change nothing, so making them twice changes nothing either.

## Measurements

4-core cloud machine, five runs each, ms: `bench/parallel/divide.py` `ahsare run` 248 to 309 (previous main) against 194 to 226; Python 516 to 538. A tree of 300,000 objects summed: 190 to 106; a merge sort of 200,000 numbers: 288 to 211. Built programs are unchanged (103 to 114 for `divide.py`).

## Checks

- `v172_tests.rs`: a tree of records, a merge sort, a call that fails deep down on one side (the error is one core's): the interpreter prints what it prints with the analysis off; a function of plain numbers is left as written.
- 150 random programs (665 places taken) of tree sums, merge sorts, quick sorts, text joins and counts whose halves fail on some inputs, over inputs of 0 to 3,000 elements: on one thread, forced and with defaults the same; on one thread the same as the previous main.
