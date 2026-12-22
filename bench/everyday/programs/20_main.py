#!/usr/bin/env python3
"""Count todo lines."""
import sys
from pathlib import Path
def main() -> int:
    root = Path(sys.argv[1] if len(sys.argv) > 1 else "data")
    n = 0
    for p in root.glob("**/*"):
        if p.is_file() and p.suffix in {".txt", ".md"}:
            n += sum(1 for line in p.read_text(encoding="utf-8", errors="ignore").splitlines() if "TODO" in line)
    print(f"{n} TODO")
    return 0
if __name__ == "__main__":
    sys.exit(main())
