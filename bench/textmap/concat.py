out = ""
for i in range(400000):
    out += f"{i % 10}"
    if i % 1000 == 999:
        out += "\n"
lines = out.split("\n")
print(len(out), len(lines), len(lines[3]), out[123456:123466])
