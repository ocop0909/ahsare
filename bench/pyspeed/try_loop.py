# 300,000 passes of a loop whose try takes a raised ValueError every tenth pass.
s = 0
for i in range(300000):
    try:
        if i % 10 == 0:
            raise ValueError("x")
        s += i
    except ValueError:
        s -= 1
print(s)
