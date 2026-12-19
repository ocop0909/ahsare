#!/usr/bin/env python3
"""A made-up help-desk and shop back office as an MCP server (stdio), for the tool-script
benchmark. The data is the same on every start (a fixed seed). Changes are appended to the
file named by DESK_STATE (one JSON object per line) and replayed on start, so they outlast
the process; without DESK_STATE they live as long as the process. Every call is appended to
the file named by DESK_LOG, if set. With DESK_DELAY_MS every tool call takes that many
milliseconds, as a call over a network does, and calls are answered side by side."""
import json, os, random, sys, threading, time

PAGE = 25
CITIES = ["Izmir", "Ankara", "Istanbul", "Bursa", "Adana", "Antalya", "Konya", "Trabzon"]
SEGMENTS = ["retail", "business", "inactive", "vip"]
CATEGORIES = ["kitchen", "garden", "office", "toys", "audio"]
FIRST = ["Ada", "Can", "Ece", "Deniz", "Efe", "Lale", "Mert", "Naz", "Ozan", "Pelin", "Sarp", "Zeynep", "Bora", "Elif", "Kaan", "Selin"]
LAST = ["Yilmaz", "Kaya", "Demir", "Celik", "Sahin", "Arslan", "Dogan", "Kurt", "Aydin", "Polat"]


def build():
    r = random.Random(20261219)
    products = []
    for i in range(60):
        cat = CATEGORIES[i % 5]
        products.append({"id": f"P{i + 1:03}", "name": f"{cat.title()} item {i // 5 + 1}", "category": cat,
                         "price": round(r.uniform(5, 400), 2), "stock": r.randint(0, 300)})
    customers, orders, tickets = [], [], []
    for i in range(240):
        cid = f"C{i + 1:04}"
        customers.append({"id": cid, "name": f"{r.choice(FIRST)} {r.choice(LAST)}", "city": r.choice(CITIES),
                          "segment": r.choices(SEGMENTS, [5, 3, 2, 1])[0], "email": f"user{i + 1}@example.test",
                          "joined": f"20{r.randint(19, 25)}-{r.randint(1, 12):02}-{r.randint(1, 28):02}"})
        for _ in range(r.choice([0, 1, 2, 3, 4, 5, 6, 8, 11])):
            oid = f"O{len(orders) + 1:05}"
            month = r.randint(1, 12)
            items = []
            for _ in range(r.randint(1, 4)):
                p = r.choice(products)
                items.append({"product_id": p["id"], "quantity": r.randint(1, 5), "unit_price": p["price"]})
            total = round(sum(it["quantity"] * it["unit_price"] for it in items), 2)
            orders.append({"id": oid, "customer_id": cid, "date": f"2026-{month:02}-{r.randint(1, 28):02}",
                           "status": r.choices(["paid", "open", "shipped", "refunded", "cancelled"], [6, 2, 2, 1, 1])[0],
                           "total": total, "items": items,
                           "shipping_address": f"{r.randint(1, 200)} {r.choice(LAST)} Street, {customers[-1]['city']}",
                           "payment_method": r.choice(["card", "transfer", "cash on delivery"])})
        for _ in range(r.choice([0, 0, 1, 1, 2, 3, 4])):
            tid = f"T{len(tickets) + 1:05}"
            tickets.append({"id": tid, "customer_id": cid, "opened": f"2026-{r.randint(1, 11):02}-{r.randint(1, 28):02}",
                            "status": r.choices(["open", "closed", "waiting"], [4, 4, 2])[0],
                            "priority": r.choices(["low", "normal", "high"], [3, 5, 2])[0],
                            "subject": r.choice(["Late delivery", "Wrong item", "Invoice question", "Broken on arrival", "Change of address", "Refund status"]),
                            "comments": []})
    return {"products": products, "customers": customers, "orders": orders, "tickets": tickets}


DATA = build()
BY = {k: {x["id"]: x for x in v} for k, v in DATA.items()}


def apply(change):
    kind, a = change["tool"], change["args"]
    if kind == "close_ticket":
        t = BY["tickets"][a["id"]]; t["status"] = "closed"; t["comments"].append(a["note"])
    elif kind == "add_ticket_comment":
        BY["tickets"][a["id"]]["comments"].append(a["text"])
    elif kind == "refund_order":
        BY["orders"][a["id"]]["status"] = "refunded"
    elif kind == "set_customer_segment":
        BY["customers"][a["id"]]["segment"] = a["segment"]


STATE = os.environ.get("DESK_STATE")
if STATE and os.path.exists(STATE):
    for line in open(STATE, encoding="utf-8"):
        if line.strip():
            apply(json.loads(line))


