# The jobs of docs/DESIGN_V100.md

`jobs.py` makes six jobs and checks their answers. `run.py` gives them to Claude Code (`claude -p`, model `sonnet`), each run in a new folder.

```bash
mkdir -p bin && cp "$(command -v ahsare)" bin/
python3 run.py 4 out.json                      # python, lookpy, look, pyonce: 96 runs, about 9 dollars
python3 run.py 4 out.json python,look          # two of them
```

`python` is the comparison, `lookpy` begins with `ahsare look` and runs its script with `python3`, `look` runs it with `ahsare`, `pyonce` has the advice without the command.
