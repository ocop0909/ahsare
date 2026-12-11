from collections import Counter

text = "the quick brown fox jumps over the lazy dog the fox"
for word, count in sorted(Counter(text.split()).items()):
    print(f"{word}: {count}")
