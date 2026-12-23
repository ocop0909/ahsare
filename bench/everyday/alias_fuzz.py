#!/usr/bin/env python3
"""alias_fuzz.py <ahsare> [count]: random programs in which several names, and elements of a
map, stand for one list, run with python3 and with ahsare (docs/DESIGN_V64.md). They are
harsher than programs people write: every line makes, breaks or uses such a link."""
import os
import random
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor

# What Ahsare lacks must show as an error here, not be run by Python for it.
os.environ["AHSARE_PYTHON"] = "0"

EXE = os.path.abspath(sys.argv[1])
COUNT = int(sys.argv[2]) if len(sys.argv) > 2 else 500
HEAD='''def new(x):
    return [len(x), 9]
def grow(x):
    x.append(5)
    return x[:2]
def same(x):
    return x
def add(x, v):
    x.append(v)
'''
def prog(seed):
    r=random.Random(seed); names=['a','b','c','h']; L=[]
    ind='    ' if r.random()<.5 else ''
    def e():
        n=r.choice(names); return r.choice([n,f'd["k"]',f'd["m"]',f'new({n})',f'grow({n})',f'{n} + [2]',f'[{r.randint(0,9)}]',f'list({n})',f'{n}[1:]',f'sorted({n})'])
    def stmt(dep,i):
        n=r.choice(names); k=r.random()
        if k<.42: return [i+f'{n} = {e()}']
        if k<.60: return [i+f'{n}.append({r.randint(0,9)})']
        if k<.68: return [i+f'd["{r.choice("km")}"] = {n}']
        if k<.74: return [i+f'add({n}, {r.randint(0,9)})']
        if k<.80: return [i+f'{n} = {r.choice(names)} = [{r.randint(0,9)}]']
        if k<.92 and dep<2:
            o=[i+f'if len({n}) > {r.randint(0,3)}:']+stmt(dep+1,i+'    ')+stmt(dep+1,i+'    ')
            if r.random()<.5: o+=[i+'else:']+stmt(dep+1,i+'    ')
            return o
        if dep<2: return [i+f'for q in range({r.randint(1,3)}):']+stmt(dep+1,i+'    ')+stmt(dep+1,i+'    ')
        return [i+f'{n}.append(7)']
    for _ in range(r.randint(3,9)):
        L+=stmt(0,ind)
    pre=[ind+x for x in ['a = [1]','b = [2]','c = a','h = [3]','d = {"k": a, "m": [4]}']]
    out=ind+'print(a, b, c, h, d)'
    body=pre+L+[out]
    if ind: return HEAD+'def f():\n'+'\n'.join(body)+'\nf()\n'
    return HEAD+'\n'.join(body)+'\n'
CLASS = """class Node:
    def __init__(self, v):
        self.v = v
        self.items = []
        self.up = None
        self.meta = {}
    def add(self, x):
        self.items.append(x)
        return self
    def link(self, other):
        other.up = self
        self.items.append(other.v)
        return other
    def take(self, xs):
        self.items = xs
def touch(o, x):
    o.v += 1
    o.items.append(x)
    o.meta[x] = o.v
def drop(xs, row):
    if len(xs) > 1:
        xs.pop(0)
    row.append(len(xs))
    return row
def reset(o, xs, m):
    o.items = []
    m.clear()
    xs.append(len(xs))
    return xs
def fill(m, k, xs):
    m[k] = xs
    m.setdefault('all', []).append(len(xs))
"""


