import re
from collections import Counter
pat = re.compile(r"^(?P<ip>\S+) .*? \"(?P<m>[A-Z]+) (?P<url>\S+)[^\"]*\" (?P<st>\d{3})")
c = Counter()
errs = []
with open("data/access.log") as f:
    for n, line in enumerate(f, 1):
        m = pat.match(line)
        if not m:
            continue
        c[m.group("st")] += 1
        if m["st"].startswith("5"):
            errs.append((n, m.group("url")))
print(c.most_common(), errs)
