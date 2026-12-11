from dataclasses import dataclass


@dataclass
class Item:
    name: str
    price: int
    qty: int


cart = [Item("apple", 50, 3), Item("bread", 225, 1), Item("milk", 120, 2)]
total = 0
for item in cart:
    line = item.price * item.qty
    total += line
    print(f"{item.name} x{item.qty} = {line}")
print(f"Total: {total}")