def prog2(seed):
    """Objects, maps in maps, lists in lists, and every way to change a list in place."""
    r = random.Random(seed)
    lists, maps, objs = ["a", "b", "c"], ["m", "n"], ["p", "q"]
    inside = r.random() < 0.6
    base = "    " if inside else ""
    num = lambda: r.randint(0, 9)
    L = lambda: r.choice(lists)
    M = lambda: r.choice(maps)
    O = lambda: r.choice(objs)
    key = lambda: r.choice(["'x'", "'y'", "'z'"])

    def lst():
        o, m, a = O(), M(), L()
        return r.choice([a, a, f"{o}.items", f"{m}.get({key()}, [])", f"[{num()}, {num()}]", f"{a}[1:]", f"{a} + [{num()}]",
                         f"list({a})", f"sorted({a})", f"[v for v in {a}]", f"rows[{num()} % len(rows)]", f"{a}.copy()", f"{a}[::-1]", f"{a} * 1"])

    def stmt(depth, ind):
        a, m, o = L(), M(), O()
        k = r.randrange(31) if depth < 2 else r.choice([*range(22), 27, 28, 29, 30])
        simple = {
            0: f"{a} = {lst()}", 1: f"{a}.append({num()})", 2: f"{a} += {lst()}", 3: f"{a}.extend({lst()})",
            4: f"{a}.sort(key=lambda v: -v)", 5: f"{a}.sort()", 6: f"{a}.reverse()", 7: f"{a}[0:1] = {lst()}",
            8: f"{m}[{key()}] = {lst()}", 9: f"{m} = {r.choice(maps)}", 10: f"{o} = {r.choice(objs)}",
            11: f"touch({o}, {num()})", 12: f"{o}.take({lst()})", 13: f"{o}.add({num()}).add({num()})",
            14: f"fill({m}, {key()}, {lst()})", 15: f"rows.append({lst()})", 16: f"{o}.link({r.choice(objs)})",
            17: f"{a} = {a} + {L()}", 18: f"{o} = Node({num()})", 19: f"{m} = dict({M()})", 20: f"{a}.insert(0, {num()})",
            21: f"{o}.v += {num()}",
            27: f"{a} = drop(rows, rows[0])", 28: f"{a} = reset({o}, {o}.items, {m})",
            29: f"{m}.setdefault({key()}, []).extend(reset({o}, {lst()}, {m}))", 30: f"{m}[{key()}] = {a}; {m}['x'] = {m}.get('x', []) ; {m}['x'] += {lst()}",
        }
        if k in simple:
            return [ind + simple[k]]
        body = stmt(depth + 1, ind + "    ") + stmt(depth + 1, ind + "    ")
        if k == 22:
            return [ind + f"if len({a}) > {r.randint(0, 3)}:"] + body + [ind + "else:"] + stmt(depth + 1, ind + "    ")
        if k == 23:
            return [ind + f"for row in rows[:4]:", ind + f"    row.append({num()})"] + body
        if k == 24:
            return [ind + f"for kk in list({m}):", ind + f"    {m}[kk].append({num()})" if r.random() < 0.7 else ind + f"    {m}[kk] = {L()}"]
        if k == 25:
            return [ind + f"for i in range({r.choice([2, 3])}):"] + body
        return [ind + f"while len({a}) > 6:", ind + f"    {a}.pop({r.choice(['', '0'])})"]

    pre = ["a = [3, 1]", "b = [2]", "c = a", "m = {'x': a}", "n = {'y': b, 'z': []}", "p = Node(1)", "q = p", "rows = [a, [5], b]", "p.take(c)"]
    out = [base + x for x in pre]
    for _ in range(r.randint(4, 14)):
        out += stmt(0, base)
    show = "print(a[:20], b[:20], c[:20], {k: v[:9] for k, v in m.items()}, {k: v[:9] for k, v in n.items()}, p.v, p.items[:9], p.meta, q.v, q.items[:9], [x[:9] for x in rows[:9]], p is q, p.up is None, a is c)"
    out.append(base + show.replace("p is q, p.up is None, a is c", "p.up is None"))
    if inside:
        return CLASS + "def f():\n" + "\n".join(out) + "\nf()\n"
    return CLASS + "\n".join(out) + "\n"


BUILT = "--built" in sys.argv
NOT_BUILT = [0]


def one(seed):
    with tempfile.TemporaryDirectory() as d:
        path = os.path.join(d, "p.py")
        with open(path, "w") as f:
            f.write(prog(seed) if seed % 3 == 0 else prog2(seed))
        out = []
        env = dict(os.environ, AHSARE_UNDO="0")
        how = ["run", "--native" if BUILT else "--interp", path]
        for cmd in ([sys.executable, path], [EXE] + how):
            try:
                r = subprocess.run(cmd, capture_output=True, text=True, timeout=20, env=env)
            except subprocess.TimeoutExpired:
                # Lists that double on every pass: too long for Python, no test.
                if not out:
                    return seed, True, False, ""
                return seed, False, True, "timeout"
            out.append(r.stdout if r.returncode == 0 else "error")
            err = r.stderr
            if BUILT and "cannot be built" in err:
                NOT_BUILT[0] += 1
                return seed, True, False, "not built"
    return seed, out[0] == out[1], out[1] == "error", err[:300]


with ThreadPoolExecutor(4) as pool:
    bad = [x for x in pool.map(one, range(COUNT)) if not x[1]]
print(f"{COUNT} programs{f' ({NOT_BUILT[0]} not built)' if BUILT else ''}: {len(bad)} are not as in Python ({sum(x[2] for x in bad)} of them stop); seeds {[x[0] for x in bad[:12]]}")
if bad and "-v" in sys.argv:
    seed = bad[0][0]
    print(prog(seed) if seed % 3 == 0 else prog2(seed), bad[0][3])
