#!/usr/bin/env python3
"""Token benchmark: how many tokens do the same programs cost in Ahsare and in other languages?

Every task in bench/tokens/tasks/<task>/ holds:

* ``task.md``      - a one-line, language-neutral description of the task,
* ``expected.txt`` - the exact standard output every solution must print,
* ``main.<ext>``   - one idiomatic solution per language, or ``<language>.missing`` with the
                     reason the language cannot express the task with its standard library.

The script runs every solution, fails if any output differs from ``expected.txt``, counts the
tokens of each source file with real BPE tokenizers (tiktoken ``o200k_base`` and
``cl100k_base``) and writes bench/tokens/RESULTS.md. ``--check`` verifies that the committed
RESULTS.md is up to date; ``--check-format`` verifies that every solution is formatted by its
language's standard formatter, so no language is hand-squeezed.
"""

from __future__ import annotations

import argparse
import difflib
import json
import math
import os
import shutil
import subprocess
import sys
import tempfile
from dataclasses import dataclass, field
from pathlib import Path
from typing import Callable, Dict, List, Mapping, Optional, Sequence

REPO_ROOT = Path(__file__).resolve().parent.parent
BENCH_DIR = REPO_ROOT / "bench" / "tokens"
TASKS_DIR = BENCH_DIR / "tasks"
RESULTS_PATH = BENCH_DIR / "RESULTS.md"
ENCODINGS = ("o200k_base", "cl100k_base")
RUN_TIMEOUT_S = 120
BASELINE = "python"


class BenchError(Exception):
    """A task, solution or tool problem that makes the benchmark invalid."""


@dataclass(frozen=True)
class Language:
    key: str
    display: str
    ext: str
    comment_prefixes: tuple

    @property
    def source_name(self) -> str:
        return f"main.{self.ext}"

    @property
    def missing_name(self) -> str:
        return f"{self.key}.missing"


LANGUAGES: tuple = (
    Language("ahsare", "Ahsare", "ahs", ("#",)),
    Language("python", "Python", "py", ("#",)),
    Language("javascript", "JavaScript", "js", ("//", "/*")),
    Language("rust", "Rust", "rs", ("//", "/*")),
    Language("c", "C", "c", ("//", "/*")),
)
LANG_BY_KEY = {lang.key: lang for lang in LANGUAGES}


@dataclass
class Task:
    name: str
    path: Path
    spec: str
    expected: str
    sources: Dict[str, Path] = field(default_factory=dict)
    missing: Dict[str, str] = field(default_factory=dict)


def normalize_output(text: str) -> str:
    """Line endings and trailing whitespace on each line do not count as output differences."""
    lines = text.replace("\r\n", "\n").replace("\r", "\n").split("\n")
    return "\n".join(line.rstrip() for line in lines).rstrip("\n") + "\n"


def comment_lines(lang: Language, source: str) -> List[int]:
    """1-based numbers of lines that are comments; solutions must carry none."""
    found = []
    for number, line in enumerate(source.splitlines(), start=1):
        stripped = line.lstrip()
        if any(stripped.startswith(prefix) for prefix in lang.comment_prefixes):
            if lang.key == "c" and stripped.startswith("#"):
                continue
            found.append(number)
    return found


