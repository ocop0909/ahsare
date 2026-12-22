import os
total = 0
for root, dirs, files in os.walk("data"):
    dirs.sort()
    for f in sorted(files):
        p = os.path.join(root, f)
        total += os.path.getsize(p)
        print(p, os.path.splitext(f)[1])
print(total)
