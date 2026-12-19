# The Python twin of long.ahs.
def work(n):
    total = 0.0
    for i in range(n):
        total = total + (i % 7) * 0.5
    return total


acc = 0.0
for k in range(300):
    acc = acc + work(400000)
print(int(acc) if acc == int(acc) else acc)
