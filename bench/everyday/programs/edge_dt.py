from datetime import datetime, date, timedelta, timezone
d = datetime(2024, 2, 28, 23, 59, 59, 5)
print(d + timedelta(seconds=1), d - timedelta(days=60), repr(timedelta(days=-1, hours=3)), timedelta(hours=-1))
print(datetime(2024, 1, 31, tzinfo=timezone.utc).isoformat(), datetime.fromisoformat("2024-01-31T10:00:00+03:00") - datetime(2024, 1, 31, tzinfo=timezone.utc))
print(date(2024, 12, 30).isocalendar()[1], date(2024, 2, 29).replace(year=2023, day=1), d.date(), d.time(), d.replace(microsecond=0))
print(f"{d:%Y/%m/%d %H:%M}", d.strftime("%A %B %-d %j %U"), datetime.strptime("3 Mar 2024", "%d %b %Y"))
print((date(2024, 3, 1) - date(2024, 2, 1)).days, timedelta(minutes=90) / 2, timedelta(hours=1) // timedelta(minutes=7), sum([timedelta(1), timedelta(2)], timedelta()))
print(d.year, d.hour, d.microsecond, d > datetime(2020, 1, 1), max(date(2020, 1, 1), date(2021, 1, 1)))
for bad in ["2024-13-01", "x"]:
    try:
        datetime.strptime(bad, "%Y-%m-%d")
    except ValueError as e:
        print(e)
print(datetime.fromtimestamp(0, tz=timezone.utc), datetime(2024, 1, 1, tzinfo=timezone.utc).timestamp())
x = 10 - 3
y = {1, 2} - {2}
print(x, y)
