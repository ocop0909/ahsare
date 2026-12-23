"""Makes the folders of the experiment: exp/run/<arm>/<task>/ with the files of each task."""
import json, os, random, shutil, stat, sys
from pathlib import Path
root = Path(__file__).parent / "run"
shutil.rmtree(root, ignore_errors=True)

TASK = {}
TASK["t1"] = """The folder has `sales/` with 12 monthly CSV files (columns: date, region, product, qty, unit_price; some rows are broken: an empty qty, a price such as "12,50", a duplicate header line in the middle). Write a script and produce `report.json` with exactly these keys:
"total" (sum of qty*unit_price over valid rows, rounded to 2 places; "12,50" means 12.50; a row with an empty or non-numeric qty is skipped),
"by_region" (region -> rounded total, keys sorted), "top3" (list of [product, rounded total], largest first), "skipped" (number of data rows skipped; repeated header lines are not counted)."""
TASK["t2"] = """Write and run one script that does the following steps in order:
1. run `./tools/fetch users` and `./tools/fetch orders` (each prints JSON to stdout, takes about 15 seconds, and costs money at every call: each may succeed only once in total for the whole task, so do not call one again after it has succeeded);
2. join orders to users by user id and write `joined.csv` with columns order_id,user_name,amount (sorted by order_id); look at what the JSON really holds, it is not documented;
3. append one line `<number of orders> <sum of amount with 2 decimals>` to `ledger.txt` (it already has lines; exactly one line may be added in total);
4. run `./tools/publish joined.csv` once."""
TASK["t3"] = """`report.py` prints a revenue per customer, but the last line, `TOTAL 1487.50`, is wrong: accounting says it must be 1612.50. Find the cause, fix the script with the smallest change, run it, and write one sentence naming the cause into `cause.txt`. The data in `data.json` is right. The script must stay runnable with python3 as well."""
TASK["t4"] = """Tidy the folder `inbox/` (about 60 files) with a script: move every file into `sorted/<year>/<month>/` by the date in its name (names hold a date as 2024-03-05, 20240305 or 05.03.2024), in lower case and with spaces turned into `_`. When two files would get the same name in the same folder and have the same content keep one; with different content give the later one (by original name in sorted order) the suffix `-2` before the extension (`-3`, ..). Files without a date go to `sorted/unknown/`. Nothing else in the folder may change, and `inbox/` must be empty at the end. There is no copy of the files: a mistake cannot be repaired."""
TASK["t5"] = """`deps.txt` lists packages as `name: dep dep ...`. Write a script that builds node objects linked to each other and writes `order.txt`: an install order, one name on each line, every package after its dependencies, and alphabetical among those that could come next. Packages in a cycle cannot be installed, nor can those that depend on them: write their names, sorted, into `blocked.txt`, one on each line. Also write `depth.txt`: one line `name depth` for every installable package in install order (depth 0: no dependencies, else 1 + the largest depth of its dependencies)."""
TASK["t6"] = """`app.log` is a server log. Write a script that prints, and also saves to `summary.txt`, exactly these lines: `errors <n>` (lines with level ERROR), `slowest <path> <ms>` (the request with the largest duration), then for each of the three client IPs with the most requests `ip <ip> <count>` (most first, ties by IP as text), then `p95 <ms>` (the duration at position ceil(0.95*n) of all durations sorted ascending, 1-based). Multi-line stack traces belong to the ERROR line before them and are no log lines."""

def t1(d):
    r = random.Random(1); (d / "sales").mkdir()
    for m in range(1, 13):
        rows = ["date,region,product,qty,unit_price"]
        for k in range(80):
            q = str(r.randint(1, 9)); p = f"{r.randint(100, 9999) / 100:.2f}"
            x = r.random()
            if x < 0.04: q = ""
            elif x < 0.06: q = "n/a"
            if r.random() < 0.08: p = '"' + p.replace(".", ",") + '"'
            rows.append(f"2025-{m:02d}-{r.randint(1, 28):02d},{r.choice(['north', 'south', 'east', 'west'])},{r.choice('widget gadget bolt nut lamp cable'.split())},{q},{p}")
            if k == 40 and m % 3 == 0: rows.append("date,region,product,qty,unit_price")
        (d / "sales" / f"2025-{m:02d}.csv").write_text("\n".join(rows) + "\n")

