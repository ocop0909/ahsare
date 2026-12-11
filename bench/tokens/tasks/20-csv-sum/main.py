text = "name,qty\napple,3\npear,5\nplum,2"
total = 0
for line in text.splitlines()[1:]:
    name, qty = line.split(",")
    total += int(qty)
    print(f"{name}: {qty}")
print(f"total: {total}")
