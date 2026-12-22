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
def one(seed):
    with tempfile.TemporaryDirectory() as d:
        path = os.path.join(d, "p.py")
        with open(path, "w") as f:
            f.write(prog(seed))
        out = []
        for cmd in ([sys.executable, path], [EXE, "run", "--interp", path]):
            r = subprocess.run(cmd, capture_output=True, text=True, timeout=30)
            out.append(r.stdout if r.returncode == 0 else "error")
    return seed, out[0] == out[1]


with ThreadPoolExecutor(4) as pool:
    different = [seed for seed, same in pool.map(one, range(COUNT)) if not same]
print(f"{COUNT} programs: {len(different)} print something else than Python; seeds {different[:12]}")
