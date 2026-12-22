import os, sys, platform
if len(sys.argv) < 2:
    print(f"usage: {os.path.basename(sys.argv[0])} FILE", file=sys.stderr)
    sys.exit(2)
