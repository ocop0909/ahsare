text = """# Title

Some *text*.

## Part one
- a
- b
## Part two
"""
toc = []
for line in text.splitlines():
    if line.startswith("#"):
        level = len(line) - len(line.lstrip("#"))
        title = line.lstrip("# ").strip()
        slug = title.lower().replace(" ", "-")
        toc.append("  " * (level - 1) + f"- [{title}](#{slug})")
print("\n".join(toc))
