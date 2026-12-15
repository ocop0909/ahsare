# A warehouse log

`log.txt` (in the current directory) has one command per line; fields are separated by single spaces and blank lines are ignored. Item names and order ids are words without spaces; quantities are positive integers.

- `stock <item> <qty>`: `qty` units of `item` arrive. Then every waiting order is looked at once, oldest first: one that can now be filled completely is filled (see below) and leaves the waiting list.
- `order <id> <item> <qty> [<item> <qty> ...]`: an order for one or more items (an item is never listed twice in one order; ids are never reused). If every item is in stock in the wanted quantity, the order is filled: the quantities leave the stock and the line `filled <id>` is printed. Otherwise nothing leaves the stock, the order joins the end of the waiting list and `waiting <id>` is printed.
- `cancel <id>`: a waiting order leaves the waiting list and `cancelled <id>` is printed. A filled order is undone: its quantities return to the stock, `returned <id>` is printed, and then the waiting orders are looked at once, oldest first, exactly as after `stock`. An id that was never ordered, or was cancelled before, prints `unknown <id>`.
- `report`: prints `stock:` followed by ` <item>=<qty>` for every item with a quantity above zero, in ascending order of item name (plain character order), and then a line `waiting:` followed by ` <id>` for every waiting order, oldest first. With nothing to list the lines are just `stock:` and `waiting:`.

An order filled from the waiting list prints `filled <id>` at that moment.

For the file given here the output is:

```
filled o1
waiting o2
stock: bolt=6
waiting: o2
filled o2
returned o1
stock: bolt=5 nut=5
waiting:
```
