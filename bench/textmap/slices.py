# A 256,000-character Turkish text cut into words by position, then read through a function.
text = "çalışkan öğrenci şarkı söylüyor " * 8000
words = 0
letters = 0
i = 0
n = len(text)
while i < n:
    j = i
    while j < n and text[j] != " ":
        j += 1
    letters += len(text[i:j])
    words += 1
    i = j + 1


def word_at(t, at):
    end = at
    while end < len(t) and t[end] != " ":
        end += 1
    return t[at:end]


longest = 0
for k in range(2000):
    w = word_at(text, k * 128)
    if len(w) > longest:
        longest = len(w)
print(words, letters, longest)
