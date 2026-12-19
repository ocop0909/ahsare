with open("names.txt", "w") as f:
    f.write("ada\nbob\ncy\n")
with open("names.txt", "r") as f:
    lines = f.readlines()
names = [ln.strip() for ln in lines]
print(len(lines), names)
