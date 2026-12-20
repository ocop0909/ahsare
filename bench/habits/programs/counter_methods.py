from collections import Counter
words = "the cat and the hat and the bat".split()
c = Counter(words)
print(c["the"], c["dog"], c.most_common(1)[0][0], c.total())
c.update(["dog", "dog"])
print(c["dog"], sum(c.values()))