def discover_tasks(tasks_dir: Path, languages: Sequence[Language] = LANGUAGES) -> List[Task]:
    if not tasks_dir.is_dir():
        raise BenchError(f"task directory not found: {tasks_dir}")
    tasks = []
    for task_dir in sorted(p for p in tasks_dir.iterdir() if p.is_dir()):
        spec_path = task_dir / "task.md"
        expected_path = task_dir / "expected.txt"
        for required in (spec_path, expected_path):
            if not required.is_file():
                raise BenchError(f"{task_dir.name}: missing {required.name}")
        spec = spec_path.read_text(encoding="utf-8").strip()
        if not spec:
            raise BenchError(f"{task_dir.name}: task.md is empty")
        task = Task(
            name=task_dir.name,
            path=task_dir,
            spec=spec,
            expected=normalize_output(expected_path.read_text(encoding="utf-8")),
        )
        known = {"task.md", "expected.txt"}
        for lang in languages:
            source = task_dir / lang.source_name
            missing = task_dir / lang.missing_name
            known.update({lang.source_name, lang.missing_name})
            if source.is_file() and missing.is_file():
                raise BenchError(
                    f"{task_dir.name}: both {source.name} and {missing.name} exist for {lang.display}"
                )
            if source.is_file():
                text = source.read_text(encoding="utf-8")
                lines = comment_lines(lang, text)
                if lines:
                    raise BenchError(
                        f"{task_dir.name}/{source.name}: comments are not allowed (lines {lines})"
                    )
                task.sources[lang.key] = source
            elif missing.is_file():
                reason = missing.read_text(encoding="utf-8").strip()
                if not reason:
                    raise BenchError(f"{task_dir.name}/{missing.name}: the reason is empty")
                task.missing[lang.key] = reason
            else:
                raise BenchError(
                    f"{task_dir.name}: no {source.name} and no {missing.name} for {lang.display}"
                )
        unknown = sorted(p.name for p in task_dir.iterdir() if p.name not in known)
        if unknown:
            raise BenchError(f"{task_dir.name}: unexpected files {unknown}")
        tasks.append(task)
    if not tasks:
        raise BenchError(f"no tasks found in {tasks_dir}")
    return tasks


def _run(cmd: Sequence[str], cwd: Path, what: str) -> str:
    try:
        proc = subprocess.run(
            list(cmd),
            cwd=cwd,
            capture_output=True,
            text=True,
            timeout=RUN_TIMEOUT_S,
        )
    except FileNotFoundError as exc:
        raise BenchError(f"{what}: tool not found: {cmd[0]}") from exc
    except subprocess.TimeoutExpired as exc:
        raise BenchError(f"{what}: timed out after {RUN_TIMEOUT_S}s") from exc
    if proc.returncode != 0:
        detail = (proc.stderr or proc.stdout).strip()
        raise BenchError(f"{what}: exit code {proc.returncode}\n{detail}")
    return proc.stdout


@dataclass(frozen=True)
class Toolchain:
    ahsare: str
    python: str = sys.executable
    node: str = "node"
    rustc: str = "rustc"
    cc: str = "cc"


def run_solution(lang_key: str, source: Path, tools: Toolchain, workdir: Path) -> str:
    what = f"{source.parent.name}/{source.name}"
    if lang_key == "ahsare":
        return _run([tools.ahsare, "run", str(source)], workdir, what)
    if lang_key == "python":
        return _run([tools.python, str(source)], workdir, what)
    if lang_key == "javascript":
        return _run([tools.node, str(source)], workdir, what)
    binary = workdir / f"{source.parent.name}-{lang_key}"
    if lang_key == "rust":
        _run(
            [tools.rustc, "--edition", "2021", "-O", "-o", str(binary), str(source)],
            workdir,
            f"{what} (compile)",
        )
    elif lang_key == "c":
        _run(
            [tools.cc, "-std=c11", "-O2", "-Wall", "-Wextra", "-o", str(binary), str(source), "-lm"],
            workdir,
            f"{what} (compile)",
        )
    else:
        raise BenchError(f"unknown language {lang_key}")
    return _run([str(binary)], workdir, what)


def verify_outputs(tasks: Sequence[Task], tools: Toolchain) -> None:
    failures = []
    with tempfile.TemporaryDirectory(prefix="ahsare-token-bench-") as tmp:
        workdir = Path(tmp)
        for task in tasks:
            for lang_key, source in task.sources.items():
                try:
                    actual = normalize_output(run_solution(lang_key, source, tools, workdir))
                except BenchError as exc:
                    failures.append(str(exc))
                    continue
                if actual != task.expected:
                    diff = "".join(
                        difflib.unified_diff(
                            task.expected.splitlines(keepends=True),
                            actual.splitlines(keepends=True),
                            "expected.txt",
                            source.name,
                        )
                    )
                    failures.append(f"{task.name}/{source.name}: wrong output\n{diff}")
    if failures:
        raise BenchError("solutions failed:\n\n" + "\n\n".join(failures))


