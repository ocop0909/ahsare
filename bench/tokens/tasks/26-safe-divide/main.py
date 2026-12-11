for a, b in [(10, 2), (5, 0), (9, 3)]:
    try:
        print(f"{a} / {b} = {a // b}")
    except ZeroDivisionError:
        print(f"{a} / {b} = error: division by zero")
