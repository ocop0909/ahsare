import csv, sys
w = csv.writer(sys.stdout)
w.writerow(["name", "note"])
w.writerow(["a", 'say "hi", ok'])
with open("out5.csv", "w", newline="") as f:
    dw = csv.DictWriter(f, fieldnames=["x", "y"])
    dw.writeheader()
    dw.writerows([{"x": 1, "y": 2}, {"x": 3, "y": 4}])
print(open("out5.csv").read())
