import os, re, sys, json
from pathlib import Path
from collections import defaultdict, OrderedDict, namedtuple
Point = namedtuple("Point", ["x", "y"])
p = Point(1, y=2)
print(p.x + p.y, p)
s = 125
m = s // 60 if s is not None else 0
print(m, s % 60)
print(type(3) == int, type("a").__name__, type([]), isinstance(3.0, (int, float)))
d = OrderedDict([("b", 1), ("a", 2)])
print(list(d), {**d, "c": 3}, [*d, "z"])
def f(*, a, b=2): return a - b
print(f(a=5), (lambda x, y: x * y)(2, 3))
nums = [5, 3, 8]
nums.sort(reverse=True)
print(nums, nums.index(3), sorted("hello", reverse=True)[:2], sum(n > 4 for n in nums))
i = 0
while True:
    i += 1
    if i == 3: continue
    if i > 4: break
else:
    print("never")
print(i, "yes" if "ell" in "hello" else "no", "a" not in "abc", bool([]), 1 if None else 2)
for k in range(3):
    if k == 5: break
else:
    print("no break")
x, (y, z) = 1, (2, 3)
print(x, y, z, 7 // -2, -7 % 3, divmod(17, 5)[1], round(2.5), round(1.005, 2), 3 == 3.0, 2 ** -1)
