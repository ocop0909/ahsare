# Text and map programs

Seven programs that work texts and maps, each with a Python twin that prints the same line
(twenty-seventh round, docs/DESIGN_V27.md):

| Program | What it does |
| :--- | :--- |
| `tokens` | builds an 800,000-character text, reads it character by character with `text[i]` and cuts it into 150,000 words with `text[a..b]` |
| `concat` | grows a text 400,000 times with `+=`, splits it into lines, slices it |
| `joinsplit` | joins 100,000 lines, splits them again, trims, splits each at `", "`, replaces, upper-cases, compares |
| `mapbuild` | adds 200,000 keys out of order, reads and changes every one, walks the map in key order, takes half out |
| `groups` | puts 300,000 numbers into a map of 1,000 lists with `groups[key].push(i)` |
| `wordfreq` | counts the words of a 220,000-word text and sorts them by count |
| `slices` | cuts a 256,000-character Turkish text into words by position, then reads words out of it through a function (forty-second round, docs/DESIGN_V42.md) |

    python3 bench/loops/time.py --dir bench/textmap --check target/release/ahsare
    python3 bench/loops/time.py --dir bench/textmap OLD_AHSARE NEW_AHSARE 15

`textmap.json` holds the times of the twenty-seventh round (median of 15, ms, the build before
the round, the round's build and Python 3.13.18; `tokens` ran once on the old build, which
took two minutes).
