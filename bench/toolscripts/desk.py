"""The benchmark's tools as Python functions (the "Python code mode" arm): `import desk`, then
`desk.list_orders(customer_id="C0001")`. One server process per Python process. An argument
named like a Python keyword takes a trailing underscore (`from_`)."""
import atexit, json, os, subprocess, sys

_HERE = os.path.dirname(os.path.abspath(__file__))
_proc = subprocess.Popen([sys.executable, os.path.join(_HERE, "server.py")], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
atexit.register(_proc.kill)
_n = 0


def _rpc(method, params):
    global _n
    _n += 1
    _proc.stdin.write(json.dumps({"jsonrpc": "2.0", "id": _n, "method": method, "params": params}) + "\n")
    _proc.stdin.flush()
    msg = json.loads(_proc.stdout.readline())
    if "error" in msg:
        raise RuntimeError(msg["error"]["message"])
    return msg["result"]


_rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "desk.py", "version": "1"}})
TOOLS = _rpc("tools/list", {})["tools"]


class ToolError(Exception):
    pass


def call(name, **args):
    args = {(k[:-1] if k.endswith("_") else k): v for k, v in args.items() if v is not None}
    r = _rpc("tools/call", {"name": name, "arguments": args})
    text = "\n".join(b.get("text", "") for b in r.get("content", []))
    if r.get("isError"):
        raise ToolError(text)
    try:
        return json.loads(text)
    except ValueError:
        return text


def stubs():
    """The tools as Python signatures, one per line."""
    types = {"string": "str", "integer": "int", "number": "float", "boolean": "bool", "array": "list", "object": "dict"}
    out = []
    for t in TOOLS:
        props, req = t["inputSchema"].get("properties", {}), t["inputSchema"].get("required", [])
        def one(k):
            s = props[k]
            ty = "|".join(json.dumps(v) for v in s["enum"]) if "enum" in s else types.get(s.get("type"), "object")
            name = k + "_" if k in ("from", "to_", "class", "import", "in", "is") else k
            return f"{name}: {ty}" + ("" if k in req else " = None")
        params = [one(k) for k in req] + [one(k) for k in sorted(props) if k not in req]
        mark = "" if t.get("annotations", {}).get("readOnlyHint") else "CHANGES. "
        out.append(f"desk.{t['name']}({', '.join(params)})  # {mark}{t['description'].split('. ')[0].rstrip('.')}.")
    return "\n".join(out)


def _make(name):
    def f(*pos, **kw):
        req = next(t for t in TOOLS if t["name"] == name)["inputSchema"].get("required", [])
        kw.update(dict(zip(req, pos)))
        return call(name, **kw)
    f.__name__ = name
    return f


for _t in TOOLS:
    globals()[_t["name"]] = _make(_t["name"])

if __name__ == "__main__":
    print(stubs())
