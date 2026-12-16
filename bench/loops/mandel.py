size = 200
inside = 0
for py in range(size):
    for px in range(size):
        cr = float(px) / size * 3.0 - 2.0
        ci = float(py) / size * 2.0 - 1.0
        zr = 0.0
        zi = 0.0
        k = 0
        while k < 50 and zr * zr + zi * zi <= 4.0:
            t = zr * zr - zi * zi + cr
            zi = 2.0 * zr * zi + ci
            zr = t
            k += 1
        if k == 50:
            inside += 1
print(inside)
