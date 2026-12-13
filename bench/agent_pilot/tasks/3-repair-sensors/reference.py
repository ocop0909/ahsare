lines = open("readings.csv", encoding="utf-8", newline="").read().split("\n")
stats = {}
for line in lines[1:]:
    line = line.strip()
    if line == "":
        continue
    sensor, value = line.split(",")
    value = int(value)
    if sensor not in stats:
        stats[sensor] = {"count": 0, "min": value, "max": value, "total": 0}
    st = stats[sensor]
    st["count"] += 1
    st["min"] = min(st["min"], value)
    st["max"] = max(st["max"], value)
    st["total"] += value
for sensor in sorted(stats):
    st = stats[sensor]
    print(f"{sensor} count={st['count']} min={st['min']} max={st['max']} total={st['total']}")
