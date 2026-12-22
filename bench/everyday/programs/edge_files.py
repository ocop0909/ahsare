import os, shutil, tempfile, glob
with tempfile.TemporaryDirectory() as d:
    p = os.path.join(d, "a", "b")
    os.makedirs(p); os.makedirs(p, exist_ok=True)
    with open(os.path.join(p, "f.txt"), "w") as f: f.write("x" * 10)
    with open(os.path.join(p, "f.txt"), "a") as f: print("more", file=f)
    print(os.path.getsize(os.path.join(p, "f.txt")), [os.path.relpath(x, d) for x in glob.glob(d + "/**/*.txt", recursive=True)])
    shutil.copytree(os.path.join(d, "a"), os.path.join(d, "c")); shutil.move(os.path.join(d, "c"), os.path.join(d, "e"))
    print(sorted(os.listdir(d))); keep = d
print(os.path.exists(keep))
try: os.makedirs("data")
except FileExistsError as e: print(e)
try: os.remove("zz")
except OSError as e: print(e)
for r, ds, fs in os.walk("data"): print(r, sorted(ds), len(fs))
print(sorted(glob.glob("data/*.[ct]*")), glob.glob("nope/*"))
