counts = {}
for i in range(500000):
    key = f"w{(i * 31) % 997}"
    counts[key] = counts.get(key, 0) + 1
top = 0
for key, value in counts.items():
    if value > top:
        top = value
print(len(counts), top, counts["w0"])
