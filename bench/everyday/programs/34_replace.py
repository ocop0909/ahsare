import re
from pathlib import Path
changed = 0
for p in sorted(Path("data").rglob("*.txt")):
    s = p.read_text()
    new = re.sub(r"\bTODO\b", "DONE", s)
    if new != s:
        p.write_text(new)
        changed += 1
        print(f"updated {p}")
print(changed)