def load_tokenizers(names: Sequence[str] = ENCODINGS) -> Dict[str, Callable[[str], int]]:
    try:
        import tiktoken
    except ImportError as exc:
        raise BenchError(
            "tiktoken is not installed; run `python3 -m pip install tiktoken` "
            "(the first use downloads the official vocabulary files)"
        ) from exc
    counters = {}
    for name in names:
        encoding = tiktoken.get_encoding(name)
        counters[name] = lambda text, enc=encoding: len(enc.encode_ordinary(text))
    return counters


@dataclass(frozen=True)
class SourceStats:
    tokens: Mapping[str, int]
    chars: int
    lines: int
    # Ahsare only: tokens with the formatter's number rule turned off (see `spaced_numbers`).
    tokens_spaced: Optional[Mapping[str, int]] = None


def spaced_numbers(source: str) -> str:
    """Undoes `ahsare fmt`'s one tokenizer-motivated rule: puts back the space after a comma
    that precedes a number (`[5,2,-9]` -> `[5, 2, -9]`) in code and string interpolations, not
    in string text or comments. Used for the ablation row of the report."""
    out = []
    i, n = 0, len(source)
    mode = "code"  # code | dq (double-quoted text) | sq (single-quoted raw) | comment
    depth = 0  # brace depth of an interpolation inside a double-quoted string
    while i < n:
        c = source[i]
        if mode == "comment":
            if c == "\n":
                mode = "code" if depth == 0 else "dq"
            out.append(c)
        elif mode == "sq":
            if c == "'":
                mode = "code"
            out.append(c)
        elif mode == "dq" and depth == 0:
            if c == "\\" and i + 1 < n:
                out.append(source[i : i + 2])
                i += 2
                continue
            if c == '"':
                mode = "code"
            elif c == "{":
                depth = 1
            out.append(c)
        else:
            # code, or code inside an interpolation
            if mode == "dq":
                if c == "{":
                    depth += 1
                elif c == "}":
                    depth -= 1
            elif c == '"':
                mode = "dq"
            elif c == "'":
                mode = "sq"
            elif c == "#":
                mode = "comment"
            out.append(c)
            if c == ",":
                rest = source[i + 1 : i + 3]
                if rest[:1].isdigit() or (rest[:1] == "-" and rest[1:2].isdigit()):
                    out.append(" ")
        i += 1
    return "".join(out)


def measure(tasks: Sequence[Task], counters: Mapping[str, Callable[[str], int]]):
    stats: Dict[str, Dict[str, SourceStats]] = {}
    for task in tasks:
        per_lang = {}
        for lang_key, source in task.sources.items():
            text = source.read_text(encoding="utf-8")
            spaced = None
            if lang_key == "ahsare":
                alt = spaced_numbers(text)
                spaced = {name: count(alt) for name, count in counters.items()}
            per_lang[lang_key] = SourceStats(
                tokens={name: count(text) for name, count in counters.items()},
                chars=len(text),
                lines=sum(1 for line in text.splitlines() if line.strip()),
                tokens_spaced=spaced,
            )
        stats[task.name] = per_lang
    return stats


def geometric_mean(values: Sequence[float]) -> float:
    if not values:
        raise ValueError("geometric mean of an empty sequence")
    if any(v <= 0 for v in values):
        raise ValueError("geometric mean needs positive values")
    return math.exp(sum(math.log(v) for v in values) / len(values))


