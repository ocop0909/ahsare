# Ahsare 0.4, forty-seventh round: a built list takes from its front without moving the rest

> **Türkçe özet:** `ahsare build` ile derlenmiş programda `q.pop(0)` her seferinde listenin geri kalanını bir yer kaydırıyordu: 50.000 elemanlı bir kuyruğu boşaltmak 5,3 sn sürüyordu (Python 2,7 sn). Liste artık önden çekilince bir yer sonra başlıyor, hiçbir şey kaymıyor; `q.insert(0, x)` de önde açılan boşluğu kullanıyor. Aynı program 0,002 sn.

Not released yet: in `main` after 0.4.0-alpha.9.

## Why

Models write breadth-first searches and work lists with `q.pop(0)`, as in Python. Built, `pop(0)` moved every remaining element one slot to the left, so emptying a queue of n elements cost n² / 2 moves: 50,000 elements took 5.3 s built (16 bytes moved per element), 2.6 s interpreted and 2.7 s in Python, whose `list.pop(0)` does the same.

## What changed (`aot_runtime.c`, `aot_fast.c`)

- `AList` keeps `off`, the slots before `items` in its allocation. `pop(0)` takes the first element, starts the list one slot later and moves nothing.
- `insert(0, x)` uses one of those slots when there is one: the list starts one slot earlier.
- When the list is full at its end, `push` (and `ahs_q_list_reserve`) first moves the elements back to the start of the allocation, so the room taken from the front is used again before the list grows. A queue that is pushed to and popped from for ever stays the size of what it holds, and every element is moved at most once per time the room fills.
- Freeing a list frees `items - off`.

The interpreter's lists are unchanged: their layout is read by the machine-code path of the interpreter, and a change there is a round of its own.

## Measured

Built with clang 18 on the cloud machine: emptying a 50,000-element list with `q.pop(0)`, 5.3 s before, 0.002 s after (interpreter 2.6 s, Python 2.7 s). The breadth-first search, list, grid and push programs of rounds forty-four and forty-five take the same time as before.

## Checked

- 200 random programs that push to, `pop(0)`, `insert(0, ..)`, `pop()`, sort, slice, share (`r = q` then change one) and walk a list, with a `try` that fails halfway: built and interpreted printed the same. 50 of them, and the timing program, built with AddressSanitizer, UndefinedBehaviorSanitizer and leak detection ran clean.
- `scripts/native_equivalence.py`: 54 programs matched (the 2 others use what `build` refuses, as before). The `aot` lang tests (30) and `run_native_cli` (14) passed.
