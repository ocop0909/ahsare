"""Reconcile the nine GitHub shards and grade the frozen 2026 solver."""

import json
import sys
from collections import Counter
from pathlib import Path

from report import DATA, HERE, decision, green, index, load
from table import REPOS


def grade(case, row):
    assert case["repo"] == row["repo"] and case["fix"] == row["id"]
    trace = row["trace"]
    attempts = row["attempts"]
    if not (trace["code"] == 1 and trace["failed"] and row["hits"]):
        assert not attempts and "choice" not in row and "control" not in row
        return "NO" if green(trace) else "ENV"
    valid = green(row["moduleControl"]) and green(row["control"])
    selected = "suite" in row
    if selected:
        exact = (
            row.get("rightFile", False)
            and attempts[-1]["candidate"] == row["reference"]
        )
        row = {**row, "file": row.get("rightFile", False), "exact": exact}
        if green(row["suite"]):
            choice = row["choice"]
            assert choice["attempts"] == len(attempts)
            assert (
                choice["candidate"] == attempts[-1]["candidate"] != choice["original"]
            )
            assert choice["suite"] == row["suite"]["counts"]
            assert choice["failuresBefore"] == len(trace["failed"])
        else:
            assert "choice" not in row
    else:
        assert "choice" not in row
    decision(row, "rules", row["reference"])
    if not valid:
        return "REF"
    if not selected:
        return "MISS"
    if not green(row["suite"]) or row["suite"]["counts"] != row["control"]["counts"]:
        return "FAIL"
    return "EXACT" if exact else "SUITE"


def differentials(rows, checks):
    by_id = index(checks, [k for k in rows if k.startswith(("ae9d39c", "0625596"))])
    assert len(by_id) == 2
    for k, item in by_id.items():
        row = rows[k]
        assert item["source"] == "fresh"
        assert (
            item["hash"]
            == row["choice"]["candidate"]
            != item["reference"]
            == row["reference"]
        )
        assert all(
            item[key]["count"] == 67863 for key in ["candidate", "upstream", "before"]
        )
        assert (
            item["before"]["digest"]
            != item["candidate"]["digest"]
            == item["upstream"]["digest"]
        )
    return by_id


def render(cases, rows):
    verified = differentials(rows, load(DATA / "fresh-witness.jsonl"))
    totals = Counter()
    lines = []
    for case in cases:
        k = case["fix"]
        r = rows[k]
        result = grade(case, r)
        assert (result == "SUITE") == (k in verified)
        totals[result] += 1
        repo = case["repo"]
        url = f"https://github.com/{REPOS[repo]}/commit/{k}"
        n = len(r["attempts"])
        counts = r.get("suite", {}).get("counts", {})
        passes = counts.get("passed", "–")
        skipped = counts.get("skipped", 0) if counts else "–"
        lines.append(
            f"| {repo} | [{k[:7]}]({url}) | {case['date']} | {n} | {passes} | {skipped} | {result} |"
        )
    valid = sum(totals[k] for k in ["MISS", "FAIL", "SUITE", "EXACT"])
    print(f"""# 2026 · Frozen rules / Sabit kurallar

[English](README.md) · [Türkçe](README_TR.md) · [Protocol / Deney planı](PROTOCOL.md) · [Data / Veriler](results/fresh.jsonl)

**{len(rows)}** screened / taranan · **{valid}** eligible / geçerli · **{totals["EXACT"]}** exact / birebir · **{totals["SUITE"]}** different patches / farklı yama · **{sum(len(r["attempts"]) for r in rows.values())}** proposals / öneri

The solver received the parent checkout with one updated test file. The last two numbers count passed and skipped tests for the selected candidate. The original fix was read after search. For both SUITE rows, 67,863 extra calls each agreed with upstream in a [separate comparison](results/fresh-witness.jsonl). No model was called.

Çözücüye projenin önceki sürümü ve bir güncel test dosyası verildi. Son iki sayı seçilen aday için geçen ve atlanan testleri gösteriyor. Özgün düzeltme arama bitince okundu. SUITE işaretli iki yamada da [ek karşılaştırmada](results/fresh-witness.jsonl) 67.863’er çağrı özgün çözümle aynı sonucu verdi. Model çağrılmadı.

| Code | English | Türkçe |
|---|---|---|
| NO | Old version already passes | Eski sürüm zaten geçiyor |
| ENV | No usable failure trace | Kullanılabilir hata izi yok |
| REF | Reference failed checks | Özgün düzeltme doğrulanamadı |
| MISS | No candidate passed the module | Modülü geçen aday yok |
| FAIL | Suite failed or counts differ | Test takımı başarısız veya sayılar farklı |
| SUITE | Suite counts match, patch differs | Test sayıları aynı, yama farklı |
| EXACT | Matching suite counts, file and bytes | Test sayıları, dosya ve içerik birebir |

| Project | Fix | Date | Attempts | Passed | Skipped | Result |
|---|---|---|---:|---:|---:|---|""")
    print("\n".join(lines))


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run without -O")
    cases = json.loads((HERE / "fresh.json").read_text())
    ids = [c["fix"] for c in cases]
    assert len(set(ids)) == len(ids) == 27
    if len(sys.argv) > 1:
        joined = {}
        for i in range(9):
            joined.update(
                index(load(Path(sys.argv[1]) / str(i) / "fresh.jsonl"), ids[i::9])
            )
        for k in ids:
            print(json.dumps(joined[k]))
    else:
        render(cases, index(load(DATA / "fresh.jsonl"), ids))
