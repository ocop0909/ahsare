rows = []
for i in range(100000):
    rows.append(f"  item-{i % 977}, {i * 3}, {'true' if i % 2 == 0 else 'false'}  ")
text = "\n".join(rows)
kept = 0
same = 0
chars = 0
prev = ""
for line in text.split("\n"):
    cells = line.strip().split(", ")
    name = cells[0].replace("item-", "").upper()
    if cells[2] == "true":
        kept += 1
    if name == prev:
        same += 1
    prev = name
    chars += len(name)
print(kept, same, chars, len(text))
