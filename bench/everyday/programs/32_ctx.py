import time
class Timer:
    def __init__(self, label):
        self.label = label
        self.done = False
    def __enter__(self):
        print("start", self.label)
        return self
    def __exit__(self, exc_type, exc, tb):
        self.done = True
        print("stop", self.label, exc_type is not None)
        return False
with Timer("x") as t:
    print("body")
print(t.done)
try:
    with Timer("y"):
        raise ValueError("boom")
except ValueError as e:
    print("caught", e)
