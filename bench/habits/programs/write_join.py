lines = ["a", "b", "c"]
with open("j.txt", "w") as f:
    f.write("\n".join(lines) + "\n")
print(len(open("j.txt").read()))
