"""Model-independent JSON Schema and bounded retry for guarded Python proposals."""

import json


class Invalid(ValueError):
    """Short machine-facing retry reason."""


def unique(pairs):
    if len(dict(pairs)) != len(pairs):
        raise Invalid("duplicate key")
    return dict(pairs)


FIRST = """Fix the Python bug. N|code means original line N. Return edits with line and replacement. Replace only the necessary complete lines. Omit leading indentation, it is restored automatically. To insert, include the original line too. No explanations or hardcoded examples."""
SECOND = """Correct this Python bug using one different small text substitution in a single original line. Return line, find and new. Copy find exactly from that line, excluding indentation. Do not copy the line number or add commentary."""


def request(guard, context, reason=None):
    numbers = sorted(i for i in guard.visible if guard.eligible(i))
    if not numbers:
        raise Invalid("empty context")
    address = {"type": "integer", "enum": numbers}
    string = {"type": "string"}

    def obj(props):
        return {
            "type": "object",
            "properties": props,
            "required": list(props),
            "additionalProperties": False,
        }

    if not reason:
        schema = obj(
            {
                "edits": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": 5,
                    "items": obj({"line": address, "replacement": string}),
                }
            }
        )
        system = FIRST
    else:
        schema = obj({"line": address, "find": string, "new": string})
        system = SECOND + " Previous edit failed: " + reason[:64] + "."
    return [
        {"role": "system", "content": system},
        {"role": "user", "content": context},
    ], schema


def reply(guard, content, retry):
    if not retry:
        return guard.apply(content)
    try:
        patch = json.loads(content, object_pairs_hook=unique)
    except (ValueError, RecursionError) as err:
        raise Invalid("json") from err
    if not isinstance(patch, dict) or set(patch) != {"line", "find", "new"}:
        raise Invalid("shape")
    n, old, new = patch["line"], patch["find"], patch["new"]
    if not guard.eligible(n):
        raise Invalid("unknown line")
    if (
        not all(type(v) is str and "\n" not in v and "\r" not in v for v in (old, new))
        or not old.strip()
    ):
        raise Invalid("fragment")
    source = guard.lines[n - 1].lstrip()
    if old not in source or source.find(old) != source.rfind(old):
        raise Invalid("nonunique fragment")
    return guard.apply(
        json.dumps({"edits": [{"line": n, "replacement": source.replace(old, new, 1)}]})
    )
