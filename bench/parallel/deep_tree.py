# A tree of 300,000 records summed by a function that calls itself on both halves: built,
# the two calls go side by side however deep the tree.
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
    s = 0
    for k in range(20):
        s = (s + n.v * k) % 7
    return s + weight(n.left) + weight(n.right)

tree = build(0, 300000)
print(weight(tree), weight(tree))
