class Counter:
    def __init__(self, start=0):
        self.n = start

    def bump(self, by=1):
        self.n += by
        return self.n

c = Counter()
c.bump()
print(c.bump(5), c.n)
