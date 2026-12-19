import desk, collections
def allpages(f, **kw):
    out=[]; p=None
    while True:
        r=f(page=p, **kw) if p else f(**kw)
        out+=r['items']
        if not r.get('next_page'): break
        p=r['next_page']
    return out
cs=[c for c in allpages(desk.search_customers) if c['city'].strip().lower()=='izmir']
ids={c['id'] for c in cs}
orders=allpages(desk.list_orders, status="paid")
print(len(orders), collections.Counter(o['status'] for o in orders))
tot=collections.defaultdict(float); seen=set()
for o in orders:
    if o['id'] in seen: continue
    seen.add(o['id'])
    if o['customer_id'] in ids and o['status']=='paid': tot[o['customer_id']]+=o['total']
top=sorted(tot.items(), key=lambda x:-x[1])[:7]
print(top)
for cid,t in top:
    tk=allpages(desk.search_tickets, customer_id=cid, status="open")
    print(cid, f"{t:.2f}", len([x for x in tk if x['status']=='open' and x['customer_id']==cid]), len(tk))
