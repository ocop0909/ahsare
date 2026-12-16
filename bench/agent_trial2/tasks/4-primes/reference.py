n = int(open("limit.txt").read())
sieve = bytearray([1]) * (n + 1)
sieve[0:2] = b"\x00\x00"[: n + 1]
i = 2
while i * i <= n:
    if sieve[i]:
        sieve[i * i :: i] = bytearray(len(range(i * i, n + 1, i)))
    i += 1
count = twins = 0
largest = prev = 0
gap = gap_at = 0
for p in range(2, n + 1):
    if sieve[p]:
        count += 1
        largest = p
        if prev:
            if p - prev == 2:
                twins += 1
            if p - prev > gap:
                gap, gap_at = p - prev, prev
        prev = p
print(f"primes={count}")
if count:
    print(f"largest={largest}")
    print(f"twins={twins}")
if count > 1:
    print(f"gap={gap} after {gap_at}")
