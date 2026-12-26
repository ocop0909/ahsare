"""Find a Python edit from one failing test module without changing the checkout."""

import argparse
import difflib
import hashlib
import json
import os
import re
import shutil
import stat
import subprocess
import sys
import tempfile
from functools import partial
from pathlib import Path

BENCH = Path(__file__).resolve().parents[1] / "bench"
for folder in ("live", "blind", "wild", "hundred", "learn"):
    sys.path.insert(0, str(BENCH / folder))

STATUS = {
    "review": ("Review patch", "Yamayı incele"),
    "no_candidate": ("No accepted edit", "Kabul edilen değişiklik yok"),
    "suite_failed": ("Project tests failed", "Proje testleri geçmedi"),
    "no_failure": ("No reproducible failure", "Hata yeniden üretilemedi"),
    "unavailable": (
        "Check environment and test path",
        "Ortamı ve test yolunu kontrol et",
    ),
}


def snapshot(source, root):
    total = 0
    count = 0
    for folder, dirs, files in os.walk(source):
        here = Path(folder)
        dirs[:] = sorted(
            d
            for d in dirs
            if not d.startswith(".")
            and d
            not in {"venv", "__pycache__", "node_modules", "dist", "target", "build"}
            and not (here / d).is_symlink()
        )
        dest = root / here.relative_to(source)
        dest.mkdir(exist_ok=True, parents=True, mode=0o755)
        dest.chmod(0o755)
        for name in sorted(files):
            src = here / name
            if name.startswith(".") or src.suffix.lower() not in {
                ".py",
                ".pyi",
                ".toml",
                ".cfg",
                ".ini",
                ".txt",
                ".json",
                ".csv",
                ".rst",
                ".md",
                ".yaml",
                ".yml",
            }:
                continue
            meta = src.lstat()
            if not stat.S_ISREG(meta.st_mode):
                continue
            count += 1
            total += meta.st_size
            if count > 12000 or total > 64 * 1024**2:
                raise ValueError("snapshot size")
            shutil.copyfile(src, dest / name)
            (dest / name).chmod(0o644)


def project(root, package, test):
    if (
        not re.fullmatch(r"tests/(?:[\w-]+/)*[\w-]+\.py", test)
        or not (root / test).is_file()
    ):
        raise ValueError("expected tests/path.py")
    if not package:
        choices = [
            p.parent.name
            for base in (root, root / "src")
            for p in base.glob("*/__init__.py")
            if p.parent.name not in {"tests", "src", "docs", "examples"}
        ]
        if len(choices) != 1:
            raise ValueError("specify --package")
        package = choices[0]
    if not package.isidentifier() or not any(
        (base / package / "__init__.py").is_file()
        or (base / (package + ".py")).is_file()
        for base in (root, root / "src")
    ):
        raise ValueError("package")
    return {"local": True, "repo": "local/" + package, "test": test, "fix": "local"}


def diff(before, after, path):
    lines = difflib.unified_diff(
        before.decode().splitlines(True),
        after.decode().splitlines(True),
        "a/" + path,
        "b/" + path,
    )
    return "".join(
        s if s.endswith("\n") else s + "\n\\ No newline at end of file\n" for s in lines
    )


