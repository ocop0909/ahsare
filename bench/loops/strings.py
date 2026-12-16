total = 0
longest = 0
for i in range(200000):
    line = f"{i},{i * 2},{i % 7}"
    parts = line.split(",")
    total += int(parts[1]) + int(parts[2])
    if len(line) > longest:
        longest = len(line)
print(total, longest)
