import json
import sys

events = json.load(open("events.json", encoding="utf-8"))
last_seen = {}
latest = None
for i, event in enumerate(events):
    if "ts" not in event:
        sys.exit(f"event {i}: missing ts")
    ms = round(event["ts"] * 1000)
    if latest is not None and ms < latest:
        continue
    latest = ms
    key = json.dumps(event["id"])
    if key not in last_seen or ms - last_seen[key] > 2000:
        print(f"{event['id']} {ms}")
    last_seen[key] = ms
