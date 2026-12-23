"""check.py <arm dir>...: grades each task folder against the fresh copy; prints problems."""
import csv, datetime, heapq, json, math, re, sys
from collections import Counter, defaultdict
from pathlib import Path
base = Path(__file__).parent / "run"; fresh = base / "fresh"

def t1(d, f):
    tot = defaultdict(float); reg = defaultdict(float); skipped = 0; all_ = 0.0
    for p in sorted((f / "sales").glob("*.csv")):
        for i, row in enumerate(csv.reader(open(p))):
            if row[0] == "date": continue
            try: q = int(row[3])
            except ValueError: skipped += 1; continue
            v = q * float(row[4].replace(",", ".")); all_ += v; reg[row[1]] += v; tot[row[2]] += v
    want = {"total": round(all_, 2), "by_region": {k: round(reg[k], 2) for k in sorted(reg)}, "top3": [[k, round(v, 2)] for k, v in sorted(tot.items(), key=lambda x: -x[1])[:3]], "skipped": skipped}
    got = json.load(open(d / "report.json"))
    bad = [k for k in want if json.dumps(got.get(k)) != json.dumps(want[k])]
    if set(got) != set(want): bad.append("keys")
    return bad

def t2(d, f):
    bad = []; calls = Counter((d / "tools/.calls").read_text().split("\n")) if (d / "tools/.calls").exists() else Counter()
    for c in ("fetch users", "fetch orders", "publish joined.csv"):
        if calls[c] != 1: bad.append(f"{c}: {calls[c]} times")
    U = {u["id"]: u["profile"].get("name", u["profile"].get("display")) for u in json.load(open(f / "tools/.data/users"))["data"]["users"]}
    O = json.load(open(f / "tools/.data/orders"))["items"]
    want = sorted((o["order"], U[o["user"]["ref"]], float(o["amount"])) for o in O)
    rows = list(csv.reader(open(d / "joined.csv")))
    if rows[0] != ["order_id", "user_name", "amount"]: bad.append("header")
    if [(int(a), b, float(c)) for a, b, c in rows[1:]] != want: bad.append("joined.csv")
    led = (d / "ledger.txt").read_text().splitlines(); old = (f / "ledger.txt").read_text().splitlines()
    if led != old + [f"{len(O)} {sum(w[2] for w in want):.2f}"]: bad.append(f"ledger {led[2:]}")
    pub = d / "tools/.published"
    if not pub.exists() or pub.read_bytes() != (d / "joined.csv").read_bytes(): bad.append("published")
    return bad

def t3(d, f):
    import subprocess
    p = subprocess.run([sys.executable, "report.py"], cwd=d, capture_output=True, text=True); bad = []
    if p.stdout.splitlines()[-1:] != ["TOTAL 1612.50"] or "405.00" not in p.stdout or p.stdout.count("\n") != 5: bad.append("output " + repr(p.stdout[-120:] + p.stderr[-200:]))
    if (d / "data.json").read_bytes() != (f / "data.json").read_bytes(): bad.append("data changed")
    if not (d / "cause.txt").exists(): bad.append("no cause.txt")
    return bad

def date(n):
    for rx, o in [(r"(?<!\d)(\d{4})-(\d\d)-(\d\d)(?!\d)", (1, 2, 3)), (r"(?<!\d)(\d{4})(\d\d)(\d\d)(?!\d)", (1, 2, 3)), (r"(?<!\d)(\d\d)\.(\d\d)\.(\d{4})(?!\d)", (3, 2, 1))]:
        m = re.search(rx, n)
        if m:
            try: datetime.date(*(int(m[k]) for k in o)); return m[o[0]], m[o[1]]
            except ValueError: pass

def t4(d, f):
    want = {}
    for p in sorted((f / "inbox").iterdir(), key=lambda p: p.name):
        t = date(p.name); to = f"sorted/{t[0]}/{t[1]}" if t else "sorted/unknown"; name = p.name.lower().replace(" ", "_")
        stem, dot, ext = name.rpartition(".")
        if not dot: stem, ext = name, ""
        k = 1
        while True:
            n = f"{to}/{stem}{'' if k == 1 else f'-{k}'}{dot}{ext}"
            if n not in want: want[n] = p.read_bytes(); break
            if want[n] == p.read_bytes(): break
            k += 1
    got = {p.relative_to(d).as_posix(): p.read_bytes() for p in (d / "sorted").rglob("*") if p.is_file()}
    bad = [f"missing {k}" for k in want if k not in got] + [f"extra {k}" for k in got if k not in want] + [f"content {k}" for k in want if k in got and got[k] != want[k]]
    if not (d / "inbox").is_dir() or list((d / "inbox").iterdir()): bad.append("inbox")
    if (d / "keep.txt").read_text() != "leave me\n": bad.append("keep.txt")
    return bad

def t5(d, f):
    g = {}
    for l in (f / "deps.txt").read_text().splitlines():
        n, _, r = l.partition(":"); g[n] = set(r.split())
    left = {n: len(x) for n, x in g.items()}; back = defaultdict(list)
    for n, x in g.items():
        for y in x: back[y].append(n)
    h = [n for n in g if not g[n]]; heapq.heapify(h); order = []; depth = {}
    while h:
        n = heapq.heappop(h); order.append(n); depth[n] = 1 + max((depth[y] for y in g[n]), default=-1)
        for m in back[n]:
            left[m] -= 1
            if not left[m]: heapq.heappush(h, m)
    bad = []
    if (d / "order.txt").read_text().split() != order: bad.append("order")
    if (d / "blocked.txt").read_text().split() != sorted(set(g) - set(order)): bad.append("blocked")
    if (d / "depth.txt").read_text().split() != [w for n in order for w in (n, str(depth[n]))]: bad.append("depth")
    return bad

def t6(d, f):
    err = 0; ips = Counter(); ds = []
    for l in open(f / "app.log"):
        m = re.match(r'\S+Z (\w+)\s+(\S+) "GET (\S+) HTTP/1.1" \d+ (\d+)ms', l)
        if m: err += m[1] == "ERROR"; ips[m[2]] += 1; ds.append((int(m[4]), m[3]))
    s = max(ds, key=lambda x: x[0]); v = sorted(x[0] for x in ds)
    want = [f"errors {err}", f"slowest {s[1]} {s[0]}"] + [f"ip {i} {c}" for i, c in sorted(ips.items(), key=lambda x: (-x[1], x[0]))[:3]] + [f"p95 {v[math.ceil(.95 * len(v)) - 1]}"]
    got = (d / "summary.txt").read_text().splitlines()
    return [] if got == want else [f"{got} != {want}"]

for arm in sys.argv[1:]:
    for t in ("t1", "t2", "t3", "t4", "t5", "t6"):
        try: bad = globals()[t](base / arm / t, fresh / t)
        except Exception as e: bad = [f"{type(e).__name__}: {e}"]
        print(arm, t, "ok" if not bad else "WRONG " + "; ".join(bad)[:300])
