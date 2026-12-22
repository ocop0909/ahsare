import argparse
ap = argparse.ArgumentParser(description="x")
ap.add_argument("path")
ap.add_argument("--limit", type=int, default=10)
ap.add_argument("-v", "--verbose", action="store_true")
args = ap.parse_args(["data", "--limit", "3", "-v"])
print(args.path, args.limit, args.verbose)
