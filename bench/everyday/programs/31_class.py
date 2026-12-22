from dataclasses import dataclass, field, asdict
import json
@dataclass
class Item:
    name: str
    price: float
    qty: int = 1
    @property
    def total(self) -> float:
        return self.price * self.qty
@dataclass
class Cart:
    items: list = field(default_factory=list)
    def add(self, item):
        self.items.append(item)
        return self
    def total(self):
        return sum(i.total for i in self.items)
c = Cart()
c.add(Item("a", 2.5, 2)).add(Item("b", 1.0))
print(c.total(), c.items[0])
print(json.dumps([asdict(i) for i in c.items]))
