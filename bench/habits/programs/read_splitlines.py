with open("p.txt", "w") as f:
    f.write("x=1\ny=2\n")
with open("p.txt") as f:
    lines = f.read().splitlines()
pairs = dict(line.split("=") for line in lines)
print(pairs["y"], len(lines))