def summarize(tasks: Sequence[Task], stats, languages: Sequence[Language], encodings: Sequence[str]):
    keys = [lang.key for lang in languages]
    coverage = {k: sum(1 for t in tasks if k in t.sources) for k in keys}
    common = [t.name for t in tasks if all(k in t.sources for k in keys)]
    totals = {
        k: {
            "tokens": {e: sum(stats[n][k].tokens[e] for n in common) for e in encodings},
            "chars": sum(stats[n][k].chars for n in common),
            "lines": sum(stats[n][k].lines for n in common),
        }
        for k in keys
    }
    pairwise = {}
    if "ahsare" in keys:
        for other in keys:
            if other == "ahsare":
                continue
            shared = [t.name for t in tasks if "ahsare" in t.sources and other in t.sources]
            entry = {"tasks": len(shared), "ahsare": {}, "other": {}, "geomean_ratio": {}, "shorter": {}}
            for e in encodings:
                a = [stats[n]["ahsare"].tokens[e] for n in shared]
                o = [stats[n][other].tokens[e] for n in shared]
                entry["ahsare"][e] = sum(a)
                entry["other"][e] = sum(o)
                entry["geomean_ratio"][e] = geometric_mean([x / y for x, y in zip(a, o)]) if shared else None
                entry["shorter"][e] = sum(1 for x, y in zip(a, o) if x < y)
            pairwise[other] = entry
    ablation = None
    if "ahsare" in keys and BASELINE in keys:
        shared = [t.name for t in tasks if "ahsare" in t.sources and BASELINE in t.sources]
        if shared and all(stats[n]["ahsare"].tokens_spaced for n in shared):
            ablation = {
                "tasks": len(shared),
                "formatted": {e: sum(stats[n]["ahsare"].tokens[e] for n in shared) for e in encodings},
                "spaced": {e: sum(stats[n]["ahsare"].tokens_spaced[e] for n in shared) for e in encodings},
                "baseline": {e: sum(stats[n][BASELINE].tokens[e] for n in shared) for e in encodings},
            }
    return {
        "coverage": coverage,
        "common": common,
        "totals": totals,
        "pairwise": pairwise,
        "ablation": ablation,
    }


def _ratio(value: int, base: int) -> str:
    return f"{value / base:.2f}x" if base else "n/a"


