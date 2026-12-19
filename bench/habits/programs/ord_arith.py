def shift(c, n):
    return chr((ord(c) - ord("a") + n) % 26 + ord("a"))
print("".join(shift(c, 1) for c in "abz"), ord("A"))
