with open("h.txt", "w") as f:
    f.write("header\nbody\n")
with open("h.txt") as f:
    first = f.readline().strip()
    rest = f.read().strip()
print(first, rest)
