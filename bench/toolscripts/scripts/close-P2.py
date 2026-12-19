import desk
for i in ["T00193","T00253","T00254","T00255","T00286"]:
    r=desk.close_ticket(i,"closed: inactive customer"); print(r['id'],r['status'])
