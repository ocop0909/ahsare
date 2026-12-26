# A function of whole numbers that calls itself twice: in a built program the two calls go
# side by side near the top of the recursion.
def fib(n):
    if n < 2:
        return n
    return fib(n - 1) + fib(n - 2)

print(fib(32))
