import os, sys
print(os.environ.get("NOPE", "def"))
print(os.path.basename("/a/b.txt"), os.path.dirname("/a/b.txt"), os.path.exists("data"))
print("err", file=sys.stderr)
os.makedirs("out11/x", exist_ok=True)
print(sorted(os.listdir("data")))
