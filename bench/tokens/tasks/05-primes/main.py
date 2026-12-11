def is_prime(n):
    return n >= 2 and all(n % d for d in range(2, int(n**0.5) + 1))


primes = [n for n in range(2, 100) if is_prime(n)]
print(f"{len(primes)} primes: {' '.join(map(str, primes))}")
