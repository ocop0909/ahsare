from pathlib import Path
for p in sorted(Path("data").rglob("*.txt")):
    text = p.read_text()
    print(p.name, p.stem, p.suffix, len(text.splitlines()))
out = Path("out2") / "a.txt"
out.parent.mkdir(parents=True, exist_ok=True)
out.write_text("hi\n")
print(out.exists(), out.read_text().strip())
