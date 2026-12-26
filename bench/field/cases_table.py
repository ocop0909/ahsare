"""Generate an auditable per-task view of the three runs."""

from report import DEFAULT, load


def cell(record):
    attempts = record["attempts"]
    tags = {
        "invalid": "I",
        "format": "F",
        "match": "M",
        "pass": "P",
        "test": "T",
        "edit": "E",
        "regression": "R",
    }
    return (
        "".join(tags[t["result"]] for t in attempts)
        + " · "
        + str(sum(t["input"] + t["output"] for t in attempts))
    )


def table():
    runs = [load(DEFAULT, name, 17) for name in ("paired", "full", "constrained")]
    print("# SymPy · Per-task results / Görev sonuçları\n")
    print("[English](README.md) · [Türkçe](README_TR.md)\n")
    print(
        "Each cell shows attempt outcomes in order and total model tokens. Each link opens the original change.\n"
    )
    print(
        "Her hücrede sırayla deneme sonuçları ve toplam model tokenı bulunur. Bağlantılar özgün değişikliği açar.\n"
    )
    print("| Code / Kod | English | Türkçe |\n|---|---|---|")
    for code, en, tr in [
        ("F", "Wrong response format", "Yanıt biçimi hatalı"),
        ("I", "Invalid or unchanged line", "Geçersiz veya değişmeyen satır"),
        ("M", "No unique match", "Tek bir eşleşme bulunamadı"),
        ("E", "Edit failed byte check", "Düzenleme bayt denetimini geçemedi"),
        ("T", "Regression test did not pass", "Hatayı gösteren test geçmedi"),
        ("R", "An existing check did not pass", "Mevcut testlerden biri geçmedi"),
        ("P", "All four checks passed", "Dört denetim geçti"),
    ]:
        print(f"| {code} | {en} | {tr} |")
    print(
        "\n| SymPy | BM25 title / başlık | Ahsare title / başlık | BM25 full / tam | Ahsare full / tam | Ahsare GBNF |"
    )
    print("|---|---:|---:|---:|---:|---:|")
    for a, b, c in zip(*runs, strict=True):
        assert a["control"] == b["control"] == c["control"]
        pr = a["control"]["id"].split("-")[-1]
        cells = [
            cell(r[k])
            for r, k in [
                (a, "bm25"),
                (a, "ahsare"),
                (b, "bm25_full"),
                (b, "issue"),
                (c, "issue"),
            ]
        ]
        print(
            f"| [#{pr}](https://github.com/sympy/sympy/pull/{pr}) | "
            + " | ".join(cells)
            + " |"
        )


if __name__ == "__main__":
    table()
