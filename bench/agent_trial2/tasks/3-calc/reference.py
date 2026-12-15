import re, sys
sys.setrecursionlimit(10000)
TOKEN = re.compile(r"\s*(\d+|[A-Za-z][A-Za-z0-9_]*|[-+*()=])")
class Undefined(Exception):
    pass
def tokenize(text):
    out, pos = [], 0
    text = text.rstrip()
    while pos < len(text):
        m = TOKEN.match(text, pos)
        out.append(m.group(1))
        pos = m.end()
    return out
def parse(tokens, env):
    pos = 0
    def expr():
        nonlocal pos
        v = term()
        while pos < len(tokens) and tokens[pos] in "+-":
            op = tokens[pos]; pos += 1
            r = term()
            v = v + r if op == "+" else v - r
        return v
    def term():
        nonlocal pos
        v = unary()
        while pos < len(tokens) and tokens[pos] == "*":
            pos += 1
            v = v * unary()
        return v
    def unary():
        nonlocal pos
        if tokens[pos] == "-":
            pos += 1
            return -unary()
        t = tokens[pos]; pos += 1
        if t == "(":
            v = expr()
            pos += 1
            return v
        if t[0].isdigit():
            return int(t)
        if t not in env:
            raise Undefined(t)
        return env[t]
    return expr()
env = {}
for line in open("program.txt").read().split("\n"):
    tokens = tokenize(line)
    if not tokens:
        continue
    try:
        if tokens[0] == "print":
            print(parse(tokens[1:], env))
        else:
            env[tokens[0]] = parse(tokens[2:], env)
    except Undefined as e:
        print(f"error: undefined {e}")
