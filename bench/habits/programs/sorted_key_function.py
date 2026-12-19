def by_len(s):
    return len(s)
print(sorted(["ccc", "a", "bb"], key=by_len), max(["ccc", "a"], key=len))
