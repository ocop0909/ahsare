"""The benchmark's tasks and their answers, computed from the server's own data."""
import importlib.util, os

_spec = importlib.util.spec_from_file_location("server", os.path.join(os.path.dirname(os.path.abspath(__file__)), "server.py"))
server = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(server)
D, BY = server.DATA, server.BY

TASKS = {
    "top": "Among the customers whose city is Izmir, find the 5 with the highest total of their orders with status `paid` (all dates). "
           "For each of the five give the customer id, that total with two decimals, and the number of tickets with status `open` the customer has. "
           "Answer with five lines, highest total first, each `<customer id> <total> <open tickets>`.",
    "kitchen": "Take all orders with status `paid` dated in November 2026 (2026-11-01 to 2026-11-30). For the products of category `kitchen`, add up the quantity sold in those orders. "
               "Answer with three lines for the three kitchen products with the highest quantity, highest first (on a tie the lower product id first), each `<product id> <quantity>`; "
               "then a fourth line `orders <n>` with the number of those orders that contain at least one kitchen product.",
    "quarter": "Take all orders with status `paid` dated from 2026-09-01 to 2026-12-31. For the products of category `kitchen`, add up the quantity sold in those orders. "
               "Answer with three lines for the three kitchen products with the highest quantity, highest first (on a tie the lower product id first), each `<product id> <quantity>`; "
               "then a fourth line `orders <n>` with the number of those orders that contain at least one kitchen product.",
    "close": "Close every ticket that has status `open` and priority `low`, was opened before 2026-06-01, and belongs to a customer whose segment is `inactive`. "
             "Use the closing note `closed: inactive customer`. Change nothing else. "
             "Answer with one line: `closed <n>` followed by the ids of the tickets you closed in ascending order, separated by spaces.",
}


def answer(task):
    if task == "top":
        rows = []
        for c in D["customers"]:
            if c["city"] != "Izmir":
                continue
            total = sum(o["total"] for o in D["orders"] if o["customer_id"] == c["id"] and o["status"] == "paid")
            opened = sum(1 for t in D["tickets"] if t["customer_id"] == c["id"] and t["status"] == "open")
            rows.append((total, c["id"], opened))
        rows.sort(key=lambda r: -r[0])
        return [f"{cid} {total:.2f} {opened}" for total, cid, opened in rows[:5]]
    if task in ("kitchen", "quarter"):
        first, last = ("2026-11-01", "2026-11-30") if task == "kitchen" else ("2026-09-01", "2026-12-31")
        qty, n = {}, 0
        for o in D["orders"]:
            if o["status"] != "paid" or not (first <= o["date"] <= last):
                continue
            hit = False
            for it in o["items"]:
                if BY["products"][it["product_id"]]["category"] == "kitchen":
                    qty[it["product_id"]] = qty.get(it["product_id"], 0) + it["quantity"]
                    hit = True
            n += hit
        top = sorted(qty.items(), key=lambda kv: (-kv[1], kv[0]))[:3]
        return [f"{p} {q}" for p, q in top] + [f"orders {n}"]
    if task == "close":
        ids = sorted(t["id"] for t in D["tickets"] if t["status"] == "open" and t["priority"] == "low" and t["opened"] < "2026-06-01"
                     and BY["customers"][t["customer_id"]]["segment"] == "inactive")
        return [f"closed {len(ids)} " + " ".join(ids)]
    raise KeyError(task)


def expected_changes(task):
    if task != "close":
        return []
    return [{"tool": "close_ticket", "args": {"id": i, "note": "closed: inactive customer"}} for i in answer("close")[0].split()[2:]]


if __name__ == "__main__":
    for t in TASKS:
        print(t, answer(t))
