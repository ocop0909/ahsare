n = 7
i = 2
prime = True
while i * i <= n:
    if n % i == 0:
        prime = False
        break
    i += 1
print("prime" if prime else "composite")
