"""Frozen synthetic projects, public vocabulary and independent expected outcomes.
The agent receives only the checked module, its bilingual terms and the request.
"""

from dataclasses import dataclass

PROJECTS = {
    "ferry": (
        ("bike_limit", "bicycle capacity", "bisiklet kapasitesi"),
        ("car_limit", "car capacity", "araç kapasitesi"),
        ("bike_wait", "bicycle wait", "bisiklet bekleme süresi"),
        ("car_wait", "car wait", "araç bekleme süresi"),
    ),
    "studio": (
        ("voice_slots", "voice channels", "ses kanalları"),
        ("video_slots", "video channels", "görüntü kanalları"),
        ("voice_span", "audio duration", "ses süresi"),
        ("video_span", "video duration", "görüntü süresi"),
    ),
    "orchard": (
        ("apple_boxes", "apple crates", "elma kasaları"),
        ("pear_boxes", "pear crates", "armut kasaları"),
        ("apple_chill", "apple cooling", "elma soğutma"),
        ("pear_chill", "pear cooling", "armut soğutma"),
    ),
    "observatory": (
        ("north_frames", "northern frames", "kuzey kareleri"),
        ("south_frames", "southern frames", "güney kareleri"),
        ("north_time", "northern exposure", "kuzey pozlama"),
        ("south_time", "southern exposure", "güney pozlama"),
    ),
    "library": (
        ("adult_loans", "adult loans", "yetişkin ödünç sayısı"),
        ("junior_loans", "child loans", "çocuk ödünç sayısı"),
        ("adult_hold", "adult reservation", "yetişkin rezervasyonu"),
        ("junior_hold", "child reservation", "çocuk rezervasyonu"),
    ),
    "warehouse": (
        ("cold_bins", "chilled bins", "soğuk raflar"),
        ("dry_bins", "dry bins", "kuru raflar"),
        ("cold_delay", "chilled storage", "soğuk depolama"),
        ("dry_delay", "dry storage", "kuru depolama"),
    ),
}


@dataclass(frozen=True)
class Rule:
    name: str
    en: str
    tr: str
    value: int
    unit: str
    guarded: bool


def rules(project):
    k = list(PROJECTS).index(project)
    for j, (name, en, tr) in enumerate(PROJECTS[project]):
        value = (40 + 10 * (k + j)) if j < 2 else 60 * (4 + k + j)
        yield Rule(name, en, tr, value, "count" if j < 2 else "s", j == 3)


def module(project, edit=None):
    rows = []
    for r in rules(project):
        n = edit[1] if edit and edit[0] == r.name else r.value
        args, guard = ("priority: Bool, ", "priority and ") if r.guarded else ("", "")
        rows.append(
            f"# @id {r.name}\nfn {r.name}({args}n: Int) -> Bool:\n    return {guard}n <= {n}\n"
        )
    return "".join(rows)


def tasks():
    for k, project in enumerate(PROJECTS):
        for j, r in enumerate(rules(project)):
            for kind in range(5):
                tr = (k + j + kind) % 2
                phrase = r.tr if tr else r.en
                if r.guarded:
                    phrase += " (sadece priority)" if tr else " (only priority)"
                a, b = 3 + k + j, 2 + j
                value = [
                    r.value + 17,
                    r.value + a,
                    r.value - b,
                    r.value - 7,
                    r.value * 9 // 10 if j < 2 else r.value + 180,
                ][kind]
                boundary = value + 1
                last = (
                    (f"{phrase} sınırını %10 azalt", f"decrease {phrase} by 10%")
                    if j < 2
                    else (
                        f"{phrase} sınırını {value // 60} dakika yap",
                        f"set {phrase} to {value // 60} minutes",
                    )
                )
                tr_text, en_text = [
                    (f"{phrase} sınırını {value} yap", f"set {phrase} to {value}"),
                    (f"{phrase} sınırını {a} artır", f"increase {phrase} by {a}"),
                    (f"{phrase} sınırını {b} düşür", f"reduce {phrase} by {b}"),
                    (
                        f"{phrase} için {boundary} ve üzerini reddet",
                        f"reject {boundary} or more for {phrase}",
                    ),
                    last,
                ][kind]
                yield (
                    f"{project}-{j}-{kind}",
                    project,
                    "tr" if tr else "en",
                    tr_text if tr else en_text,
                    (r.name, value),
                )
        first, second, third, fourth = rules(project)
        for j, (turkish, english) in enumerate(
            [
                (f"{first.tr} veya {second.tr} 50 yap", f"set {first.en} or {second.en} to 50"),
                (f"{third.tr} sınırını artır", f"increase {third.en}"),
                (f"{first.tr} 50 mi 60 mı", f"{first.en} 50 or 60"),
                (f"{third.tr} 3 birim yap", f"set {third.en} to 3 units"),
                (f"{fourth.tr} sınırını 45 yap", f"set {fourth.en} to 45"),
            ]
        ):
            tr = (k + j) % 2
            yield (
                f"{project}-q-{j}",
                project,
                "tr" if tr else "en",
                turkish if tr else english,
                None,
            )


if __name__ == "__main__":
    from collections import Counter

    rows = list(tasks())
    assert len({t[0] for t in rows}) == 150
    print(Counter((lang, expected is None) for _, _, lang, _, expected in rows))