def t2(d):
    r = random.Random(2); (d / "tools").mkdir()
    users = {"data": {"users": [{"id": f"u{i}", "profile": {"name": f"Name {i}"} if i % 7 else {"display": f"Name {i}"}} for i in range(1, 31)]}}
    orders = {"items": [{"order": 1000 + i, "user": {"ref": f"u{r.randint(1, 30)}"}, "amount": (f"{r.randint(100, 99999) / 100:.2f}" if i % 5 else r.randint(1, 900))} for i in range(200)]}
    r.shuffle(orders["items"])
    hide = d / "tools" / ".data"; hide.mkdir()
    (hide / "users").write_text(json.dumps(users)); (hide / "orders").write_text(json.dumps(orders))
    f = d / "tools" / "fetch"
    f.write_text('#!/bin/sh\ncd "$(dirname "$0")"\nsleep 15\n[ -f .data/"$1" ] || { echo "unknown: $1" >&2; exit 2; }\necho "fetch $1" >> .calls\ncat .data/"$1"\n')
    p = d / "tools" / "publish"
    p.write_text('#!/bin/sh\ncd "$(dirname "$0")"\necho "publish $1" >> .calls\ncp ../"$1" .published\necho published\n')
    for x in (f, p): x.chmod(0o755)
    (d / "ledger.txt").write_text("180 71234.10\n195 80111.25\n")

def t3(d):
    (d / "report.py").write_text('''"""Revenue per customer, net of returns, with the discounts of each contract."""
import json
from dataclasses import dataclass, field


@dataclass
class Customer:
    name: str
    tier: str
    lines: list = field(default_factory=list)

    def net(self):
        return sum(line.net() for line in self.lines)


@dataclass
class Line:
    sku: str
    qty: int
    price: float
    discount: float = 0.0
    returned: int = 0

    def net(self):
        return (self.qty - self.returned) * self.price * (1 - self.discount)


TIERS = {"gold": 0.10, "silver": 0.05, "basic": 0.0}


def discount_for(tier, sku, promos):
    base = TIERS.get(tier, 0.0)
    for promo in promos:
        if promo["sku"] == sku and tier in promo["tiers"]:
            base = max(base, promo["discount"])
    return base


def load(path):
    with open(path) as f:
        return json.load(f)


def build(data):
    customers = {}
    for row in data["customers"]:
        customers[row["id"]] = Customer(row["name"], row["tier"])
    promos = data["promos"]
    returns = {}
    for r in data["returns"]:
        returns[r["order"], r["sku"]] = r["qty"]
    for order in data["orders"]:
        customer = customers[order["customer"]]
        for item in order["items"]:
            line = Line(
                item["sku"],
                item["qty"],
                item["price"],
                discount_for(customer.tier, item["sku"], promos),
                returns.get((order["id"], item["sku"]), 0),
            )
            customer.lines.append(line)
    return customers


def merge(customers, aliases):
    """Accounts that belong to one customer are counted once, under the first."""
    out = {}
    for cid, customer in customers.items():
        main = aliases.get(cid, cid)
        if main in out:
            out[main].lines += customer.lines
        else:
            out[cid] = customer
    return out


def main():
    data = load("data.json")
    customers = merge(build(data), data["aliases"])
    total = 0
    for cid in sorted(customers):
        customer = customers[cid]
        if customer.net() > 0 and cid not in data["aliases"]:
            print(f"{customer.name:<12} {customer.net():>9.2f}")
            total += customer.net()
    print(f"TOTAL {total:.2f}")


main()
''')
    data = {"customers": [{"id": "c1", "name": "Acme", "tier": "gold"}, {"id": "c2", "name": "Borek", "tier": "basic"}, {"id": "a9", "name": "Borek GmbH", "tier": "basic"}, {"id": "c3", "name": "Cetin", "tier": "silver"}, {"id": "c4", "name": "Dora", "tier": "basic"}],
        "aliases": {"a9": "c2", "a1": "c4"},
        "promos": [{"sku": "S1", "tiers": ["gold", "silver"], "discount": 0.25}, {"sku": "S9", "tiers": ["basic"], "discount": 0.5}],
        "returns": [{"order": 3, "sku": "S2", "qty": 1}],
        "orders": []}
    data["customers"].insert(0, {"id": "a1", "name": "Dora Ltd", "tier": "basic"})
    o = data["orders"]
    o.append({"id": 1, "customer": "c1", "items": [{"sku": "S1", "qty": 4, "price": 100.0}, {"sku": "S3", "qty": 2, "price": 50.0}]})
    o.append({"id": 2, "customer": "c2", "items": [{"sku": "S2", "qty": 3, "price": 80.0}]})
    o.append({"id": 3, "customer": "c3", "items": [{"sku": "S2", "qty": 6, "price": 80.0}, {"sku": "S3", "qty": 1, "price": 50.0}]})
    o.append({"id": 4, "customer": "a9", "items": [{"sku": "S3", "qty": 3, "price": 50.0}]})
    o.append({"id": 5, "customer": "a1", "items": [{"sku": "S4", "qty": 5, "price": 25.0}]})
    o.append({"id": 6, "customer": "c4", "items": [{"sku": "S2", "qty": 2, "price": 80.0}, {"sku": "S5", "qty": 1, "price": 120.0}]})
    (d / "data.json").write_text(json.dumps(data, indent=1))