def propose(root, case, response=None, *, library=None, example=None, save=None):
    from answer import review, ticket
    from assist import assist
    from env import passed
    from preserve import preserve
    from trial import repair

    if example:
        from notebook import demonstrate

        strategy = partial(demonstrate, example=example)
    elif response is not None:
        strategy = partial(review, response=response)
    else:
        strategy = partial(assist, extra="first", library=library)
    result, chosen = repair({**case, "facts": bool(library)}, root, strategy, preserve)
    arm = result["lean"]
    attempts = arm.get("trials", [])
    trace = result["trace"]
    report = {
        "status": "no_candidate",
        "ranked": result["top"][:2],
        "attempts": len(attempts),
        "vetoes": sum("veto" in t for t in attempts),
        "modelCalls": 0,
        "trace": trace,
    }
    if library:
        report["library"] = library["digest"]
        report["filtered"] = len(arm.get("filtered", []))
        report["learnedAttempts"] = sum(
            t["kind"].startswith("learn/") for t in attempts
        )
    if trace["code"] != 1:
        report["status"] = "no_failure" if trace["code"] == 0 else "unavailable"
    if "selected" in arm:
        report["suite"] = arm["suite"]["counts"]
        if not passed(arm["suite"]):
            report["status"] = "suite_failed"
            return report
        last = attempts[-1]
        before = (root / arm["path"]).read_bytes()
        if hashlib.sha256(before).hexdigest() != result["source"]:
            raise ValueError("snapshot changed")
        if save is not None:
            from notebook import remember

            report["saved"] = remember(save, before, chosen[last["candidate"]])
        if not last["preserve"]["shared"]:
            report["warning"] = "no_shared_calls"
        report.update(
            status="review",
            file=arm["path"],
            source=result["source"],
            method=last["kind"],
            preserve=last["preserve"],
            patch=diff(before, chosen[last["candidate"]], arm["path"]),
        )
    if "handoff" in result:
        report["base"] = ticket(root, case["test"], result["top"][0], arm["visible"])
        report.update(handoff=result["handoff"], source=result["source"])
    return report


def demo(root):
    root.mkdir(mode=0o755)
    (root / "demo").mkdir()
    (root / "tests").mkdir()
    (root / "demo/__init__.py").write_text(
        "def is_count(value):\n    return isinstance(value, int)\n"
    )
    (root / "tests/test_count.py").write_text(
        "from demo import is_count\n"
        "def test_number():\n    assert is_count(3)\n"
        "def test_flag():\n    assert not is_count(True)\n"
    )


