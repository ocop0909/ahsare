# 100,000 points sorted by a key that is a tuple of two whole numbers.
pts = [[i % 100, i // 100] for i in range(100000)]
pts.sort(key=lambda p: (p[1], -p[0]))
print(pts[0], pts[-1], len(pts))
