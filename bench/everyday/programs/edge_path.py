from pathlib import Path
for s in ["/a/b.tar.gz", "a", ".x", "a.b/", "/", "./q/../r"]:
    p = Path(s)
    print(p, p.name, p.stem, p.suffix, p.suffixes, p.parent, p.is_absolute(), sep="|")
p = Path("a") / "b" / "c.txt"
print(p.with_suffix(".md"), p.with_name("z"), p.relative_to("a"), str(p), f"{p}", p == Path("a/b/c.txt"), len(p.parts))
try:
    p.relative_to("q")
except ValueError as e:
    print("ve")
print(Path("data").joinpath("a.txt").exists(), Path("nope").exists(), [str(x) for x in sorted(Path("data").glob("*.t*"))])
print([str(x) for x in sorted(Path(".").rglob("c.txt"))], [str(x) for x in sorted(Path("data").glob("**/*.txt"))])
try:
    Path("nope.txt").read_text()
except FileNotFoundError as e:
    print(e)
with Path("n.txt").open("w") as f:
    f.write("q\nr\n")
with open(Path("n.txt")) as f:
    print(f.read().splitlines(), Path("n.txt").stat().st_size)
name = "x"
d = {"a": Path("k")}
print(d["a"] / name, 10 / 4)
