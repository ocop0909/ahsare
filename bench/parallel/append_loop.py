# A loop over a list held in a name whose body appends the result of a call that works on
# one element: the usual way to write a map as a loop.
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
scores = []
for t in texts:
    scores.append(score(t))
print(len(scores), sum(scores), max(scores))
