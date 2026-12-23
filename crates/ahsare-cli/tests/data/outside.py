import filecmp
import os
import shutil
import stat
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor, as_completed
from contextlib import suppress
from pathlib import Path

print(os.path.basename(__file__), Path(__file__).resolve().parent == Path(os.path.dirname(os.path.abspath(__file__))).resolve())
d = tempfile.mkdtemp()
os.chdir(d)
print(os.path.isabs(__file__), os.path.exists(__file__))
with open("o.txt", "w") as f:
    r = subprocess.run(["echo", "one"], stdout=f, check=True)
with open("o.txt", "a") as f:
    print(r.returncode, subprocess.run(["echo", "two"], stdout=f).returncode)
with open("b.bin", "wb") as f:
    subprocess.run(["printf", "a\\377"], stdout=f, stderr=subprocess.DEVNULL)
with open("e.txt", "w") as f:
    subprocess.run("echo bad >&2; echo good", shell=True, stdout=subprocess.DEVNULL, stderr=f)
print(repr(open("o.txt").read()), open("b.bin", "rb").read(), repr(open("e.txt").read()))
print(repr(subprocess.run(["cat"], stdin=open("o.txt"), capture_output=True, text=True).stdout))
os.system("ln -s o.txt l.txt; ln -s gone dead")
print(os.readlink("l.txt"), os.path.lexists("dead"), os.path.exists("dead"), os.path.lexists("no"), os.path.islink("l.txt"))
print(stat.S_ISREG(os.stat("l.txt").st_mode), stat.S_ISLNK(os.lstat("l.txt").st_mode), os.lstat("l.txt").st_size, os.lstat("o.txt").st_size)
shutil.copy("o.txt", "c.txt")
print(filecmp.cmp("o.txt", "c.txt", shallow=False), filecmp.cmp("o.txt", "e.txt", shallow=False))
with os.scandir(".") as it:
    print(sorted(e.name for e in it if e.is_file(follow_symlinks=False)))
print(sorted((e.name, e.is_symlink()) for e in os.scandir(".") if e.name.startswith(("l", "o"))))
with suppress(FileNotFoundError):
    os.remove("never")
    print("not reached")
with suppress(KeyError, ValueError):
    int("x")
print("on")

def job(n):
    if n == 3:
        raise ValueError("three")
    return n * n

with ThreadPoolExecutor(max_workers=4) as pool:
    print(list(pool.map(job, [1, 2])))
    futures = {pool.submit(job, n): n for n in (1, 2, 3)}
    out = []
    for fut in as_completed(futures):
        try:
            out.append((futures[fut], fut.result()))
        except ValueError as err:
            out.append((futures[fut], str(err)))
    print(sorted(out, key=lambda x: x[0]))
with open("new.txt", "x") as f:
    f.write("made")
try:
    open("new.txt", "x")
except FileExistsError as err:
    print(err, open("new.txt").read())
os.chdir("/")
shutil.rmtree(d)
sys.exit(0)
