import json
import sys

events = json.load(open("events.json", encoding="utf-8"))
last_kept = {}
previous = None
for i, event in enumerate(events):
    if "event_time_ms" not in event:
        sys.exit(f"event {i}: missing event_time_ms")
    t = event["event_time_ms"]
    if previous is not None and t < previous:
        sys.exit(f"event {i} is late")
    previous = t
    key = event["event_id"]
    if key not in last_kept or t - last_kept[key] >= 100:
        print(f"{key} {t}")
        last_kept[key] = t
