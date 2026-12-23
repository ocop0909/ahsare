from datetime import datetime, timedelta
start = datetime(2024, 1, 1, 8, 0, 0)
by_day = {}
for i in range(100000):
    t = start + timedelta(minutes=7 * i)
    line = t.strftime("%Y-%m-%d %H:%M:%S")
    back = datetime.strptime(line, "%Y-%m-%d %H:%M:%S")
    key = back.strftime("%a %d %b")
    by_day[key] = by_day.get(key, 0) + 1
print(len(by_day), sorted(by_day.items())[:3], back.isoformat())
