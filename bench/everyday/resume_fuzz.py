"""Random scripts that fail, are mended and are resumed (docs/DESIGN_V72.md).

    python3 bench/everyday/resume_fuzz.py <ahsare> [programs] [-v]

Each program changes files and starts commands. It is run with an error at a random line,
mended, and gone on with by `ahsare resume`. The folder must then be what the mended program
makes of a fresh folder. Three ways of mending:

  same     the error is taken out: no command may have run twice
  edited   a line before the error is another one too
  input    an input file was edited while the program stood
"""

import os
import random
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

# What Ahsare lacks must show as an error here, not be run by Python for it.
os.environ["AHSARE_PYTHON"] = "0"

FILES = ["a.txt", "b.txt", "c.txt", "d/e.txt", "d/f.txt"]


def line(r, k):
    f, g = r.choice(FILES), r.choice(FILES)
    kind = r.randrange(12)
    if kind == 0:
        return f"open({f!r}, 'w').write('w{k}\\n')"
    if kind == 1:
        return f"with open({f!r}, 'a') as h:\n    h.write('a{k}\\n')\n    h.write('b{k}\\n')"
    if kind == 2:
        return f"text = open({f!r}).read() if os.path.exists({f!r}) else 'none'\nopen({g!r}, 'a').write(str(len(text)) + text[-9:])"
    if kind == 3:
        return f"if os.path.exists({f!r}):\n    os.remove({f!r})"
    if kind == 4:
        return f"if os.path.exists({f!r}) and {f!r} != {g!r}:\n    shutil.move({f!r}, {g!r})"
    if kind == 5:
        return f"if os.path.exists({f!r}) and {f!r} != {g!r}:\n    shutil.copy({f!r}, {g!r})"
    if kind == 6:
        return f"os.makedirs('n{k % 3}/x', exist_ok=True)\nopen('n{k % 3}/x/' + 'y', 'a').write('{k}')"
    if kind == 7:
        return f"if os.path.isdir('n{k % 3}'):\n    shutil.rmtree('n{k % 3}')"
    if kind == 8:
        return f"open('in.log', 'a').write(open('in{k % 2}.txt').read())"
    # Commands: each says that it ran, and works on the program's files.
    if kind == 9:
        return f"subprocess.run('echo {k} >> ran.log; echo c{k} >> {f}', shell=True)"
    if kind == 10:
        return f"subprocess.run(['cp', 'in{k % 2}.txt', 'cp{k}.txt'])\nsubprocess.run('echo {k} >> ran.log', shell=True)"
    return f"got = subprocess.run('echo {k} >> ran.log; cat {f} 2>/dev/null | wc -c', shell=True, capture_output=True, text=True).stdout\nopen({g!r}, 'a').write(got.strip() + ';')"


def snapshot(folder, skip):
    out = {}
    for p in sorted(folder.rglob("*")):
        name = p.relative_to(folder).as_posix()
        if name not in skip:
            out[name] = p.read_bytes() if p.is_file() else None
    return out


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("-")]
    exe, count = str(Path(args[0]).resolve()), int(args[1]) if len(args) > 1 else 200
    odd = []
    saved = {"same": 0, "edited": 0, "input": 0}
    left = stopped = 0
    for seed in range(count):
        r = random.Random(seed)
        n = r.randint(3, 14)
        lines = [line(r, k) for k in range(n)]
        at = r.randint(1, n)
        way = ["same", "edited", "input"][seed % 3]
        head = "import os, shutil, subprocess\n"
        bad = head + "\n".join(lines[:at] + ["raise ValueError('here')"] + lines[at:]) + "\n"
        if way == "edited":
            lines[r.randrange(at)] = line(r, 90 + r.randrange(9))
        good = head + "\n".join(lines) + "\n"
        with tempfile.TemporaryDirectory() as d:
            one, two = Path(d) / "one", Path(d) / "two"
            for folder in (one, two):
                (folder / "d").mkdir(parents=True)
                for i in range(2):
                    (folder / f"in{i}.txt").write_text(f"input {i}\n")
                (folder / "a.txt").write_text("was here\n")
            env = dict(os.environ, AHSARE_UNDO_DIR=str(Path(d) / "runs"))

            def run(folder, text, *words):
                (folder / "job.py").write_text(text)
                return subprocess.run([exe, *words, "job.py"], cwd=folder, env=env, capture_output=True, text=True)

            first = run(one, bad)
            if way == "input":
                time.sleep(0.02)  # a later moment by the disk's clock
                (one / "in0.txt").write_text("edited\n")
                (two / "in0.txt").write_text("edited\n")
            before = snapshot(one, {"job.py"})
            if "= resume:" not in first.stderr:
                # No command came before the error: undone and run again.
                subprocess.run([exe, "undo"], cwd=one, env=env, capture_output=True)
                got = run(one, good)
            else:
                got = run(one, good, "resume")
                saved[way] += "not run again" in got.stderr
                if "resume: stopped, and nothing was changed" in got.stderr:
                    # Another program before its first command: nothing may have been touched.
                    stopped += 1
                    if snapshot(one, {"job.py"}) != before:
                        odd.append((seed, "stopped"))
                    continue
            want = run(two, good)
            skip = {"job.py"} if way == "same" else {"job.py", "ran.log"}
            a, b = snapshot(two, skip), snapshot(one, skip)
            if way != "same":
                # What a command did past the point of going on is not taken back.
                later = {f"cp{k}.txt" for k in range(100)}
                a, b = ({k: v for k, v in x.items() if k not in later or k in a} for x in (a, b))
            if "is not taken back" in got.stderr and a != b:
                # Commands ran that the mended program came to on another way: said, and theirs.
                left += 1
                continue
            if a != b or got.returncode != want.returncode or got.stdout != want.stdout:
                odd.append((seed, way))
                if "-v" in sys.argv and len(odd) <= 3:
                    print(f"--- seed {seed} ({way})\n{bad}\n--- mended\n{good}\n{first.stderr}\n{got.stderr}")
                    for k in sorted(set(a) | set(b)):
                        if a.get(k, "-") != b.get(k, "-"):
                            print("  ", k, "fresh", a.get(k, "-"), "resumed", b.get(k, "-"))
    print(f"{count} programs: {len(odd)} left another folder than a fresh run; "
        f"commands saved in {saved}; {left} said that a command's own changes stay, {stopped} were stopped; {odd[:12]}")
    sys.exit(1 if odd else 0)


main()
