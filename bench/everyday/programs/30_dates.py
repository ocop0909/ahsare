from datetime import date, datetime, timedelta
start = date(2026, 1, 30)
for i in range(3):
    d = start + timedelta(weeks=i)
    print(d, d.strftime("%a"), d.month)
a = datetime(2026, 3, 1, 12)
b = datetime(2026, 3, 3, 13, 30)
delta = b - a
print(delta, delta.days, delta.total_seconds() / 3600)
print(a < b, max(a, b).isoformat())
print(sorted([date(2026, 5, 1), date(2025, 5, 1)])[0])
