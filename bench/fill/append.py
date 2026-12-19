# A list filled one item at a time: 2000000 Ints, 500000 Floats and the even numbers
# below 1000000 picked by a test.
xs = []
for i in range(2000000):
    xs.append(i * 2)
fs = []
for i in range(500000):
    fs.append(i * 0.5)
evens = []
for i in range(1000000):
    if i % 2 == 0:
        evens.append(i)
s = 0
for x in evens:
    s += x
print(len(xs), xs[1999999], len(fs), fs[499999], len(evens), s)
