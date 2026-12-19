with open("notes.txt", "w") as f:
    f.write("alpha\nbeta\n")
with open("notes.txt") as f:
    text = f.read()
print(len(text), text.split("\n")[1])
