m = {}
for i in range(200000):
    m[f"key{(i * 7919) % 200000}"] = i
hits = 0
for i in range(200000):
    if f"key{i}" in m:
        hits += m[f"key{i}"] % 7
for i in range(200000):
    m[f"key{i}"] += 1
total = 0
first = ""
for k, v in sorted(m.items()):
    if first == "":
        first = k
    total += v
for i in range(100000):
    del m[f"key{i * 2}"]
print(hits, total, first, len(m), str("key1" in m).lower(), str("key2" in m).lower())
