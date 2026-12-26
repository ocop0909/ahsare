"""Generate bilingual per-case traceability including every exclusion."""

from report import DATA, report

REPOS = {
    "networkx": "networkx/networkx",
    "packaging": "pypa/packaging",
    "more-itertools": "more-itertools/more-itertools",
    "click": "pallets/click",
    "attrs": "python-attrs/attrs",
    "jinja": "pallets/jinja",
}


def label(task, method):
    if method not in task:
        return "–"
    m = task[method]
    d = task.get("differential", {})
    if d.get("search") == ("trial" if method == "rules" else method):
        return "D+" if d["matches"] else "D−"
    if m["exact"]:
        return "K" if task["id"].startswith("0989e06") else "E"
    if m["suitePass"]:
        return "S"
    return "X" if m["attempts"] else "0"


def render():
    print("""# All screened changes · Taranan tüm değişiklikler

[English](README.md) · [Türkçe](README_TR.md)

F and L are the ranks of the first row in the right file and the changed line. Tokens include every baseline model retry. The final nine tasks use new projects. The exception follow-up only covers the first 21.

F, doğru dosyadan gelen ilk satırın sırası. L, değişen satırın sırası. Token sayısı karşılaştırma modelinin tüm tekrarlarını içerir. Son dokuz görev farklı projelerdendir. İstisna deneyi yalnızca ilk 21 kaydı kapsar.

| Code / Kod | English | Türkçe |
|---|---|---|
| OK | Reproduced and verified control | Doğrulanan hata ve kontrol |
| REF | Unusable reference, costs retained | Özgün çözüm ortamda doğrulanamadı, maliyet dahil |
| CFG | Test configuration only | Yalnızca test ayarı |
| NO | No reproducible red test | Testle hata üretilemedi |
| TRACE | No usable production trace | Kullanılabilir kaynak izi yok |
| E | Same file bytes and suite counts as upstream | Özgün dosya ve test sayıları birebir |
| K | Exact after seeing fix | Çözüm görüldükten sonra birebir |
| D+ / D− | Same / different outcomes on additional inputs | Ek girdilerde aynı / farklı sonuç |
| S | Suite only | Yalnızca test takımı geçti |
| X / 0 / – | No accepted result / no proposal / outside scope | Kabul yok / öneri yok / kapsam dışı |

| Project | Fix | Control | F | L | Qwen | Tokens | Rules | Context | Exception |
|---|---|---|---:|---:|---|---:|---|---|---|""")
    for row in report(DATA)["tasks"]:
        repo = row["project"]
        k = row["id"]
        control = {
            "fixture": "CFG",
            "no reproducible failure": "NO",
            "empty trace": "TRACE",
            "no production trace": "TRACE",
        }.get(row.get("reason"), "OK" if row.get("valid") else "REF")
        columns = [
            repo,
            f"[{k[:7]}](https://github.com/{REPOS[repo]}/commit/{k})",
            control,
            row.get("fileRank") or "–",
            row.get("lineRank") or "–",
            label(row, "model"),
            row.get("model", {}).get("tokens", "–"),
            label(row, "rules"),
            label(row, "context"),
            label(row, "exception"),
        ]
        print("| " + " | ".join(map(str, columns)) + " |")


if __name__ == "__main__":
    render()
