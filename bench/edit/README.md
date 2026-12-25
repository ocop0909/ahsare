# The jobs of docs/AGENT_EDITING.md

Each file holds six changes to code written by others, with a check for each: `kit.py` (16 modules of Python's own library), `libraries.py` (semver 7.8.6, picomatch 4.0.7, ws 8.23.1, source-map-js 1.2.4) and `mixed.py` (PostCSS 8.5.34 and eleven modules of Python 3.12). `run.py` gives them to Claude Code (`claude -p`, model `sonnet`), each run in a new folder, with its own tools alone and with [Ahsare's skill page](../../skills/ahsare/SKILL.md).

```bash
npm install semver picomatch ws source-map-js postcss
NODE_LIBS=$PWD/node_modules python3 run.py mixed 3 out.json      # 36 runs, about 4 dollars
```
