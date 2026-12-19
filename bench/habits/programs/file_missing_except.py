try:
    with open("no_such_file.txt") as f:
        text = f.read()
except FileNotFoundError:
    text = ""
print("empty" if text == "" else "found")
