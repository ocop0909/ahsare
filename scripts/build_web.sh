#!/usr/bin/env bash
# Builds Ahsare for the browser into target/web/:
#   ahsare_web.wasm  the interpreter and checker as WebAssembly (no imports, runs offline)
#   ahsare.js        the loader (browsers and Node)
#   index.html       the playground page, loading the two files above
#   ahsare.html      the same page as one self-contained file (module and loader inlined)
# Needs the wasm32-unknown-unknown target: rustup target add wasm32-unknown-unknown
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
out="$root/target/web"
# The interpreter nests deeply (call depth 200, expression depth 1000 in this build): 32 MiB of stack, where
# WebAssembly's default is 1 MiB.
RUSTFLAGS="${RUSTFLAGS:-} -C link-arg=-zstack-size=33554432" \
  cargo build --release -p ahsare-web --target wasm32-unknown-unknown \
  --manifest-path "$root/Cargo.toml"
mkdir -p "$out"
cp "$root/target/wasm32-unknown-unknown/release/ahsare_web.wasm" "$out/"
cp "$root/web/ahsare.js" "$root/web/index.html" "$out/"
python3 - "$root/web" "$out" <<'PY'
import base64, pathlib, sys
web, out = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
page = (web / "index.html").read_text(encoding="utf-8")
loader = (web / "ahsare.js").read_text(encoding="utf-8").replace("export async function", "async function")
wasm = base64.b64encode((out / "ahsare_web.wasm").read_bytes()).decode()
for old, new in [
    ('const EMBEDDED_WASM = null;', f'const EMBEDDED_WASM = "{wasm}";'),
    ('import { loadAhsare } from "./ahsare.js";', loader),
]:
    if page.count(old) != 1:
        sys.exit(f"build_web: `{old}` must occur once in web/index.html")
    page = page.replace(old, new)
(out / "ahsare.html").write_text(page, encoding="utf-8")
PY
ls -l "$out"
