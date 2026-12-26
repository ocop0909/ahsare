"""Render every scored row from the ledger, including wrong paths and failures."""

from final_report import audit
from report import CASES, grade, records
from route import evaluate, score


def link(i):
    c = CASES[i]
    return f"[{c['repo'].split('/')[-1]} {c['fix'][:7]}](https://github.com/{c['repo']}/commit/{c['fix']})"


def result(m):
    return "≡" if m["exact"] else "✓" if m["passed"] else "△" if m["module"] else "×"


def table():
    data = records("trials")
    extra = records("explore")
    controls = records("checked")
    summary = evaluate(data, extra, controls)
    print("""# Case ledger · Görev kayıtları

[Method / Yöntem](README.md) · [Raw runs / Ham sonuçlar](results/trials.jsonl) · [All controls / Bütün kontroller](results/checked.jsonl)

≡ Exact upstream file / Özgün dosyayla aynı · ✓ Tests passed / Testleri geçti · △ Focused module passed but grading failed / Test dosyası geçti, son denetim kaldı · × No selection / Yama seçilemedi · ! Additional check failed / Ek kontrol başarısız

Token counts include failed requests. The additional column is a separate exploratory run. Each link opens the original change.

Token sayıları başarısız istekleri içerir. Ek sütunu ayrı bir deneydir. Bağlantılar özgün değişikliği açar.

| # | Change / Değişiklik | First file / İlk dosya | Actual / Gerçek | Wide / Geniş | Lean / Dar | Extra / Ek |
|---:|---|---|---|---:|---:|---:|""")
    for j, (row, item) in enumerate(zip(data, summary["cases"], strict=True), 1):
        chosen = (row["top"] or ["—"])[0]
        print(
            f"| {j} | {link(item['index'])} | `{chosen}` | {('✓' if item['first'] else '`' + row['target'] + '`')} | {result(item['wide'])} {item['wide']['tokens']} | {result(item['lean'])} {item['lean']['tokens']} | {result(item['additional'])} |"
        )
    print("""
## Additional cases · Ek kayıtlar

These cases were outside the paired trial. The table shows the exploratory rules. / İlk karşılaştırmanın dışındaki altı kayıtta ek kuralların sonucunu gösteriyoruz.

| Change / Değişiklik | First file / İlk dosya | Actual / Gerçek | Result / Sonuç |
|---|---|---|---:|""")
    for row in extra[len(data) :]:
        i = row["index"]
        print(
            f"| {link(i)} | `{(row['top'] or ['—'])[0]}` | `{row['target']}` | {result(score(row, controls[i]))} |"
        )
    print("""
## Revised policy · Güncellenmiş yöntem

All 36 cases were known when we revised file ranking. Rows 1–30 align with the comparison above. / Dosya seçimini güncellerken 36 görev de biliniyordu. İlk 30 satır yukarıdaki karşılaştırmayla aynı sıradadır.

| # | Change / Değişiklik | First file / İlk dosya | Actual / Gerçek | Local trials / Yerel deneme | Result and tokens / Sonuç ve token |
|---:|---|---|---|---:|---:|""")
    replay = {r["index"]: r for r in records("replay")}
    for j, row in enumerate(records("improved"), 1):
        i = row["index"]
        m = grade(row, controls[i], "lean")
        symbol = "!" if m["passed"] and not audit(row, m, replay[i]) else result(m)
        chosen = (row["top"] or ["—"])[0]
        print(
            f"| {j} | {link(i)} | `{chosen}` | `{row['target']}` | {m['local']} | {symbol} {m['tokens']} |"
        )
    print("""
## Excluded before repair · Onarımdan önce elenenler

Stages show which check failed. Codes are test runner or harness status codes. / Aşama hangi kontrolün geçmediğini gösterir. Kodlar test veya deney programının çıkış durumlarıdır.

| Change / Değişiklik | Stage / Aşama | Code / Kod |
|---|---|---:|""")
    for r in controls:
        if not r["eligible"]:
            k = next(k for k in ("suite", "after", "before") if k in r)
            print(f"| {link(r['index'])} | {k} | {r[k]['code']} |")


if __name__ == "__main__":
    table()
