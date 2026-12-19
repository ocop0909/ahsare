import desk, json

def all_pages(fn, **kw):
    out = []; page = None; seen = set()
    while True:
        r = fn(page=page, **kw) if page is not None else fn(**kw)
        out.extend(r["items"])
        np = r.get("next_page")
        if np is None or np in seen:
            print("pages done", fn.__name__, kw, "total", r.get("total"), "got", len(out))
            return out
        seen.add(np); page = np

kitchen = {p["id"]: p for p in all_pages(desk.list_products, category="kitchen")}
print("kitchen", sorted(kitchen))
allp = all_pages(desk.list_products)
cats = {p["id"]: p["category"] for p in allp}
print("all products", len(allp), "kitchen by all list", sorted(k for k, c in cats.items() if c == "kitchen"))

orders = all_pages(desk.list_orders, status="paid", from_="2026-10-25", to="2026-12-05")
print("statuses", set(o["status"] for o in orders))
print("dates sample", sorted(set(o["date"] for o in orders))[:3], sorted(set(o["date"] for o in orders))[-3:])
nov = [o for o in orders if str(o["date"])[:7] == "2026-11" and o["status"] == "paid"]
ids = {o["id"] for o in nov}
print("nov paid", len(nov), "unique", len(ids))

qty = {}; n = 0; unknown = set()
for oid in sorted(ids):
    o = desk.get_order(oid)
    if o["status"] != "paid" or str(o["date"])[:7] != "2026-11":
        print("mismatch", oid, o["status"], o["date"]); continue
    has = False
    for it in o["items"]:
        pid = it["product_id"]
        if pid not in cats: unknown.add(pid)
        if pid in kitchen or cats.get(pid) == "kitchen":
            qty[pid] = qty.get(pid, 0) + it["quantity"]; has = True
    n += has
for pid in unknown:
    try:
        p = desk.get_product(pid); print("unknown", pid, p["category"])
    except desk.ToolError as e:
        print("unknown err", pid, e)
print(sorted(qty.items(), key=lambda x: (-x[1], x[0])))
print("orders", n)
