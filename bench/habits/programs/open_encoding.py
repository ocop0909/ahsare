with open("t.txt", "w", encoding="utf-8") as f:
    f.write("çay\n")
with open("t.txt", "r", encoding="utf-8") as f:
    word = f.read().strip()
print(word, len(word))
