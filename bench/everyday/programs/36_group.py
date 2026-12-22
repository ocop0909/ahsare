import csv, io
from itertools import groupby
data = "dept,name,pay\nx,Ann,10\ny,Bob,20\nx,Cy,30\n"
rows = list(csv.DictReader(io.StringIO(data)))
rows.sort(key=lambda r: (r["dept"], -int(r["pay"])))
for dept, group in groupby(rows, key=lambda r: r["dept"]):
    names = [g["name"] for g in group]
    print(dept, names)