def render_report(tasks, stats, summary, languages: Sequence[Language], encodings: Sequence[str]) -> str:
    primary = encodings[0]
    total_tasks = len(tasks)
    out = [
        "# Token benchmark results",
        "",
        "<!-- Generated by `python3 scripts/token_bench.py`; do not edit by hand. -->",
        "",
        f"{total_tasks} small, deterministic tasks, each solved idiomatically in every language "
        "that can express it with its standard library. Every solution is executed and its output "
        "must match `expected.txt` exactly; every solution is formatted by its language's standard "
        "formatter and carries no comments. Token counts come from the real BPE tokenizers "
        f"{', '.join(f'`{e}`' for e in encodings)} (tiktoken). Method and caveats: "
        "[README.md](README.md).",
        "",
        "## Coverage",
        "",
        "| Language | Tasks solved |",
        "| :--- | ---: |",
    ]
    for lang in languages:
        out.append(f"| {lang.display} | {summary['coverage'][lang.key]} / {total_tasks} |")

    common = summary["common"]
    base = summary["totals"].get(BASELINE)
    out += [
        "",
        f"## Totals over the {len(common)} tasks every language solves",
        "",
        "| Language | "
        + " | ".join(f"`{e}` tokens | vs Python" for e in encodings)
        + " | Characters | Non-blank lines |",
        "| :--- | " + " | ".join("---: | ---:" for _ in encodings) + " | ---: | ---: |",
    ]
    for lang in languages:
        t = summary["totals"][lang.key]
        cells = []
        for e in encodings:
            cells.append(str(t["tokens"][e]))
            cells.append(_ratio(t["tokens"][e], base["tokens"][e]) if base else "n/a")
        out.append(f"| {lang.display} | " + " | ".join(cells) + f" | {t['chars']} | {t['lines']} |")

    if summary["pairwise"]:
        out += [
            "",
            f"## Ahsare against each language, on the tasks both can express (`{primary}`)",
            "",
            "A ratio below 1.00 means Ahsare needs fewer tokens. The geometric mean weights every "
            "task equally, so one long program does not dominate.",
            "",
            "| Against | Tasks | Ahsare tokens | Their tokens | Total ratio | Geometric-mean ratio | Ahsare shorter in |",
            "| :--- | ---: | ---: | ---: | ---: | ---: | ---: |",
        ]
        for lang in languages:
            if lang.key not in summary["pairwise"]:
                continue
            p = summary["pairwise"][lang.key]
            gm = p["geomean_ratio"][primary]
            out.append(
                f"| {lang.display} | {p['tasks']} | {p['ahsare'][primary]} | {p['other'][primary]} | "
                f"{_ratio(p['ahsare'][primary], p['other'][primary])} | "
                f"{'n/a' if gm is None else f'{gm:.2f}x'} | {p['shorter'][primary]} of {p['tasks']} |"
            )

    ab = summary.get("ablation")
    if ab:
        out += [
            "",
            f"## Ablation: the formatter's number rule (`{primary}`)",
            "",
            "`ahsare fmt` writes `[5,2,9]`, not `[5, 2, 9]`, because neither tokenizer has a token "
            "joining a space with a digit. This is the one formatting rule chosen for tokens, so "
            "it is measured on its own: the second row restores the space after every comma that "
            "precedes a number (code and interpolations only).",
            "",
            "| Ahsare sources | Tasks | Ahsare tokens | Python tokens | Ratio |",
            "| :--- | ---: | ---: | ---: | ---: |",
            f"| as formatted | {ab['tasks']} | {ab['formatted'][primary]} | {ab['baseline'][primary]} | "
            f"{_ratio(ab['formatted'][primary], ab['baseline'][primary])} |",
            f"| number rule off | {ab['tasks']} | {ab['spaced'][primary]} | {ab['baseline'][primary]} | "
            f"{_ratio(ab['spaced'][primary], ab['baseline'][primary])} |",
        ]

    out += [
        "",
        f"## Tokens per task (`{primary}`)",
        "",
        "`-` marks a task the language cannot express (see below); the smallest count in a row is bold.",
        "",
        "| Task | " + " | ".join(lang.display for lang in languages) + " |",
        "| :--- | " + " | ".join("---:" for _ in languages) + " |",
    ]
    for task in tasks:
        counts = {k: s.tokens[primary] for k, s in stats[task.name].items()}
        best = min(counts.values())
        cells = []
        for lang in languages:
            if lang.key in counts:
                value = counts[lang.key]
                cells.append(f"**{value}**" if value == best else str(value))
            else:
                cells.append("-")
        out.append(f"| {task.name} | " + " | ".join(cells) + " |")

    gaps = [(task, lang) for task in tasks for lang in languages if lang.key in task.missing]
    out += ["", "## Not expressible", ""]
    if gaps:
        for task, lang in gaps:
            out.append(f"- **{task.name}** - {lang.display}: {task.missing[lang.key]}")
    else:
        out.append("Every language solves every task.")
    out.append("")
    return "\n".join(out)


def default_formatters() -> Dict[str, List[str]]:
    return {
        "python": [os.environ.get("BLACK", "black"), "--quiet", "-c"],
        "javascript": [os.environ.get("PRETTIER", "prettier"), "--stdin-filepath"],
        "rust": [os.environ.get("RUSTFMT", "rustfmt"), "--edition", "2021", "--emit", "stdout", "-q"],
        "c": [os.environ.get("CLANG_FORMAT", "clang-format"), f"--style=file:{BENCH_DIR / '.clang-format'}"],
    }


def formatted_text(lang_key: str, source: Path, formatters: Mapping[str, Sequence[str]]) -> str:
    """Runs one standard formatter and returns the formatted source text."""
    cmd = list(formatters[lang_key])
    text = source.read_text(encoding="utf-8")
    if lang_key == "python":
        return _run(cmd + [text], BENCH_DIR, f"{source} (black)")
    if lang_key == "javascript":
        proc = subprocess.run(
            cmd + [source.name], input=text, capture_output=True, text=True, cwd=BENCH_DIR, timeout=RUN_TIMEOUT_S
        )
        if proc.returncode != 0:
            raise BenchError(f"{source} (prettier): {proc.stderr.strip()}")
        return proc.stdout
    if lang_key == "rust":
        proc = subprocess.run(cmd, input=text, capture_output=True, text=True, cwd=BENCH_DIR, timeout=RUN_TIMEOUT_S)
        if proc.returncode != 0:
            raise BenchError(f"{source} (rustfmt): {proc.stderr.strip()}")
        return proc.stdout
    if lang_key == "c":
        return _run(cmd + [str(source)], BENCH_DIR, f"{source} (clang-format)")
    raise BenchError(f"no formatter for {lang_key}")


