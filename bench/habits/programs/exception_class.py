class ParseError(Exception):
    pass

def parse(s):
    if not s.isdigit():
        raise ParseError("not a number: " + s)
    return int(s)

try:
    parse("4x")
except ParseError as e:
    print("error:", e)
