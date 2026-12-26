# A report of names and codes as scripts write them: names put in title case, codes padded
# with zeros, columns padded to a width, 60,000 rows.
rows = []
for i in range(60000):
    first = ("ada", "grace", "alan", "edsger", "barbara")[i % 5]
    last = ("lovelace", "hopper", "turing", "dijkstra", "liskov")[i * 7 % 5]
    rows.append((first + " " + last, i * 37 % 100000))
out = []
for name, code in rows:
    line = name.title().ljust(18) + str(code).zfill(6) + "|" + name.split()[1].capitalize().center(12, ".")
    out.append(line.swapcase() if code % 97 == 0 else line)
print(len(out), out[0], out[-1], sum(len(l) for l in out))
