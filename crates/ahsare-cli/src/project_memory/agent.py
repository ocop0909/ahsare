"""Agent-side memory and tokenizer adapter. This optional client calls the checked CLI."""
import json
import subprocess
import sys

binary, state, *args = sys.argv[1:]
if args == ["dna"]:
    sys.exit(subprocess.call([binary, "memory", "dna"]))
sys.exit("E_ARGS agent dna")
