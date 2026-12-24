# Rows as dicts, the adults kept, their names grouped by city with setdefault.
rows = [{"name": "n" + str(i), "age": i % 90, "city": "c" + str(i % 50)} for i in range(200000)]
adults = [r for r in rows if r["age"] >= 18]
by_city = {}
for r in adults:
    by_city.setdefault(r["city"], []).append(r["name"])
print(len(adults), len(by_city), max(len(v) for v in by_city.values()))
