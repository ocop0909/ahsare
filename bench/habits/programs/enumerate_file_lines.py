with open("e.txt", "w") as f:
    f.write("a\nb\n")
with open("e.txt") as f:
    for i, line in enumerate(f, 1):
        print(i, line.rstrip("\n"))
