words = "the cat the dog a cat".split()
print(sorted(set(words)), {w: words.count(w) for w in sorted(set(words))})
print(" ".join(w.capitalize() for w in words), words[::-1][:2])
print(dict(zip("abc", range(3))), [x for xs in [[1], [2, 3]] for x in xs])
print(max(words, key=len), any(w == "dog" for w in words), list(filter(None, ["", "a"])))
a, b = 3, 4
print(f"{a + b = }", f"{a/b:.3f}", a if a > b else b, not a)
print(*[1, 2, 3], sep=",")
