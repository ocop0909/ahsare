class AppError(Exception):
    pass

class NotFound(AppError):
    def __init__(self, msg):
        self.msg = msg

def find(items, k):
    if k not in items:
        raise NotFound("no " + k)
    return items[k]

try:
    find({"a": 1}, "b")
except NotFound as e:
    print("not found:", e.msg)
except AppError:
    print("app error")

try:
    raise AppError("general") from None
except NotFound:
    print("wrong")
except AppError as e:
    print("app:", e)
