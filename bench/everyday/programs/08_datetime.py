from datetime import datetime, timedelta, date
d = datetime.strptime("2026-03-01 10:30:00", "%Y-%m-%d %H:%M:%S")
print(d + timedelta(days=30, hours=5))
print((date(2026, 12, 31) - date(2026, 1, 1)).days)
print(d.strftime("%d/%m/%Y"), d.isoformat(), d.weekday())
print(datetime.fromisoformat("2026-01-02T03:04:05").year)
