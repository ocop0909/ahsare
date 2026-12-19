#!/usr/bin/env python3
"""One direct tool call from a shell (the "direct tool calls" arm): `desk <tool> '<json arguments>'`
prints what the tool returns, as an MCP client would show it to the model."""
import json, os, subprocess, sys

here = os.path.dirname(os.path.abspath(__file__))
if len(sys.argv) < 2:
    sys.exit("usage: desk <tool> '<json arguments>'")
try:
    args = json.loads(sys.argv[2]) if len(sys.argv) > 2 else {}
except ValueError as e:
    sys.exit(f"the arguments are not JSON: {e}")
p = subprocess.Popen([sys.executable, os.path.join(here, "server.py")], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
def rpc(i, method, params):
    p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": i, "method": method, "params": params}) + "\n"); p.stdin.flush()
    return json.loads(p.stdout.readline())
rpc(1, "initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "desk", "version": "1"}})
r = rpc(2, "tools/call", {"name": sys.argv[1], "arguments": args})["result"]
p.kill()
print("\n".join(b.get("text", "") for b in r.get("content", [])))
sys.exit(1 if r.get("isError") else 0)
