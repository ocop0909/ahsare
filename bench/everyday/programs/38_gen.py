def read_blocks(lines):
    block = []
    for line in lines:
        if line.strip():
            block.append(line.strip())
        elif block:
            yield block
            block = []
    if block:
        yield block
for i, b in enumerate(read_blocks("a\nb\n\nc\n\n\nd\n".split("\n"))):
    print(i, b)
total = sum(len(b) for b in read_blocks(["x", "", "y"]))
print(total)
first = next(read_blocks(["q"]))
print(first)
