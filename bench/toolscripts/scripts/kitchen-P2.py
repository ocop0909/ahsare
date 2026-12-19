import desk, collections
def allpages(f, **kw):
    out=[];pg=1
    while pg:
        r=f(page=pg, **kw); out+=r['items']; pg=r['next_page']
    return out, r['total']
kp, kt = allpages(desk.list_products, category="kitchen")
print("kitchen", len(kp), kt)
kitchen={p['id'] for p in kp if p['category']=='kitchen'}
o1,t1=allpages(desk.list_orders, status="paid", from_="2026-10-31", to="2026-12-01")
print("wide", len(o1), t1)
o2,t2=allpages(desk.list_orders, status="paid", from_="2026-11-01", to="2026-11-30")
print("narrow", len(o2), t2)
orders={o['id']:o for o in o1+o2 if o['status']=='paid' and '2026-11-01'<=o['date'][:10]<='2026-11-30'}
print("orders", len(orders), len(set(o['id'] for o in o2)))
q=collections.Counter(); n=0
for oid in sorted(orders):
    d=desk.get_order(oid)
    assert d['status']=='paid' and '2026-11-01'<=d['date'][:10]<='2026-11-30', d
    has=False
    for it in d['items']:
        if it['product_id'] in kitchen:
            q[it['product_id']]+=it['quantity']; has=True
    n+=has
top=sorted(q.items(), key=lambda x:(-x[1],x[0]))
print(top)
print("orders", n)
