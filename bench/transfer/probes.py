"""Only the offline grader imports upstream Python modules."""

import sys
from pathlib import Path


def probe(task, extra):
    if task == 879:
        from boltons.iterutils import split_iter

        if not extra:
            assert list(split_iter([[1], None, [2]], sep=[None])) == [[[1]], [[2]]]
        else:
            assert list(split_iter([{}, 0, [], 1, {}], sep=iter([0, 1]))) == [
                [{}],
                [[]],
                [{}],
            ]
            assert list(split_iter([[1], None, [2], None], sep=[None], maxsplit=1)) == [
                [[1]],
                [[2], None],
            ]
            assert list(split_iter([1, 0, 2, 0, 3], sep=[0])) == [[1], [2], [3]]
    elif task == 880:
        from boltons.cacheutils import LRU

        if not extra:
            c = LRU(on_miss=lambda k: "default")
            assert (c["missing"], c.miss_count, c.soft_miss_count) == ("default", 1, 1)
        else:
            c = LRU(on_miss=lambda k: 0)
            assert c["a"] == c["a"] == c["b"] == 0 and (
                c.miss_count,
                c.hit_count,
                c.soft_miss_count,
            ) == (2, 1, 2)

            def fail(key):
                raise ValueError(key)

            c = LRU(on_miss=fail)
            try:
                c["bad"]
            except ValueError:
                pass
            else:
                raise AssertionError
            assert (c.soft_miss_count, c.miss_count) == (0, 1)
            c = LRU()
            assert c.get("key") is None and c.soft_miss_count == 1
    elif task == 215:
        import dpath

        if not extra:
            assert (
                dpath.get(
                    {"apple": {"key": 1}, "pple": {"key": 2}},
                    "appleabkey",
                    separator="ab",
                )
                == 1
            )
            d = {}
            dpath.new(d, "appleabkey", 1, separator="ab")
            assert d == {"apple": {"key": 1}}
        else:
            for path, sep, name in [
                (":::name::key", "::", ":name"),
                ("abyabkey", "ab", "y"),
                ("xAxykey", "xy", "xA"),
                ("/one/key", "/", "one"),
            ]:
                assert dpath.get({name: {"key": 42}}, path, separator=sep) == 42
    elif task == 224:
        import dpath

        if not extra:
            d = {"a": [10, 20, 30]}
            dpath.new(d, "a/-1", 99)
            assert d == {"a": [10, 20, 99]}
            d = {"a": [[1, 2], [3, 4]]}
            dpath.new(d, "a/-1/-2", 99)
            assert d == {"a": [[1, 2], [99, 4]]}
        else:
            d = {"a": {"-1": "x"}}
            dpath.new(d, "a/-1", 55)
            assert d == {"a": {"-1": 55}}
            d = {"a": [10, 20, 30]}
            dpath.new(d, "a/-3", 11)
            dpath.new(d, "a/1", 22)
            assert d == {"a": [11, 22, 30]}
    elif task == 380:
        from jmespath.lexer import Lexer

        # The existing lexer leaves the cursor on the last character at EOF.
        samples = (
            [('foo."q"', 4, 6, "q")]
            if not extra
            else [
                ('"hello"', 0, 6, "hello"),
                ('x."abc".z', 2, 7, "abc"),
                ('long_name."猫"', 10, 12, "猫"),
                ('a."x\\"y".b', 2, 8, 'x"y'),
            ]
        )
        for expression, start, end, value in samples:
            (item,) = [
                t
                for t in Lexer().tokenize(expression)
                if t["type"] == "quoted_identifier"
            ]
            assert (item["start"], item["end"], item["value"]) == (start, end, value), (
                item
            )
    elif task == 241:
        import ftfy

        if not extra:
            for text, key, target in [
                ("voil\xc3  le travail", "restore_byte_a0", "voilà  le travail"),
                ("Ã�tude", "replace_lossy_sequences", "Ã�tude"),
                ("☃ cafÃ©", "decode_inconsistent_utf8", "☃ cafÃ©"),
                ("\x94я", "fix_c1_controls", "\x94я"),
            ]:
                assert ftfy.fix_text(text, **{key: False}) == target
        else:
            for text in ["☃ cafÃ©!", "\x94я and text", "Ã�tude?", "abc"]:
                for key in [
                    "decode_inconsistent_utf8",
                    "replace_lossy_sequences",
                    "fix_c1_controls",
                ]:
                    opts = {key: False}
                    assert ftfy.fix_text(text, **opts) == ftfy.fix_text(
                        text, ftfy.TextFixerConfig(**opts)
                    )
            assert ftfy.fix_text("cafÃ©") == "café"
    else:
        raise ValueError(task)


if __name__ == "__main__":
    task = int(sys.argv[1])
    probe(task, sys.argv[2] == "extra")
    name = {
        879: "boltons",
        880: "boltons",
        215: "dpath",
        224: "dpath",
        380: "jmespath",
        241: "ftfy",
    }[task]
    assert Path(sys.modules[name].__file__).resolve().is_relative_to(Path("/tmp/src"))
