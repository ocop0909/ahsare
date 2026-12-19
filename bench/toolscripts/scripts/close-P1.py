import desk
r=desk.search_customers(segment="inactive"); print('ctotal',r['total'])
r=desk.search_tickets(status="open",priority="low"); print('ttotal',r['total'])
cand=["T00193","T00253","T00254","T00255","T00286"]
ok=[]
for i in cand:
    t=desk.get_ticket(i); c=desk.get_customer(t['customer_id'])
    good=t['status']=='open' and t['priority']=='low' and t['opened']<'2026-06-01' and c['segment']=='inactive'
    print(i,t['status'],t['priority'],t['opened'],c['segment'],good)
    if good: ok.append(i)
for i in ok:
    desk.close_ticket(i,"closed: inactive customer")
print("closed",len(ok)," ".join(sorted(ok)))
