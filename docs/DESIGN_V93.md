# Ahsare 0.4: a guard for an agent

> **Türkçe özet:** `ahsare guard claude` bir kez kurulur; sonra Claude Code'un bu projede çalıştırdığı her komut ve yaptığı her düzenleme `ahsare undo` ile geri alınabilir. Ahsare dilini bilmek gerekmez.
> - Ajan ve komutları değişmez: guard her çağrıdan önce klasörün halini saklar, sonra farkı kaydeder. Hiçbir çağrıyı durdurmaz.
> - `ahsare history` her çağrının neyi değiştirdiğini gösterir, `ahsare undo 12` yalnız onu geri alır.
> - Bir şey silindiyse ajana tek satırlık not gider.
> - **Sınır:** yalnız proje klasörü; arka planda süren komutların sonradan yaptığı kaydedilmez.

First released in 0.4.0-alpha.11.

## Why

docs/DESIGN_V92.md gives any command a way back, if someone thinks of writing `ahsare do` in front of it. An agent does not. Claude Code has a rewind of its own for files it edited; its documentation says: "A file that only Bash commands changed isn't tracked and stays as it is" ([checkpointing](https://code.claude.com/docs/en/checkpointing.md)).

## What there is

```text
$ ahsare guard claude
Guarded: what Claude Code does to this project can be taken back, from its next session on (.claude/settings.local.json).
$ ahsare history
  14    2m ago  Bash: rm -rf src && git clean -fdx  (3 changes)
$ ahsare undo 14
```

- `--user` guards every project; `--off` takes the hooks out and leaves everything else in the file.
- It adds hooks for `Bash`, `PowerShell`, `Edit`, `Write` and `NotebookEdit`. They never block, change or answer for a call: whatever goes wrong in them, the call goes on.
- When a call removed something, the agent is given one line with the number of the run. Otherwise it is told nothing, which costs no tokens.

## How

The hook before a call holds the folder as `ahsare do` does; the hook after it compares. They are two processes, so what is open is on the disk under the name of the session.

- Calls that overlap are one run: their changes cannot be told apart.
- A call that was cancelled has no event after it. The end of the turn, the next prompt or the end of the session settles it.
- `ahsare` called by the agent keeps its own log. When that log tells everything the call did, no second run is written; when it does not, the inner run is part of the larger one. So the agent can call `ahsare undo` itself.

## Checked

- `do_cli.rs` plays the events of a session: calls one after another, overlapping, cancelled, and `ahsare undo` called by the agent itself.
- By hand, 2026-12-23, Claude Code 2.1.357 with Haiku on Linux: the agent ran `rm` on a file git had never seen, was given the note, and `ahsare undo` brought the file back to the byte.

## Limits

- Those of docs/DESIGN_V92.md: only the project's folder, no network, no database elsewhere. In a home folder that is no project nothing is held.
- What a background command does after its call returned belongs to no run.
- Two sessions in one folder at the same time each count the other's changes made during their own calls.
- Each call waits for the folder to be listed twice (about half a second for 40,000 files).
- Tools of MCP servers are not guarded.
