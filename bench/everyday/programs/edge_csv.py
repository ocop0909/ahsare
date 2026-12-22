import csv, sys
rows = [["a,b", 'q"r', "x\ny"], ["", "1", " s "], ["é", "2.50", "z"]]
with open("t.csv", "w", newline="") as f:
    csv.writer(f).writerows(rows)
with open("t.csv", newline="") as f:
    back = list(csv.reader(f))
print(back == rows, len(back))
with open("t.tsv", "w", newline="") as f:
    w = csv.writer(f, delimiter="\t", quoting=csv.QUOTE_ALL)
    w.writerow([1, None, 2.5, True])
print(repr(open("t.tsv").read()))
with open("data/sales.csv") as f:
    r = csv.reader(f)
    header = next(r)
    total = sum(float(x[1]) for x in r)
print(header, total)
with open("data/sales.csv") as f:
    r = csv.DictReader(f)
    print(r.fieldnames)
    print([dict(x) for x in r][:1])
