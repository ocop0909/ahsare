# Counted while loops, the way many programs walk a list: a score per word to a list, and
# the best score over another pass.
def score(word):
    total = 0
    for ch in word * 40:
        if ch in "aeiou":
            total += ord(ch)
        else:
            total -= 1
    return total

words = ["w" + str(i * 7919 % 10007) + "aebcidofu"[i % 9:] for i in range(3000)]
out = []
i = 0
while i < len(words):
    out.append(score(words[i]))
    i += 1
best = 0
j = 0
n = len(words)
while j < n:
    s = score(words[j][::-1])
    if s > best:
        best = s
    j += 1
print(sum(out), best, i, j)
