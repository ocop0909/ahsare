total = 0
for line in ["12", "", "x", "30", "-5"]:
    if not line:
        continue
    try:
        n = int(line)
    except ValueError:
        continue
    if n < 0:
        continue
    total += n
print(f"total: {total}")
