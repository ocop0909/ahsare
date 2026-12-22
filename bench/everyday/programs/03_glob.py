import glob, json
rows = []
for path in sorted(glob.glob("data/*.json")):
    with open(path) as f:
        rows.extend(json.load(f))
print(json.dumps(rows, indent=2, sort_keys=True))
