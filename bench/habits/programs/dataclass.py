from dataclasses import dataclass

@dataclass
class Point:
    x: int
    y: int

p = Point(2, 3)
p.x += 1
print(p.x * p.y)