def check_format(tasks: Sequence[Task], tools: Toolchain, write: bool) -> List[str]:
    formatters = default_formatters()
    for lang_key, cmd in formatters.items():
        if shutil.which(cmd[0]) is None:
            raise BenchError(f"formatter for {lang_key} not found: {cmd[0]}")
    problems = []
    for task in tasks:
        for lang_key, source in task.sources.items():
            original = source.read_text(encoding="utf-8")
            if lang_key == "ahsare":
                formatted = _run([tools.ahsare, "fmt", str(source)], BENCH_DIR, f"{source} (ahsare fmt)")
            else:
                formatted = formatted_text(lang_key, source, formatters)
            if formatted != original:
                if write:
                    source.write_text(formatted, encoding="utf-8")
                problems.append(f"{task.name}/{source.name}")
    return problems


def main(argv: Optional[Sequence[str]] = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--tasks", type=Path, default=TASKS_DIR, help="task directory")
    parser.add_argument("--output", type=Path, default=RESULTS_PATH, help="markdown report path")
    parser.add_argument("--json", type=Path, help="also write the raw numbers as JSON")
    parser.add_argument("--check", action="store_true", help="fail if the report on disk is out of date")
    parser.add_argument("--check-format", action="store_true", help="fail if a solution is not formatted")
    parser.add_argument("--write-format", action="store_true", help="format every solution in place")
    parser.add_argument(
        "--ahsare",
        default=os.environ.get("AHSARE_BIN", str(REPO_ROOT / "target" / "release" / "ahsare")),
        help="ahsare binary (default: target/release/ahsare or $AHSARE_BIN)",
    )
    args = parser.parse_args(argv)

    try:
        if not Path(args.ahsare).is_file():
            raise BenchError(f"ahsare binary not found at {args.ahsare}; run `cargo build --release -p ahsare-cli`")
        tools = Toolchain(ahsare=str(Path(args.ahsare).resolve()))
        tasks = discover_tasks(args.tasks)

        if args.check_format or args.write_format:
            problems = check_format(tasks, tools, write=args.write_format)
            if problems and not args.write_format:
                raise BenchError("not formatted by the standard formatter:\n  " + "\n  ".join(problems))
            if args.write_format:
                print(f"formatted {len(problems)} file(s)")

        verify_outputs(tasks, tools)
        counters = load_tokenizers()
        stats = measure(tasks, counters)
        summary = summarize(tasks, stats, LANGUAGES, ENCODINGS)
        report = render_report(tasks, stats, summary, LANGUAGES, ENCODINGS)

        if args.json:
            raw = {
                "encodings": list(ENCODINGS),
                "tasks": {
                    t.name: {
                        "spec": t.spec,
                        "missing": t.missing,
                        "solutions": {
                            k: {"tokens": dict(s.tokens), "chars": s.chars, "lines": s.lines}
                            for k, s in stats[t.name].items()
                        },
                    }
                    for t in tasks
                },
                "summary": summary,
            }
            args.json.write_text(json.dumps(raw, indent=2, sort_keys=True) + "\n", encoding="utf-8")

        if args.check:
            current = args.output.read_text(encoding="utf-8") if args.output.is_file() else ""
            if current != report:
                diff = "".join(
                    difflib.unified_diff(
                        current.splitlines(keepends=True),
                        report.splitlines(keepends=True),
                        f"{args.output.name} (on disk)",
                        f"{args.output.name} (regenerated)",
                    )
                )
                raise BenchError(
                    f"{args.output} is out of date; run `python3 scripts/token_bench.py`\n{diff}"
                )
            print(f"{args.output} is up to date ({len(tasks)} tasks, all outputs verified)")
        else:
            args.output.write_text(report, encoding="utf-8")
            print(f"wrote {args.output} ({len(tasks)} tasks, all outputs verified)")
    except BenchError as exc:
        print(f"token benchmark: {exc}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
