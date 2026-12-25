"""GitHub-only execution check of the fixed reference edits, never model output."""

import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

from maintenance import LANGS, RULES, module, tasks


def program(lang):
    versions = [{}] + [{name: value} for _, arm, _, name, value in tasks() if arm == "Rust"]
    functions = []
    checks = []
    expected = []
    for i, changes in enumerate(versions):
        source = module(lang, changes)
        for name, (old, _) in RULES.items():
            label = f"{name}_{i}"
            source = source.replace(name + "(", label + "(")
            limit = changes.get(name, old)
            for x in sorted({old - 1, old, old + 1, limit - 1, limit, limit + 1}):
                checks.append(f"{label}({x})")
                expected.append(str(x <= limit).lower())
        functions.append(source)
    library = "\n".join(functions)
    if lang == "Go":
        text = (
            'package main\nimport "fmt"\n'
            + library
            + "\nfunc main(){\n"
            + "".join(f"fmt.Println({x})\n" for x in checks)
            + "}\n"
        )
    elif lang == "Rust":
        text = (
            "mod limits {\n"
            + library
            + "}\nfn main(){\n"
            + "".join('println!("{}", limits::' + x + ");\n" for x in checks)
            + "}\n"
        )
    elif lang == "TypeScript":
        text = library + "".join(f"console.log({x});\n" for x in checks)
    elif lang == "Ahsare":
        text = library + "fn main():\n" + "".join(f"    print({x})\n" for x in checks)
    else:
        text = library + "".join(f"print({x})\n" for x in checks)
    return text, expected


def main(binary):
    if os.environ.get("GITHUB_ACTIONS") != "true":
        raise SystemExit("use GitHub Actions for builds")
    with tempfile.TemporaryDirectory() as work:
        root = Path(work)

        def run(*cmd):
            return subprocess.check_output(
                cmd,
                cwd=root,
                encoding="utf-8",
                timeout=120,
                env=dict(os.environ, AHSARE_UNDO="0", GOTOOLCHAIN="local", GOPROXY="off"),
            )

        for lang in LANGS:
            source, expected = program(lang)
            suffix = {
                "Go": "go",
                "Rust": "rs",
                "TypeScript": "ts",
                "Ahsare": "ahs",
                "Python": "py",
            }[lang]
            name = "check." + suffix
            (root / name).write_text(source, encoding="utf-8")
            if lang == "Go":
                result = run("go", "run", name)
            elif lang == "Rust":
                run("rustc", name, "-o", "verify")
                result = run("./verify")
            elif lang == "TypeScript":
                if shutil.which("tsc"):
                    run("tsc", "--target", "es2020", "--skipLibCheck", name)
                    result = run("node", "check.js")
                else:
                    result = run("node", "--experimental-strip-types", name)
            elif lang == "Ahsare":
                result = run(binary, "run", "--interp", "--no-return-value", name)
            else:
                result = run(sys.executable, name)
            observed = result.lower().split()
            assert observed == expected, (lang, len(observed), len(expected), observed[:10])
            print(lang, len(expected), "limits verified")


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve())
