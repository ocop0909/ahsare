def read(v):
    try:
        return int(v)
    except ValueError:
        return -1
    finally:
        print("checked", v)
print(read("7"), read("x"))
