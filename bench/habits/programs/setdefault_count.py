counts = {}
for w in ["a", "b", "a"]:
    counts.setdefault(w, 0)
    counts[w] += 1
print(counts)
