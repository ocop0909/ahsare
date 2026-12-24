# 500,000 calls of functions made by another function, each holding one value.
def make(k):
    def f(x):
        return x * k
    return f


fs = [make(i) for i in range(100)]
s = 0
for i in range(5000):
    for f in fs:
        s += f(i)
print(s)
