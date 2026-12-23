# Python's `%` formatting, written out and held in a name (docs/DESIGN_V85.md).
ROW = "%-10s %6d %9.2f %5.1f%%"
out = []
for i in range(200000):
    name = "item%03d" % (i % 997)
    out.append(ROW % (name, i, i / 7, (i % 1000) / 10))
print(len(out), out[0], out[-1])
print("%d lines, %s last" % (len(out), out[-1].split()[0]))
