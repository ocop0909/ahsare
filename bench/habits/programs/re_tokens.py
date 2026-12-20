import re
line = "x = 12 + y2*(3.5 - z)"
tokens = re.findall(r"\d+\.\d+|\d+|[A-Za-z_]\w*|\S", line)
print(tokens)
print(re.sub(r"\s+", "", line))
m = re.match(r"(\w+)\s*=", line)
print(m.group(1))
