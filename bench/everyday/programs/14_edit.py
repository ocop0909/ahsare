import re
p = "data/conf.ini"
s = open(p).read()
new = re.sub(r"(?m)^port\s*=\s*\d+", "port = 9090", s)
assert new != s
print(new)
