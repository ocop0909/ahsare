"""Learn verified one-line edits from a trusted local Git repository, without checkout."""

import argparse
import json
import re
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path


def git(repo, *args):
    return subprocess.check_output(["git", "-C", repo, *args], timeout=30)


def project_files(repo, commit, dest):
    archive = dest.parent / "snapshot.tar"
    size = 0
    count = 0
    for row in git(repo, "ls-tree", "-r", "-l", "-z", commit).split(b"\0"):
        if not row:
            continue
        mode, kind, _, length = row.partition(b"\t")[0].split()
        if kind != b"blob" or mode not in (b"100644", b"100755"):
            raise ValueError("special file")
        size += int(length)
        count += 1
        if size > 64 * 1024**2 or count > 12000:
            raise ValueError("snapshot size")
    git(repo, "archive", "--format=tar", "--output=" + str(archive), commit)
    dest.mkdir()
    with tarfile.open(archive, mode="r:") as tar:
        for entry in tar:
            if entry.isdir():
                continue
            path = Path(entry.name)
            if path.is_absolute() or ".." in path.parts or not entry.isfile():
                raise ValueError("invalid archive")
            if any(part.startswith(".") for part in path.parts):
                continue
            target = dest / path
            target.parent.mkdir(parents=True, exist_ok=True)
            with tar.extractfile(entry) as src:
                target.write_bytes(src.read())


def teach(repo, commit, bank, package):
    rev = git(repo, "rev-list", "--parents", "-n", "1", commit).decode().split()
    if len(rev) != 2:
        return {"skip": "not single parent"}
    _, parent = rev
    paths = (
        git(repo, "diff", "--name-only", "--no-renames", "-z", parent, commit)
        .decode()
        .rstrip("\0")
        .split("\0")
    )
    tests = [p for p in paths if re.fullmatch(r"tests/(?:[\w-]+/)*test_[\w-]+\.py", p)]
    if len(paths) != 2 or len(tests) != 1:
        return {"skip": "expected one test and one source"}
    test = tests[0]
    source = next(p for p in paths if p != test)
    if source.startswith("tests/") or not re.fullmatch(
        r"(?:[\w-]+/)*[\w-]+\.py", source
    ):
        return {"skip": "source"}
    stats = git(
        repo, "diff", "--numstat", "--no-renames", parent, commit, "--", source
    ).split(b"\t")[:2]
    if stats != [b"1", b"1"]:
        return {"skip": "diff size"}
    with tempfile.TemporaryDirectory() as d:
        tree = Path(d) / "project"
        project_files(repo, commit, tree)
        if not (tree / test).is_file() or not (tree / source).is_file():
            raise ValueError("missing file")
        corrected = Path(d) / "after.py"
        corrected.write_bytes(git(repo, "show", commit + ":" + source))
        (tree / source).write_bytes(git(repo, "show", parent + ":" + source))
        cmd = [
            sys.executable,
            Path(__file__).with_name("rescue.py"),
            tree,
            test,
            "--teach",
            source,
            corrected,
            "--bank",
            bank,
            "--json",
        ]
        if package:
            cmd.extend(["--package", package])
        result = subprocess.run(cmd, capture_output=True, check=False, text=True)
        if result.returncode not in (0, 1, 2) or not result.stdout:
            raise RuntimeError("rescue failed")
        report = json.loads(result.stdout)
        if result.returncode:
            return {"skip": report.get("reason", report["status"])}
        return {"rule": report["saved"]["rule"], "suite": report["suite"]}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("repo", type=Path)
    parser.add_argument("--bank", required=True, type=Path)
    parser.add_argument("--package")
    parser.add_argument("--limit", type=int, default=10)
    parser.add_argument("--lang", choices=("tr", "en"), default="en")
    args = parser.parse_args()
    tr = args.lang == "tr"
    repo = args.repo.resolve(strict=True)
    if (
        not 1 <= args.limit <= 100
        or args.bank.resolve().is_relative_to(repo)
        or args.bank.suffix != ".json"
        or args.bank.is_symlink()
        or not args.bank.parent.is_dir()
    ):
        parser.error(
            "Proje dışında bir JSON dosyası ve 1-100 arası sınır gerekir"
            if tr
            else "use an external JSON bank and limit 1-100"
        )
    if (
        Path(git(repo, "rev-parse", "--show-toplevel").decode().strip()).resolve()
        != repo
    ):
        parser.error("Git kök dizinini seçin" if tr else "select the Git project root")
    records = []
    commits = (
        git(repo, "rev-list", "--first-parent", f"--max-count={args.limit}", "HEAD")
        .decode()
        .splitlines()
    )
    for commit in commits:
        try:
            row = teach(repo, commit, args.bank, args.package)
        except (ValueError, tarfile.TarError) as err:
            row = {"skip": str(err)[:120]}
        records.append({"commit": commit, **row})
    passed = sum("rule" in r for r in records)
    print(
        json.dumps({"records": records, "verified": passed, "modelCalls": 0}, indent=2)
    )
    print(
        "Doğrulanan örnek" if tr else "Verified examples",
        passed,
        "/",
        len(records),
        file=sys.stderr,
    )
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
