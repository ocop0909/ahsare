import desk, json, time
from collections import Counter
def call(f, **kw):
    for i in range(8):
        try: return f(**kw)
        except desk.ToolError as e:
            print("ERR", f.__name__, kw, e); time.sleep(1+i)
    raise SystemExit("fail")
def allpages(f, **kw):
    out=[]; pg=1; seen=set()
    while pg:
        r=call(f, page=pg, **kw)
        out+=r["items"]
        if pg in seen: break
        seen.add(pg); pg=r.get("next_page")
    return out, r.get("total")
kp, kt = allpages(desk.list_products, category="kitchen")
kitchen={p["id"] for p in kp if p["category"]=="kitchen"}
print("kitchen", len(kitchen), kt)
f, ft = allpages(desk.list_orders, status="paid", from_="2026-09-01", to="2026-12-31")
a, at = allpages(desk.list_orders, status="paid")
ids_f={o["id"] for o in f}
loc=[o for o in a if o["status"]=="paid" and "2026-09-01"<=o["date"][:10]<="2026-12-31"]
ids_l={o["id"] for o in loc}
print("filtered", len(f), len(ids_f), ft, "all", len(a), at, "local", len(ids_l))
print("diff f-l", sorted(ids_f-ids_l)[:10], "l-f", sorted(ids_l-ids_f)[:10])
print(sorted({o["date"] for o in a})[:3], sorted({o["date"] for o in a})[-3:])
q=Counter(); n=0; other=set()
for oid in sorted(ids_l):
    o=call(desk.get_order, id=oid)
    if o["status"]!="paid" or not ("2026-09-01"<=o["date"][:10]<="2026-12-31"):
        print("mismatch", oid, o["status"], o["date"]); continue
    has=False
    for it in o["items"]:
        if it["product_id"] in kitchen:
            q[it["product_id"]]+=it["quantity"]; has=True
        else: other.add(it["product_id"])
    n+=has
print(sorted(q.items(), key=lambda x:(-x[1],x[0]))[:6]); print("orders", n)
print("nonkitchen ids sample", sorted(other)[:20])
