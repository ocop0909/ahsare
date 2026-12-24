# Sets of whole numbers built, joined, met and taken from one another.
a = set(range(0, 600000, 2))
b = set(range(0, 600000, 3))
both = a & b
either = a | b
only_a = a - b
odd = either ^ both
print(len(both), len(either), len(only_a), len(odd))
print(sorted(both)[:5], max(either), min(only_a))