def main():
    tr = "--lang=tr" in sys.argv or any(
        a == "--lang" and b == "tr" for a, b in zip(sys.argv, sys.argv[1:])
    )
    parser = argparse.ArgumentParser(
        description="Hata veren bir Python testiyle geçici kopyada yama ara."
        if tr
        else __doc__
    )
    parser.add_argument("repo", type=Path, nargs="?")
    parser.add_argument("--demo", action="store_true")
    parser.add_argument(
        "--answer",
        type=Path,
        help="base ve edits alanları olan yerel JSON dosyası"
        if tr
        else "local JSON file with base and edits",
    )
    parser.add_argument(
        "--bank",
        type=Path,
        help="yerel kural dosyası" if tr else "local rule bank (.json)",
    )
    parser.add_argument(
        "--teach",
        nargs=2,
        metavar=("SOURCE", "FIXED"),
        help="düzeltmeyi sına ve öğren" if tr else "check and learn a correction",
    )
    parser.add_argument(
        "--remember",
        action="store_true",
        help="doğrulanan yanıtı öğren" if tr else "learn a checked agent answer",
    )
    parser.add_argument(
        "--rules",
        action="store_true",
        help="kuralları göster" if tr else "inspect rule shapes",
    )
    parser.add_argument(
        "--forget",
        metavar="ID",
        help="yerel kuralı kaldır" if tr else "remove local rule",
    )
    parser.add_argument(
        "--no-memory",
        action="store_true",
        help="öğrenilen kuralları kapat" if tr else "disable learned proposals",
    )
    parser.add_argument("test", nargs="?", help="tests/test_example.py")
    parser.add_argument(
        "--package", help="Python paket adı" if tr else "Python import name"
    )
    parser.add_argument("--lang", choices=("tr", "en"), default="en")
    parser.add_argument(
        "--json",
        action="store_true",
        help="çözülemeyen görevin kısa bağlamını ekle"
        if tr
        else "include bounded local context for unresolved tasks",
    )
    args = parser.parse_args()
    if (
        args.teach
        and args.answer
        or args.remember
        and not args.answer
        or (args.teach or args.remember or args.forget)
        and not args.bank
        or args.no_memory
        and (args.bank or args.rules)
        or (args.rules or args.forget)
        and (args.demo or args.repo or args.test or args.answer or args.teach)
        or args.rules
        and args.forget
    ):
        parser.error(
            "Seçenekler uyumsuz veya --bank eksik"
            if tr
            else "incompatible options or missing --bank"
        )
    if not (args.rules or args.forget) and (
        args.demo
        and (args.repo or args.test or args.package)
        or not args.demo
        and not (args.repo and args.test)
    ):
        parser.error(
            "--demo veya PROJE tests/test_ornek.py kullanın"
            if tr
            else "use --demo or REPO tests/test_example.py"
        )
    os.environ.setdefault("RUNNER_TEMP", tempfile.gettempdir())
    bundled = BENCH.parent / "ahsare"
    cli = shutil.which(
        os.environ.get("AHSARE_CLI", str(bundled) if bundled.is_file() else "ahsare")
    )
    try:
        os.environ["AHSARE_CLI"] = str(Path(cli).resolve()) if cli else "ahsare"
        from memory import load

        default = BENCH / "learn/results/rules.json"
        if (
            args.bank
            and args.bank.resolve() == default.resolve()
            and (args.forget or args.remember or args.teach)
        ):
            raise ValueError("bundled bank is read-only")
        if args.rules or args.forget:
            from notebook import display, forget

            library = (
                forget(args.bank, args.forget)
                if args.forget
                else load(args.bank or default)
            )
            print(json.dumps(display(library), ensure_ascii=False, indent=2))
            return 0
        if not cli:
            raise ValueError("AHSARE_CLI")
        with tempfile.TemporaryDirectory() as d:
            root = Path(d) / "tree"
            if args.demo:
                args.repo = Path(d) / "sample"
                demo(args.repo)
                args.test = "tests/test_count.py"
            source = args.repo.resolve(strict=True)
            if not source.is_dir() or root.is_relative_to(source):
                raise ValueError("project directory")
            save = args.bank if args.teach or args.remember else None
            if save and (
                save.resolve().is_relative_to(source)
                or args.teach
                and save.resolve() == Path(args.teach[1]).resolve()
            ):
                raise ValueError("store the bank outside the project and example")
            library = (
                None
                if save or args.answer or args.no_memory
                else load(args.bank or default)
            )
            snapshot(source, root)
            response = None
            if args.answer:
                from edit_protocol import unique

                with args.answer.open("rb") as f:
                    raw = f.read(65537)
                if len(raw) > 65536:
                    raise ValueError("answer size")
                response = json.loads(raw, object_pairs_hook=unique)
                if type(response) is not dict:
                    raise ValueError("answer")
            report = propose(
                root,
                project(root, args.package, args.test),
                response,
                library=library,
                example=args.teach,
                save=save,
            )
    except (
        ValueError,
        OSError,
        RuntimeError,
        SyntaxError,
        subprocess.SubprocessError,
    ) as err:
        report = {"status": "unavailable", "reason": str(err)[:160]}
    status = report["status"]
    if args.json:
        print(json.dumps(report, ensure_ascii=False))
    else:
        print(
            STATUS[status][args.lang == "tr"],
            report.get("reason", ""),
            " ".join(report.get("ranked", [])),
            file=sys.stderr,
        )
        if "saved" in report:
            print(
                "Öğrenildi" if tr else "Saved", report["saved"]["rule"], file=sys.stderr
            )
        if report.get("warning"):
            print(
                "Ortak çağrı yok" if args.lang == "tr" else "No shared calls",
                file=sys.stderr,
            )
        if "patch" in report:
            print(report["patch"], end="")
    return 0 if status == "review" else (2 if status == "unavailable" else 1)


if __name__ == "__main__":
    sys.exit(main())
