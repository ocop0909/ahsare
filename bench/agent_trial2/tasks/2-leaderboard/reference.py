import json
from fractions import Fraction
players = json.load(open("scores.json"))
rows = []
for p in players:
    total = sum(p["points"])
    rows.append((total, Fraction(total, len(p["points"])), p["name"], p["team"]))
rows.sort(key=lambda r: (-r[0], -r[1], r[2]))
ranks = []
for i, r in enumerate(rows):
    if i and r[:2] == rows[i - 1][:2]:
        ranks.append(ranks[-1])
    else:
        ranks.append(i + 1)
if rows:
    rw = max(len(str(k)) for k in ranks)
    nw = max(len(r[2]) for r in rows)
    tw = max(len(str(r[0])) for r in rows)
    for k, r in zip(ranks, rows):
        cents = r[1] * 100
        assert cents.denominator == 1
        cents = int(cents)
        sign = "-" if cents < 0 else ""
        avg = f"{sign}{abs(cents) // 100}.{abs(cents) % 100:02d}"
        print(f"{k:>{rw}}. {r[2]:<{nw}} {r[0]:>{tw}} {avg}")
print()
teams = {}
for r in rows:
    t = teams.setdefault(r[3], [0, 0])
    t[0] += r[0]
    t[1] += 1
for name, (total, count) in sorted(teams.items(), key=lambda kv: (-kv[1][0], kv[0])):
    print(f"{name}: {total} ({count})")
