import desk

def all_pages(fn, **kw):
    out = []
    page = None
    while True:
        r = fn(page=page, **kw) if page is not None else fn(**kw)
        out.extend(r["items"])
        page = r.get("next_page")
        if not page:
            break
    return out

custs = all_pages(desk.search_customers, city="Izmir")
print("customers", len(custs), set(c["city"] for c in custs))
custs = [c for c in custs if c["city"] == "Izmir"]
res = []
for c in custs:
    orders = all_pages(desk.list_orders, customer_id=c["id"], status="paid")
    orders = [o for o in orders if o["status"] == "paid" and o["customer_id"] == c["id"]]
    tot = round(sum(o["total"] for o in orders), 2)
    res.append((tot, c["id"], len(orders)))
res.sort(reverse=True)
print(res[:8])
for tot, cid, n in res[:5]:
    t = all_pages(desk.search_tickets, customer_id=cid, status="open")
    t = [x for x in t if x["status"] == "open" and x["customer_id"] == cid]
    print(f"{cid} {tot:.2f} {len(t)}")
