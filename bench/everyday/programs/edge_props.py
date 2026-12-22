class Temp:
    unit = "C"
    count = 0
    def __init__(self, c): self._c = c
    @property
    def f(self): return self._c * 9 / 5 + 32
    @classmethod
    def from_f(cls, f): return cls((f - 32) * 5 / 9)
    @staticmethod
    def ok(x): return x > -273
    def __lt__(self, o): return self._c < o._c
    def __str__(self): return f"{self._c:.1f}{self.unit}"
    def __repr__(self): return f"Temp({self._c})"
ts = [Temp(30), Temp.from_f(50), Temp(-5)]
print(sorted(ts), min(ts), max(ts), Temp.ok(3), ts[0].f, Temp.unit, {"a": ts[0]})
