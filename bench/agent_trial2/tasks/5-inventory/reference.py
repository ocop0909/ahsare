stock = {}
waiting = []          # order ids, oldest first
orders = {}           # id -> {"items": {...}, "state": "waiting" | "filled" | "gone"}
def can_fill(items):
    return all(stock.get(item, 0) >= qty for item, qty in items.items())
def fill(oid):
    for item, qty in orders[oid]["items"].items():
        stock[item] -= qty
    orders[oid]["state"] = "filled"
    print(f"filled {oid}")
def retry():
    for oid in list(waiting):
        if can_fill(orders[oid]["items"]):
            waiting.remove(oid)
            fill(oid)
for line in open("log.txt").read().split("\n"):
    f = line.split(" ")
    if not line.strip():
        continue
    if f[0] == "stock":
        stock[f[1]] = stock.get(f[1], 0) + int(f[2])
        retry()
    elif f[0] == "order":
        items = {f[i]: int(f[i + 1]) for i in range(2, len(f), 2)}
        orders[f[1]] = {"items": items, "state": "waiting"}
        if can_fill(items):
            fill(f[1])
        else:
            waiting.append(f[1])
            print(f"waiting {f[1]}")
    elif f[0] == "cancel":
        o = orders.get(f[1])
        if o is None or o["state"] == "gone":
            print(f"unknown {f[1]}")
        elif o["state"] == "waiting":
            waiting.remove(f[1])
            o["state"] = "gone"
            print(f"cancelled {f[1]}")
        else:
            for item, qty in o["items"].items():
                stock[item] = stock.get(item, 0) + qty
            o["state"] = "gone"
            print(f"returned {f[1]}")
            retry()
    elif f[0] == "report":
        print("stock:" + "".join(f" {k}={v}" for k, v in sorted(stock.items()) if v > 0))
        print("waiting:" + "".join(f" {oid}" for oid in waiting))
