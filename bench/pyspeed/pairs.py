# 300,000 small tuples made in a comprehension, then summed through a generator.
pairs = [(i, i % 7) for i in range(300000)]
print(sum(a * b for a, b in pairs))
