orders = [{"id": 1, "total": 10.5, "status": "paid"}, {"id": 2, "total": 4.0, "status": "open"}]
paid = [o for o in orders if o["status"] == "paid"]
print(len(paid), sum(o["total"] for o in paid))
