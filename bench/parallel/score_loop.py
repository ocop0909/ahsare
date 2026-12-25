# A loop over a list (not a range) whose call works on one element and changes nothing:
# each text is scored on its own, the totals are kept in the loop.
def score(text):
    h = 0
    for ch in text:
        h = (h * 131 + ord(ch)) % 1000000007
    vowels = 0
    for ch in text:
        if ch in "aeiou":
            vowels += 1
    return h % 1000 + vowels

texts = []
for i in range(3000):
    texts.append(("lorem ipsum dolor sit amet " * (20 + i % 40)) + str(i))
total = 0
best = 0
for t in texts:
    s = score(t)
    total += s
    if s > best:
        best = s
print(total, best)
