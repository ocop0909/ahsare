"""Exploratory wording check. These phrases were written after the parser."""

import json
import sys
import tempfile
from pathlib import Path

from request_trial import cli

# Every request here intends the same guarded cutoff, in a fresh source snapshot.
PHRASES = [
    "Premium müşterilerin ücretsiz kargo sınırını 500 TL’den 300 TL’ye indir. Diğer hiçbir şeyi değiştirme.",
    "Ücretsiz kargo (sadece premium) sınırını %40 azalt.",
    "Premium üyeler 300 lira ve üstünde kargo ödemesin.",
    "Kargo bedava olsun, sadece premium için 300 TL'den başlasın.",
    "Ücretsiz kargo barajından premium müşteriler için iki yüz lira düş.",
    "Sadece premium müşteriler için ücretsiz kargo sınırını 300 yap.",
    "Only for premium customers, reduce free shipping from 500 TL to 300 TL.",
    "Decrease free shipping (only premium) by 40%.",
    "Drop the minimum for premium shipping to three hundred.",
    "Give premium shoppers free delivery on orders of at least 300 TL.",
    "Make premium orders of 300 or more ship for free.",
    "Set free shipping (only premium) to 300 TL.",
]


def transfer(binary):
    with tempfile.TemporaryDirectory() as w:
        work = Path(w)
        root = work / "app"
        (root / ".git").mkdir(parents=True)
        path = root / "cart.ahs"
        src = "# @id S\nfn shipping(premium: Bool, total: Int) -> Bool:\n    return premium and total >= 500\n"
        path.write_text(src)
        cli(binary, work, "agent", "term", "@id:S", "TRY", "ücretsiz kargo", "free shipping")
        summary = {"correct": 0, "asked": 0, "wrong": 0}
        for phrase in PHRASES:
            plan = json.loads(cli(binary, work, "agent", "understand", phrase))
            if plan.get("ask"):
                summary["asked"] += 1
            elif (plan["target"], plan["goal"], plan["scope"]) == (
                "@id:S",
                "total>=300",
                "premium=true",
            ):
                summary["correct"] += 1
            else:
                summary["wrong"] += 1
            assert path.read_text() == src
        print(json.dumps(summary))
        assert not summary["wrong"]


if __name__ == "__main__":
    transfer(str(Path(sys.argv[1]).resolve()))
