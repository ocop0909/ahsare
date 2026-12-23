import collections
from collections import Counter, defaultdict
from decimal import Decimal

a, b = defaultdict(int), defaultdict(list)
a["x"] += 1
b["y"].append(2)
print(a["x"], b["y"], len(a), len(b))

def add(m, k):
    m[k].append(1)

g = defaultdict(list)
add(g, "q")
add(g, "q")
print(g["q"], "z" in g and g["z"], "z" in g)

s = {"n": defaultdict(int), "l": [defaultdict(list)]}
s["n"]["a"] += 1
s["l"][0]["k"].append(5)
print(s["n"]["a"], s["n"]["b"], sorted(s["n"]), s["l"][0]["k"])

def make():
    r = defaultdict(Decimal)
    r["one"] += Decimal("1.50")
    return r

z = make()
z["two"] += Decimal(2)
print(z["one"], z["two"], z["three"], len(z))

e = defaultdict(lambda: defaultdict(int))
e["x"]["y"] += 2
for row in [("p", "q"), ("p", "r"), ("p", "q")]:
    e[row[0]][row[1]] += 1
print(e["x"]["y"], sorted(e["p"].items()))

def bump(cc, k):
    cc[k] += 1

c = Counter()
bump(c, "z")
print(c["z"], c["nope"], "nope" in c, c)
c, d = Counter("aab"), Counter()
d["x"] += 1
c.update("b")
print(c.most_common(1), d["x"], (c + d)["a"], sum(c.values()))
for k, v in collections.Counter(w for w in "abracadabra").most_common(2):
    print(k, v)

class Stats:
    def __init__(self):
        self.n = 0
        self.by = defaultdict(list)

    def add(self, k, v):
        self.n += 1
        self.by[k].append(v)

many = defaultdict(Stats)
many["a"].add("k", 1)
many["a"].add("k", 2)
many["b"].add("j", 3)
print(many["a"].n, many["a"].by["k"], len(many), many["b"].by["j"])

plain = {"a": 1}

def read(h):
    return h["none"]

h = defaultdict(int)
h["q"] += 1
try:
    print(read(plain))
except KeyError as err:
    print("KeyError", err)
copy = dict(h)
try:
    copy["zz"]
except KeyError as err:
    print("KeyError", err)
ids = defaultdict(lambda: len(ids))
print([ids[w] for w in ["a", "b", "a", "c"]], len(ids))
t = defaultdict(list)
v = t["b"] if "b" in t else 0
print(v, len(t), [t[k] for k in ["m", "n"]], len(t))
i = 0
while i < 2 and not t["w"]:
    i += 1
print(sorted(t), t.get("nope"), t.get("nope", 3))
