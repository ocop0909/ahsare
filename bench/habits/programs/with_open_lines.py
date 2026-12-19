with open("rows.txt", "w") as f:
    f.write("3 4\n5 6\n")
total = 0
with open("rows.txt") as f:
    for line in f:
        a, b = line.strip().split()
        total += int(a) * int(b)
print(total)
