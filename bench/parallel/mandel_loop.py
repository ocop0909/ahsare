def row(y, w, h):
    out = 0
    for x in range(w):
        cr = 3.0 * x / w - 2.0
        ci = 2.0 * y / h - 1.0
        zr = 0.0
        zi = 0.0
        k = 0
        while k < 200 and zr * zr + zi * zi < 4.0:
            zr, zi = zr * zr - zi * zi + cr, 2.0 * zr * zi + ci
            k += 1
        out += k
    return out
w = 1200
h = 900
rows = []
for y in range(h):
    rows.append(row(y, w, h))
print(sum(rows), max(rows))
