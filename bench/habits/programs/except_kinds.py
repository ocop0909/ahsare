def parse(s):
    if s == "":
        raise ValueError("empty")
    return int(s)

for s in ["4", "", "zz"]:
    try:
        print(parse(s) * 2)
    except ValueError as e:
        print("bad value:", e)
    except TypeError:
        print("bad type")

try:
    {"a": 1}["b"]
except IndexError:
    print("index")
except KeyError as e:
    print("missing key", e)
