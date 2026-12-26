# Four open Humanize reports

[Türkçe](README_TR.md) · [Protocol](PROTOCOL.md) · [Counts](results/summary.json) · [Separate fixes](reviewed/)

We reproduced four reports open on 26 December 2026 against [Humanize main](https://github.com/python-humanize/humanize/tree/5455ef847853c62582bcb03092e85b042ab45ad8). All four failures were present even though 909 tests passed and two were skipped. This is a hand-picked sample from one Python library on GitHub Linux runners. No production deployment took place.

## Model trial

The compact condition consumed **22.1% fewer model tokens** across these four reports. The full view used 14,468 input and 546 output tokens. Ahsare used 11,238 input and 465 output tokens. This does not establish a lower cost per successful repair or a saving on other projects.

| Report | Full tokens | Tries | Pass | Ahsare tokens | Tries | Pass |
|---|---:|---:|---:|---:|---:|---:|
| [#602](https://github.com/python-humanize/humanize/issues/602) | 2,250 | 2 | 0 | 600 | 1 | 0 |
| [#578](https://github.com/python-humanize/humanize/issues/578) | 4,083 | 2 | 0 | 2,175 | 2 | 0 |
| [#566](https://github.com/python-humanize/humanize/issues/566) | 2,661 | 2 | 0 | 1,551 | 2 | 0 |
| [#524](https://github.com/python-humanize/humanize/issues/524) | 6,020 | 1 | 1 | 7,377 | 2 | 0 |
| **Total** | **15,014** | 7 | 1 | **11,703** | 7 | 0 |

Five of seven compact proposals failed syntax or indentation validation. For reports 566 and 524, the second response repeated the first verbatim.

The model received the title and original problem, including reporter examples and any diagnosis within the selected text. Comments, linked solutions, test code and extra checks stayed outside the prompt. The [manifest](issues.json) fixes the cutoff and hash of each input. A changed input stops the trial.

Both conditions used Qwen2.5-Coder-7B-Instruct Q4_K_M on the functions named in the report. Python identified functions and docstring spans. The full view showed each function verbatim with line numbers. The [Ahsare program](../../examples/ai/issue_context.ahs) matched identifiers and omitted docstrings, blank lines and whole-line comments while retaining original line numbers. Both requested the same JSON edits. The full view wrote proposals to a disposable checkout. Ahsare used `edit --pack` and `edit` from Field Preview 1, which rejected changes in line count. The conditions differ in both context size and edit handling.

After an unsuccessful attempt the model received a generic failure category and could retry once. The first patch passing the report examples was selected. Separate boundary checks and the upstream suite ran only afterwards. Token counts include input and output reported by the model server for all attempts. They exclude infrastructure, development and the separate Codex follow-up.

For [issue 602](https://github.com/python-humanize/humanize/issues/602), the compact prompt yielded `int(float(value))`. It passed the example and all 909 tests. It lost fractional values such as `-12e-1` and failed the independent checks.

On [issue 524](https://github.com/python-humanize/humanize/issues/524) the full view produced a patch that passed the examples, boundary checks and project suite. It replaced one line with a block, [duplicating part of the function](results/524-plain.json). Review before use. The compact view failed syntax or indentation validation twice with identical reply hashes. It used 7,377 tokens on this report versus 6,020 for the full view. A pass denotes observed test outcomes.

The [separate replay](results/replay.jsonl) checked only the two proposals that passed the initial examples, each with a fresh checkout and an additional regression test. The four selected reports do not establish user acceptance.

## Separate Codex fixes

Codex wrote four patches with regression tests separately. The first attempt exposed the line count restriction on insertions. We extended Ahsare to support [bounded insertions, deletions and replacements](../../docs/AGENT_EDITING.md). The revised tool applied the source edits individually and together. The four new tests failed on the original code. With all fixes applied, 913 tests passed and two were skipped. The 16 examples and 36 extra checks also passed. These patches are outside the model score and have not been submitted to Humanize.

- [#602](https://github.com/python-humanize/humanize/issues/602) · [`intcomma`](reviewed/602.patch)
- [#578](https://github.com/python-humanize/humanize/issues/578) · [`metric`](reviewed/578.patch)
- [#566](https://github.com/python-humanize/humanize/issues/566) · [`naturalsize`](reviewed/566.patch)
- [#524](https://github.com/python-humanize/humanize/issues/524) · [`naturaltime` / `precisedelta`](reviewed/524.patch)

## Verification

Run the offline checks from the repository root with Python 3.12. These commands do not call the model again.

```sh
python3 -B bench/live/test_live.py
python3 -B bench/live/report.py > /tmp/ahsare-live.json
diff -u bench/live/results/summary.json /tmp/ahsare-live.json
```

[GitHub Actions](../../.github/workflows/live.yml) · [Control / Başlangıç](https://github.com/ocop0909/ahsare/actions/runs/51960121686) · [Paired / Model](https://github.com/ocop0909/ahsare/actions/runs/51960339400) · [Initial failure / İlk hata](https://github.com/ocop0909/ahsare/actions/runs/51960550443) · [Review / Düzeltmeler](https://github.com/ocop0909/ahsare/actions/runs/51961065674) · [Replay / Tekrar](https://github.com/ocop0909/ahsare/actions/runs/51962125456)
