# Ahsare 0.4: one object under all its names (`.py` files)

> **Türkçe özet:** `.py` dosyalarında aynı listeye, sözlüğe ya da nesneye verilen her ad artık gerçekten o tek nesnedir. Önceden bu, kurallarla taklit ediliyordu; üç ad ya da bir ağaç olunca program hata vermeden yanlış sonuç yazabiliyordu. Bir ikili arama ağacına 20.000 değer ekleyen program derinlik olarak 1 yazıyordu, doğrusu 34.
> - **Nasıl:** motorda bir nesneyi değiştirmeden önce "başkası da tutuyor mu, kopyala" diyen birkaç yer var. Python kurallarıyla okunan programda kopyalamak yerine nesnenin kendisi değişiyor. Taklit eden kurallar (yaklaşık 1.300 satır) silindi.
> - **Ölçüm:** birkaç adın, sözlüğün, nesnenin aynı listeyi gösterdiği rastgele programların 2.500'ünde Python'dan ayrılan 0 (önceki sürümde 300 programın 244'ü).
> - `.ahs` dosyaları değer anlamını korur: `b = a` sonrasında ikisi ayrı değerlerdir.

First released in 0.4.0-alpha.10.

## Why

Since docs/DESIGN_V28.md a `.py` file imitated shared objects: lists stayed values, and passes over the program wrote a changed element back to every place it was known to have come from. Each round found programs the rules missed, and what they missed was silent. DESIGN_V64 brought the count of odd programs down from 769 to 231 in 1,500, and said that an object with several names is followed by rules, not by identity. The programs that suffered most were ordinary: any tree, graph or linked list built by walking it.

```python
n = root
while n.next is not None:
    n = n.next
n.next = Node(k)        # hung on a copy; the list never grew
```

## What

Lists, maps and records were always kept behind a counted pointer, and copied when one of several holders changed them. There are few places that ask. In a program read by Python's rules they no longer copy: the object is changed, and every holder sees it.

- The interpreter: `to_change` in `value.rs`, the one way to a list's items, a map's entries or a record's fields. Its machine code leaves out the test for a second holder. Built programs: `ahs_own` in `aot_runtime.c`.
- `xs += ys`, `xs.extend(ys)`, `xs.sort(key=..)`, `xs[a:b] = ys`, `del xs[a:b]` and `d |= e` change the object; `xs = xs + ys` makes one.
- A function is given the object. Nothing is lent and brought back, so an item may leave its list while a function works on it.
- `a is b` asks for the object. Two objects of a class with no `__eq__` that is no dataclass are equal only when they are one.
- A default such as `seen=[]` is made once and kept, as Python does.
- `copy.copy` and `copy.deepcopy` copy; a deep copy keeps the links inside (a child points to its parent's copy).
- A list that holds itself prints as `[1, [...]]`, and `json.dumps` refuses it.
- `find(x).name = v` and `rows()[0] = v` change what the call gives.

- Collections compare as Python compares them: `[1] == [1.0]`, `(3, 8) <= version`, a dict whatever the order its keys came in.
- An object is a dict key or a member of a set: as itself, or by value for a dataclass and for a class whose `__eq__` compares fields. An `__eq__` that does more (`self.k % 10 == other.k % 10`) works between two objects; inside a collection it is an error that says so, never a wrong answer. `hash` and `frozenset` are there.

The passes that wrote back (`habit_alias.rs`, the loop and chain passes for `.py` files) are gone.

**Every core.** docs/DESIGN_V38.md runs functions in parallel when they change nothing outside themselves. A local name may now stand for a list of the script's, so only a value the function made itself, and for an item of it one whose items were made there too, counts as the function's own.

## Measured

`bench/everyday/alias_fuzz.py`: random programs in which three lists, two maps, two objects and a list of lists stand for each other, through every way to change them, in and out of functions and loops.

| build | programs | not as in CPython |
| --- | ---: | ---: |
| before | 300 | 244 |
| now, interpreter | 2,000 | 0 |
| now, machine code from the second pass on | 2,500 | 0 |
| now, built with clang under AddressSanitizer and UBSan | 186 of 250 that build | 0 |

Speed, median of 7, ms, before / now / CPython 3.12: a method called a million times 18 / 17 / 88; updating a 300 x 300 grid by row 136 / 23 / 110; 200 objects stepped 500 times 37 / 18 / 29; records passed to a function 24 / 41 / 106; the tree above 87 now, CPython 56 (the build before was quicker and wrong). The other loop programs are within noise.

## Left

- Tuples were lists until docs/DESIGN_V71.md; one that is changed in place is still no error.
- A `set` whose name is only filled and asked is a map inside (docs/DESIGN_V59.md); `s &= t` and `s -= t` make a new set.
- An object is freed when its last holder goes; a ring of objects that point to each other stays until the program ends.
- Class attributes that hold a list (`class A: items = []`) start new for each object, where Python shares them.
