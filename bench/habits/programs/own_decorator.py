def twice(f):
    def run(*args):
        return f(f(*args))
    return run
@twice
def bump(x):
    return x + 3
print(bump(1))
