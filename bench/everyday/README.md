# Everyday scripts

55 small Python scripts of the kind a coding agent writes at work: walk a folder, read JSON and CSV, run another program, parse options, work out dates ([docs/DESIGN_V64.md](../../docs/DESIGN_V64.md)). `edge_*.py` go to the edges of the modules.

```bash
python3 bench/everyday/run.py target/release/ahsare
```

Each script runs with `python3` and with `ahsare run` in a fresh folder that holds a copy of `data/`. It counts as the same only when the output, the exit status and the files left behind are equal byte for byte. Needs a Unix shell for the scripts that start other programs.
