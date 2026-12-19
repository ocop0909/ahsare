rows = [("a", 1), ("b", 2)]
with open("out.csv", "w") as out:
    for name, n in rows:
        out.write(f"{name},{n}\n")
with open("out.csv") as f:
    print(f.read().strip().split("\n"))
