# Matrices multiplied the way Python programmers write it: a row and a column met with
# `sum(x * y for x, y in zip(row, col))`.
def matmul(a, b):
    n, m, p = len(a), len(b), len(b[0])
    bt = [[b[k][j] for k in range(m)] for j in range(p)]
    return [[sum(x * y for x, y in zip(row, col)) for col in bt] for row in a]
N = 90
a = [[(i * j + 1) % 7 for j in range(N)] for i in range(N)]
b = [[(i + 2 * j) % 5 for j in range(N)] for i in range(N)]
c = matmul(a, b)
for _ in range(2):
    c = matmul(c, b)
    c = [[v % 1000 for v in row] for row in c]
print(sum(map(sum, c)))
