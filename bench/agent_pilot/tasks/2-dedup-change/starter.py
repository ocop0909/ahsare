import json
import sys

events = json.load(open("events.json", encoding="utf-8"))
last = None
for i, event in enumerate(events):
    if "event_time_ms" not in event:
        sys.exit(f"event {i}: missing event_time_ms")
    t = event["event_time_ms"]
    if last is not None and t < last:
        sys.exit(f"event {i} is late")
    if last is None or t - last >= 100:
        print(f"{event['event_id']} {t}")
    last = t
