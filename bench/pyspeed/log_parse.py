# Log lines as scripts read them: `key=value` cut with partition, a path's last part with
# rsplit(sep, 1), the first two dashes made spaces with replace(a, b, 2), a field found from a
# place with find(x, start), seconds split into minutes with divmod, and each duration put
# into a bucket with bisect: 80,000 lines.
import bisect

edges = [5, 15, 30, 60, 120, 300, 900]
lines = [
    "user=u%d path=/srv/app/v%d/page-%d.html took=%d at=2026-12-%02d-%02d"
    % (i % 977, i % 7, i % 13, (i * 37) % 1000, i % 28 + 1, i % 24)
    for i in range(80000)
]
buckets = [0] * (len(edges) + 1)
pages = {}
total = 0
for line in lines:
    user, _, rest = line.partition(" ")
    name = user.partition("=")[2]
    path = rest.split(" ", 1)[0].partition("=")[2]
    page = path.rsplit("/", 1)[1]
    took = int(line[line.find("took=", 10) + 5 : line.find(" ", line.find("took="))])
    stamp = line[line.find("at=") + 3 :].replace("-", " ", 2)
    minutes, seconds = divmod(took, 60)
    buckets[bisect.bisect_right(edges, minutes)] += 1
    pages[page] = pages.get(page, 0) + seconds
    total += len(stamp) + len(name)
print(buckets, len(pages), total, max(pages.values()))
