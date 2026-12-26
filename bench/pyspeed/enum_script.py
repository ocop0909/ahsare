# Loops at the top of a script that take each item with its place, as a quick script
# writes them: pairs of numbers that add up to a target, found with a map of seen values.
nums = [(i * 7919) % 100003 for i in range(200000)]
seen = {}
pairs = 0
i = -1
for i, x in enumerate(nums):
    want = 100003 - x
    if want in seen:
        pairs += 1
    seen[x] = i
print(pairs, i)