def t4(d):
    r = random.Random(4); box = d / "inbox"; box.mkdir()
    (d / "keep.txt").write_text("leave me\n")
    for i in range(46):
        y, m, day = r.choice([2023, 2024]), r.randint(1, 12), r.randint(1, 28)
        stamp = r.choice([f"{y}-{m:02d}-{day:02d}", f"{y}{m:02d}{day:02d}", f"{day:02d}.{m:02d}.{y}"])
        (box / f"{r.choice(['Scan', 'IMG', 'Invoice No', 'note'])} {stamp}{r.choice(['', ' ' + str(i)])}.{r.choice(['PDF', 'jpg', 'txt'])}").write_text(f"file {i}\n")
    for a, b, same in [("Plan 2024-05-01.txt", "plan_2024-05-01.txt", True), ("Memo 2024-06-02.txt", "memo_2024-06-02.txt", False), ("MEMO 2024-06-02.txt", None, False), ("Bill 03.07.2023.pdf", "bill_03.07.2023.PDF", False)]:
        (box / a).write_text("first " + a + "\n")
        if b: (box / b).write_text(("first " + a if same else "second " + b) + "\n")
    for n in ["README", "todo list.txt", "Photo 99.jpg", "v1.2.3 notes.txt", "call 5551234.txt", "order 20249999.txt"]:
        (box / n).write_text(n + "\n")

def t5(d):
    r = random.Random(5); names = [f"{a}{b}" for a in ["core", "net", "ui", "db", "log", "auth", "img", "zip"] for b in ["", "-api", "-lib", "-x", "2"]]
    r.shuffle(names); rows = []
    for i, n in enumerate(names):
        rows.append((n, r.sample(names[:i], min(i, r.randint(0, 3)))))
    g = dict(rows); g[names[20]].append(names[28]); g[names[28]].append(names[20]); g[names[31]].append(names[31])
    items = list(g.items()); r.shuffle(items)
    (d / "deps.txt").write_text("".join(f"{n}: {' '.join(ds)}\n" for n, ds in items))

def t6(d):
    r = random.Random(6); out = []
    for i in range(3000):
        ip = f"10.0.{r.randint(0, 3)}.{r.randint(1, 12)}"
        lvl = r.choices(["INFO", "WARN", "ERROR"], [90, 6, 4])[0]
        out.append(f"2025-02-03T{i // 3600:02d}:{i // 60 % 60:02d}:{i % 60:02d}Z {lvl:<5} {ip} \"GET /{r.choice(['a', 'b/c', 'items?id=' + str(i), 'login'])} HTTP/1.1\" {r.choice([200, 200, 404, 500])} {r.randint(1, 900) + (r.randint(0, 9000) if r.random() < .02 else 0)}ms")
        if lvl == "ERROR" and r.random() < .7:
            out += ["Traceback (most recent call last):", '  File "app.py", line 3, in handle', f"ValueError: ERROR code {i} took 99999ms"]
    (d / "app.log").write_text("\n".join(out) + "\n")

for arm in ("python", "ahsare"):
    for t in TASK:
        d = root / arm / t; d.mkdir(parents=True); globals()[t](d); (d / "TASK.md").write_text(TASK[t] + "\n")
shutil.copytree(root / "python", root / "fresh")
