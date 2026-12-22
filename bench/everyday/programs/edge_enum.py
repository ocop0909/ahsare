from enum import Enum, auto
class Color(Enum):
    RED = "r"
    BLUE = "b"
class N(Enum):
    A = auto()
    B = auto()
print(Color.RED, Color.RED.value, Color("b").name, [c.name for c in Color], N.B.value, Color.RED == Color.RED, Color.RED is Color.BLUE, len(Color), Color["RED"])
def paint(c):
    if c == Color.RED: return "red!"
    return "other"
print(paint(Color.RED), paint(Color.BLUE), [Color.RED])
