import re
pat = re.compile(r"(\d+)-(\d+)-(\d+) (\w+) user=(\w+) ms=(\d+)")
levels = ["INFO", "WARN", "ERROR"]
lines = [f"2024-01-{i % 28 + 1:02d} {levels[i % 3]} user=u{i % 50} ms={i % 997}" for i in range(200000)]
total = {}
for line in lines:
    m = pat.match(line)
    if m and m.group(4) != "INFO":
        total[m.group(5)] = total.get(m.group(5), 0) + int(m.group(6))
words = re.findall(r"[a-z]+", " ".join(lines[:20000]))
print(len(total), max(total.values()), len(words))