def page(items, n):
    n = int(n or 1)
    part = items[(n - 1) * PAGE:n * PAGE]
    return {"items": part, "page": n, "next_page": n + 1 if n * PAGE < len(items) else None, "total": len(items)}


def brief_order(o):
    return {k: o[k] for k in ("id", "customer_id", "date", "status", "total")}


def brief_ticket(t):
    return {k: t[k] for k in ("id", "customer_id", "opened", "status", "priority", "subject")}


class ToolError(Exception):
    pass


def need(kind, key):
    if key not in BY[kind]:
        raise ToolError(f"no {kind[:-1]} with id {key}")
    return BY[kind][key]


def S(props, required=()):
    return {"type": "object", "properties": props, "required": list(required), "additionalProperties": False}


STR, INT = {"type": "string"}, {"type": "integer"}
PAGE_ARG = {"type": "integer", "description": f"Page number, from 1. A page has up to {PAGE} items; `next_page` in the result is null on the last page."}
DATE = lambda what: {"type": "string", "description": f"{what}, as YYYY-MM-DD (inclusive)"}
TOOLS = [
    ("search_customers", "Finds customers, optionally by city and segment. Returns one page: {items: [{id, name, city, segment, email, joined}], page, next_page, total}.",
     S({"city": {"type": "string", "description": "One of " + ", ".join(CITIES)}, "segment": {"type": "string", "enum": SEGMENTS}, "page": PAGE_ARG}), True),
    ("get_customer", "Returns one customer: {id, name, city, segment, email, joined}.", S({"id": {"type": "string", "description": "Customer id such as C0042"}}, ["id"]), True),
    ("list_orders", "Lists orders, optionally of one customer, with one status, within a date range. Returns one page: {items: [{id, customer_id, date, status, total}], page, next_page, total}. The items of an order are only in get_order.",
     S({"customer_id": STR, "status": {"type": "string", "enum": ["paid", "open", "shipped", "refunded", "cancelled"]}, "from": DATE("First order date"), "to": DATE("Last order date"), "page": PAGE_ARG}), True),
    ("get_order", "Returns one order in full: {id, customer_id, date, status, total, items: [{product_id, quantity, unit_price}], shipping_address, payment_method}.", S({"id": {"type": "string", "description": "Order id such as O00017"}}, ["id"]), True),
    ("list_products", "Lists products, optionally of one category. Returns one page: {items: [{id, name, category, price, stock}], page, next_page, total}.",
     S({"category": {"type": "string", "enum": CATEGORIES}, "page": PAGE_ARG}), True),
    ("get_product", "Returns one product: {id, name, category, price, stock}.", S({"id": STR}, ["id"]), True),
    ("search_tickets", "Finds support tickets, optionally of one customer, with one status and priority. Returns one page: {items: [{id, customer_id, opened, status, priority, subject}], page, next_page, total}.",
     S({"customer_id": STR, "status": {"type": "string", "enum": ["open", "closed", "waiting"]}, "priority": {"type": "string", "enum": ["low", "normal", "high"]}, "page": PAGE_ARG}), True),
    ("get_ticket", "Returns one ticket in full: {id, customer_id, opened, status, priority, subject, comments: [text]}.", S({"id": STR}, ["id"]), True),
    ("close_ticket", "Closes a ticket and records a closing note on it. Returns the ticket.", S({"id": STR, "note": {"type": "string", "description": "Why the ticket is closed"}}, ["id", "note"]), False),
    ("add_ticket_comment", "Adds a comment to a ticket. Returns the ticket.", S({"id": STR, "text": STR}, ["id", "text"]), False),
    ("refund_order", "Refunds an order in full: its status becomes refunded. Returns the order.", S({"id": STR, "reason": STR}, ["id", "reason"]), False),
    ("set_customer_segment", "Moves a customer to another segment. Returns the customer.", S({"id": STR, "segment": {"type": "string", "enum": SEGMENTS}}, ["id", "segment"]), False),
    ("order_stats", "Returns the number of orders and their total for one month of 2026: {month, orders, total}.", S({"month": {"type": "integer", "description": "1 to 12"}}, ["month"]), True),
    ("stock_report", "Returns the products whose stock is at or below a level: [{id, name, stock}].", S({"at_most": INT}, ["at_most"]), True),
]


