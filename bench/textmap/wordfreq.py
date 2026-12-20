words = ["the", "of", "and", "to", "in", "is", "that", "it", "was", "for", "on", "are", "as", "with", "his", "they", "at", "be", "this", "from"]
parts = []
for i in range(200000):
    parts.append(words[(i * i + 3 * i) % 20])
    if i % 13 == 0:
        parts.append(f"w{i % 5000}")
text = " ".join(parts)
counts = {}
for w in text.split(" "):
    counts[w] = counts.get(w, 0) + 1
ranked = sorted(counts, key=lambda k: (-counts[k], k))
print(len(counts), "[" + ", ".join('"' + r + '"' for r in ranked[0:5]) + "]", counts[ranked[0]], counts[ranked[9]])
