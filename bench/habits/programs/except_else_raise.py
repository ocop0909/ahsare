def check(n):
    try:
        if n < 0:
            raise ValueError("negative")
    except ValueError:
        print("rethrowing")
        raise
    else:
        print("fine", n)

for n in [3, -1]:
    try:
        check(n)
    except ValueError as e:
        print("caught", e)
