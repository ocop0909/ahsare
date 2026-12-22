class AppError(Exception):
    def __init__(self, code, msg="no message"):
        super().__init__(msg)
        self.code = code
class Sub(AppError):
    pass
def f(n):
    if n == 0: raise AppError(5, "five")
    if n == 1: raise Sub(6)
    if n == 2: raise KeyError("k")
    return [1][n]
for i in range(4):
    try:
        f(i)
    except Sub as e:
        print("sub", e, e.code)
    except AppError as e:
        print("app", e, e.code)
    except (KeyError, IndexError) as e:
        print(type(e).__name__, e)
    finally:
        print("fin", i)
