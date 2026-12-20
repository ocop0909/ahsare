def logged(func):
    def wrapper(*args, **kwargs):
        print("call", len(args), sorted(kwargs))
        return func(*args, **kwargs)
    return wrapper
def area(w, h=1):
    return w * h
area2 = logged(area)
print(area2(3, 4))
print(area2(5, h=2))
