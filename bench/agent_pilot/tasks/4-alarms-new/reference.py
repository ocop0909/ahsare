import json

config = json.load(open("config.json", encoding="utf-8"))
threshold, cooldown = config["threshold"], config["cooldown_ms"]
last = None
count = 0
for line in open("readings.txt", encoding="utf-8").read().split("\n"):
    if not line.strip():
        continue
    t, v = (int(x) for x in line.split())
    if v >= threshold and (last is None or t - last >= cooldown):
        print(f"ALARM {t} {v}")
        last = t
        count += 1
print(f"alarms={count}")
