# A loop over a map's pairs whose call works on the value: each document is scored on its
# own, keyed by its name.
def score(text):
    h = 0
    for ch in text:
        h = (h * 131 + ord(ch)) % 1000000007
    vowels = 0
    for ch in text:
        if ch in "aeiou":
            vowels += 1
    return h % 1000 + vowels

docs = {}
for i in range(3000):
    docs["doc" + str(i)] = ("lorem ipsum dolor sit amet " * (20 + i % 40)) + str(i)
report = []
for name, text in docs.items():
    report.append(score(text))
print(len(report), sum(report), max(report))
