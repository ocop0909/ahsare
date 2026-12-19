def slot(gap, last):
    if gap < 0:
        return 0
    if gap > last:
        return last
    return gap

def prime_flags(limit):
    flags = [True] * limit
    flags[0] = False
    flags[1] = False
    i = 2
    while i * i < limit:
        if flags[i]:
            j = i * i
            while j < limit:
                flags[j] = False
                j += i
        i += 1
    return flags

def mandelbrot_row(y, width, height, limit):
    row = ""
    for x in range(width):
        cr = 3.0 * x / width - 2.2
        ci = 2.4 * y / height - 1.2
        zr = 0.0
        zi = 0.0
        steps = 0
        while steps < limit and zr * zr + zi * zi < 4.0:
            t = zr * zr - zi * zi + cr
            zi = 2.0 * zr * zi + ci
            zr = t
            steps += 1
        if steps == limit:
            row += "#"
        elif steps > 12:
            row += "+"
        elif steps > 6:
            row += "."
        else:
            row += " "
    return row

def main():
    limit = 5000000
    flags = prime_flags(limit)

    # How far is each prime from the one before it? `slot` is proved to stay inside
    # `counts`, so the write below can never leave the list.
    counts = [0] * 31
    primes = 1
    largest = 2
    for n in range(3, limit):
        if flags[n]:
            counts[slot(n - largest, 30)] += 1
            primes += 1
            largest = n
    print(f"{primes} primes below {limit}, the largest is {largest}")
    common = sorted(range(1, 31), key=lambda gap: -counts[gap])
    for gap in common[:4]:
        share = 100.0 * counts[gap] / (primes - 1)
        label = "30 or more" if gap == 30 else str(gap)
        print(f"gap {label:>10}: {counts[gap]:>6} pairs ({share:.1f}%)")

    for y in range(1, 20):
        print(mandelbrot_row(y, 64, 20, 4000))

main()
