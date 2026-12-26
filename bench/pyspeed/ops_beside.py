# A class that takes + beside a loop of plain numbers: every + of the program goes through
# the class's operator function, and two numbers must not pay for it.
class Money:
    def __init__(self, c):
        self.c = c
    def __add__(self, o):
        return Money(self.c + o.c)
total = Money(0)
for i in range(1000):
    total = total + Money(i)
s = 0
for i in range(1000000):
    s = s + i * 3
print(total.c, s)
