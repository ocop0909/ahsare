"""Smallest unique left context for an already-approved source span."""


def anchor(lines, start, end):
    """Match using stripped text. Never send an ambiguous left context."""
    if not 0 <= start < end <= len(lines):
        raise ValueError("Invalid source range")
    keys = [line.strip() for line in lines]
    targets = [
        i
        for i in range(len(keys) - end + start + 1)
        if keys[i : i + end - start] == keys[start:end]
    ]
    offset = 0
    while len(targets) > 1:
        offset += 1
        if start < offset or offset > 32:
            raise ValueError("No unique left context within 32 lines")
        targets = [
            i
            for i in targets
            if i >= offset and keys[i - offset] == keys[start - offset]
        ]
    prefix = lines[start - offset : start]
    if any(line.strip() == b"..." for line in prefix):
        raise ValueError("Reserved edit placeholder")
    return b"".join(b"= " + line + b"\n" for line in prefix)
