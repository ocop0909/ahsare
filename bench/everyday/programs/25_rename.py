from pathlib import Path
import shutil
src = Path("data")
dst = Path("out")
if dst.exists():
    shutil.rmtree(dst)
dst.mkdir()
for i, p in enumerate(sorted(src.iterdir()), start=1):
    if p.is_dir():
        continue
    new = dst / f"{i:02d}_{p.stem}{p.suffix.upper()}"
    shutil.copy(p, new)
    print(p.name, "->", new)
print(len(list(dst.glob("*"))))
