"""Post-trial probes in offline containers only. Never used for proposals or routing."""

from pathlib import Path


def evaluate(task):
    if task == "dotenv":
        from click.testing import CliRunner
        from dotenv.cli import cli

        outputs = []
        for variant in ["", "\n", "# comment\n", "OTHER=x\n"]:
            for entry in [
                "",
                "FIELD",
                "FIELD=",
                'FIELD=""',
                "FIELD=0",
                "FIELD=  ",
                "FIELD=' '",
                "FIELD=no",
                "FIELD='a b'",
                "FIELD=çay",
                "FIELD=🙂",
                "FIELD=\\n",
            ]:
                file = Path("/tmp/fixture.env")
                file.write_text(variant + entry + "\n")
                result = CliRunner().invoke(cli, ["--file", str(file), "get", "FIELD"])
                outputs.append([result.exit_code, result.output])
        return outputs
    if task == "markdown":
        from markdown.treeprocessors import isString
        from markdown.util import AtomicString

        return [
            isString(t)
            for t in (AtomicString("x"), AtomicString(""), "x", "", None, 0, False)
        ]
    raise ValueError(task)
