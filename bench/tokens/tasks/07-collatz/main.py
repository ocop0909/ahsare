start = 27
n, steps, peak = start, 0, start
while n != 1:
    n = n // 2 if n % 2 == 0 else 3 * n + 1
    steps += 1
    peak = max(peak, n)
print(f"{start}: {steps} steps, peak {peak}")
