import re

counts = {}
for line in open("access.log", encoding="utf-8", newline="").read().split("\n"):
    parts = re.split(r"\s+", line.strip())
    if len(parts) < 3:
        continue
    method, path, status = parts[0], parts[1], parts[2]
    if method != "GET" and method != "POST":
        continue
    key = path + " " + status
    counts[key] = counts.get(key, 0) + 1
for key in sorted(counts):
    print(key + " " + str(counts[key]))
print("total " + str(sum(counts.values())))
