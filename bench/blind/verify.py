"""Offline cross-check of the published records, without executing upstream code."""

import json
import subprocess
import sys

from report import DATA, HERE


def verify():
    subprocess.run([sys.executable, "-B", HERE / "test_report.py"], check=True)
    for program, expected in [
        ("report.py", DATA / "summary.json"),
        ("table.py", HERE / "CASES.md"),
        ("fresh_table.py", HERE / "HOLDOUT.md"),
    ]:
        result = subprocess.check_output(
            [sys.executable, "-B", "-X", "utf8", HERE / program],
            text=True,
            encoding="utf-8",
        )
        if result != expected.read_text(encoding="utf-8"):
            raise SystemExit(f"Mismatch / Uyumsuzluk: {expected.name}")
    summary = json.loads((DATA / "summary.json").read_text())
    for key in ["first", "transfer"]:
        print(
            key,
            summary[key]["valid"],
            "/",
            summary[key]["screened"],
            "eligible / geçerli",
        )
    print((HERE / "HOLDOUT.md").read_text(encoding="utf-8").splitlines()[4])
    print("Record checks passed. / Kayıtlar doğrulandı.")


if __name__ == "__main__":
    verify()
