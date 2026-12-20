def is_prime(n):
    if n < 2:
        return False
    i = 2
    while i * i <= n:
        if n % i == 0:
            return False
        i += 1
    return True
ps = [n for n in range(2, 3000000) if is_prime(n)]
print(len(ps), ps[-1], sum(ps))