def call(name, a):
    if name == "search_customers":
        xs = [c for c in DATA["customers"] if a.get("city") in (None, c["city"]) and a.get("segment") in (None, c["segment"])]
        return page(xs, a.get("page"))
    if name == "get_customer":
        return need("customers", a["id"])
    if name == "list_orders":
        xs = [brief_order(o) for o in DATA["orders"] if a.get("customer_id") in (None, o["customer_id"]) and a.get("status") in (None, o["status"])
              and a.get("from", "0") <= o["date"] <= a.get("to", "9")]
        return page(xs, a.get("page"))
    if name == "get_order":
        return need("orders", a["id"])
    if name == "list_products":
        return page([p for p in DATA["products"] if a.get("category") in (None, p["category"])], a.get("page"))
    if name == "get_product":
        return need("products", a["id"])
    if name == "search_tickets":
        xs = [brief_ticket(t) for t in DATA["tickets"] if a.get("customer_id") in (None, t["customer_id"]) and a.get("status") in (None, t["status"])
              and a.get("priority") in (None, t["priority"])]
        return page(xs, a.get("page"))
    if name == "get_ticket":
        return need("tickets", a["id"])
    if name in ("close_ticket", "add_ticket_comment", "refund_order", "set_customer_segment"):
        kind = {"close_ticket": "tickets", "add_ticket_comment": "tickets", "refund_order": "orders", "set_customer_segment": "customers"}[name]
        need(kind, a["id"])
        change = {"tool": name, "args": a}
        apply(change)
        if STATE:
            with open(STATE, "a", encoding="utf-8") as f:
                f.write(json.dumps(change) + "\n")
        return BY[kind][a["id"]]
    if name == "order_stats":
        xs = [o for o in DATA["orders"] if int(o["date"][5:7]) == a["month"]]
        return {"month": a["month"], "orders": len(xs), "total": round(sum(o["total"] for o in xs), 2)}
    if name == "stock_report":
        return [{"id": p["id"], "name": p["name"], "stock": p["stock"]} for p in DATA["products"] if p["stock"] <= a["at_most"]]
    raise ToolError(f"no tool {name}")


def check_args(name, a):
    schema = next(t[2] for t in TOOLS if t[0] == name)
    for k in a:
        if k not in schema["properties"]:
            raise ToolError(f"unknown argument {k}")
    for k in schema["required"]:
        if k not in a:
            raise ToolError(f"missing argument {k}")


OUT = threading.Lock()
DATA_LOCK = threading.Lock()


def send(msg):
    with OUT:
        sys.stdout.write(json.dumps(msg) + "\n")
        sys.stdout.flush()


def answer(msg_id, name, a, delay):
    """One tool call. With `DESK_DELAY_MS` it takes that long, as a call over a network does,
    and runs on a worker of its own, so calls that come in meanwhile are not kept waiting."""
    if delay:
        time.sleep(delay / 1000)
    with DATA_LOCK:
        try:
            if name not in [t[0] for t in TOOLS]:
                raise ToolError(f"no tool {name}")
            check_args(name, a)
            result = {"content": [{"type": "text", "text": json.dumps(call(name, a))}]}
        except ToolError as e:
            result = {"content": [{"type": "text", "text": str(e)}], "isError": True}
    send({"jsonrpc": "2.0", "id": msg_id, "result": result})


def main():
    log = os.environ.get("DESK_LOG")
    delay = int(os.environ.get("DESK_DELAY_MS") or 0)
    for line in sys.stdin:
        try:
            msg = json.loads(line)
        except ValueError:
            continue
        if "id" not in msg or "method" not in msg:
            continue
        method, params = msg["method"], msg.get("params") or {}
        if method == "initialize":
            result = {"protocolVersion": params.get("protocolVersion", "2025-06-18"), "capabilities": {"tools": {}},
                      "serverInfo": {"name": "desk", "version": "1"}}
        elif method == "ping":
            result = {}
        elif method == "tools/list":
            result = {"tools": [{"name": n, "description": d, "inputSchema": s, "annotations": {"readOnlyHint": ro}} for n, d, s, ro in TOOLS]}
        elif method == "tools/call":
            name, a = params.get("name"), params.get("arguments") or {}
            if log:
                with open(log, "a", encoding="utf-8") as f:
                    f.write(json.dumps({"tool": name, "args": a}) + "\n")
            if delay:
                threading.Thread(target=answer, args=(msg["id"], name, a, delay), daemon=True).start()
            else:
                answer(msg["id"], name, a, 0)
            continue
        else:
            send({"jsonrpc": "2.0", "id": msg["id"], "error": {"code": -32601, "message": "Method not found"}})
            continue
        send({"jsonrpc": "2.0", "id": msg["id"], "result": result})


if __name__ == "__main__":
    main()
