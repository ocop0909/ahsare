# A text of 40,000 records taken apart by words: punctuation cut off with strip, keys and
# values split at "=", counts kept in a map, the five largest printed.
text = " ".join(f"word{i % 97} Item{i % 13}, value={i * 3 % 101}." for i in range(40000))
counts = {}
for raw in text.split():
    w = raw.strip(".,").lower()
    if "=" in w:
        k, v = w.split("=")
        counts[k] = counts.get(k, 0) + int(v)
    else:
        counts[w] = counts.get(w, 0) + 1
top = sorted(counts.items(), key=lambda kv: (-kv[1], kv[0]))[:5]
print(len(counts), top)
print(", ".join(f"{k}:{v:.1f}" for k, v in top))
