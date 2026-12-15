hits = 0
log = []


def visit(page):
    global hits
    hits += 1
    log.append(page)


for page in ["home", "docs", "home"]:
    visit(page)
print(f"{hits} visits, last {log[-1]}")
