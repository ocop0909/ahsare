def factorial(n):
    return 1 if n <= 1 else n * factorial(n - 1)


for n in (10, 20):
    print(f"{n}! = {factorial(n)}")
