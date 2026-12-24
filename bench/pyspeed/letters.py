# The letters of a long text counted with ch.isalpha() and cnt.get(ch, 0) + 1.
text = "the quick brown fox jumps over the lazy dog " * 20000
cnt = {}
for ch in text:
    if ch.isalpha():
        cnt[ch] = cnt.get(ch, 0) + 1
print(sorted(cnt.items())[:3])
