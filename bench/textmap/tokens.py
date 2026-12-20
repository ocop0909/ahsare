words = ["alpha", "be", "gamma", "delta", "epsilon", "z", "omega", "kappa"]
parts = []
for i in range(150000):
    parts.append(words[(i * 7) % 8])
text = " ".join(parts)
count = 0
total = 0
longest = ""
start = 0
i = 0
n = len(text)
while i <= n:
    if i == n or text[i] == " ":
        word = text[start:i]
        count += 1
        total += len(word)
        if len(word) > len(longest):
            longest = word
        start = i + 1
    i += 1
print(n, count, total, longest)
