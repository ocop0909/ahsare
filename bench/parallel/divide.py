# Divide and conquer: a tree of objects summed by a function that calls itself on both
# halves, and a merge sort of a list.
class Node:
    def __init__(self, v, left, right):
        self.v = v
        self.left = left
        self.right = right

def build(lo, hi):
    if lo >= hi:
        return None
    m = (lo + hi) // 2
    return Node(m, build(lo, m), build(m + 1, hi))

def weight(n):
    if n is None:
        return 0
    return n.v % 7 + weight(n.left) + weight(n.right)

def merge(a, b):
    out = []
    i = 0
    j = 0
    while i < len(a) and j < len(b):
        if a[i] <= b[j]:
            out.append(a[i])
            i += 1
        else:
            out.append(b[j])
            j += 1
    return out + a[i:] + b[j:]

def msort(xs):
    if len(xs) <= 1:
        return xs
    m = len(xs) // 2
    return merge(msort(xs[:m]), msort(xs[m:]))

tree = build(0, 200000)
data = [(i * 7919) % 100003 for i in range(100000)]
s = msort(data)
print(weight(tree), s[:3], s[-1])
