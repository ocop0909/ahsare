# Project memory across sessions

An agent can leave a baseline for the next process on the same machine. Any client with the same project root and data directory can read it. No model or background service runs.

## Handoff

Run `ahsare memory save` once at a known good point. After someone edits the project, start the next session with `ahsare memory`. For example, changing a threshold in a five-file project gives this response.

```text
diff files=5 symbols=21 unchecked=0
changed=1
modified shop.ahs changed=free review=checkout,order
```

The function `free` changed. Check its callers `checkout` and `order` before accepting the change. Reading the report leaves the baseline intact. Save again only when everyone sharing that baseline is ready to advance it. The baseline tracks the working tree across branch switches. A separate checkout has its own baseline.

## Give a rule a stable address

Put the marker at column zero, directly above the function. Commit the marker with its source. Use 1 to 64 ASCII letters, digits or underscores for a case-sensitive ID. Keep the marker when moving or renaming the function. Give copies new IDs.

```ahsare
# @id F82
fn free(premium: Bool, amount: Int) -> Bool:
    return premium and amount >= 500
```

With this file at `lib/shop.ahs`, a second file `cart.ahs` can use an alias.

```ahsare
import "lib/shop" as freight
fn checkout(n: Int) -> Bool:
    return freight.free(true, n)
```

A third file `orders.ahs` can import a selected name.

```ahsare
import "cart" (checkout)
fn order(n: Int) -> Bool:
    return checkout(n)
```

Each of the following queries works before the first save.

```sh
ahsare memory find free
ahsare memory find @id:F82
ahsare memory impact @id:F82
ahsare context @id:F82 512
ahsare delta @id:F82 'premium&amount>=500' 300
```

The impact query lists `review=cart.ahs:checkout,orders.ahs:order`. The last command previews the change. To write it, append `--apply REV` with the first word of the context or preview response. Use `ahsare undo` to restore the edit if needed. [Threshold semantics](FUNCTION_CONTEXT.md) describe the checks on the edit.

- `@free` looks for a unique current function name. `@id:F82` requires the exact marker on a checked function. The latter works even with several functions named `free`. A duplicate marker gives `E_AMBIGUOUS`. A missing marker gives `E_NAME`. An invalid ID or detached marker gives `E_ID`. A marker conveys identity by convention, so review marker changes like any other change to the source.
- Save a baseline, move the rule to `rates.ahs`, rename it to `waive`, and update the import and call. The next `ahsare memory` reports `moved @id:F82 lib/shop.ahs:free -> rates.ahs:waive` alongside file changes. The JSON `relocated` array appears only when a unique checked ID changes file or name. Earlier indexes without IDs can still be read. Save a fresh baseline to track relocations.
- For project addresses, the checker reads local imports from the same source scan. An importing module's revision covers its original bytes and the paths and contents of its import closure. A dependency edit invalidates a preview even if the entry file stayed the same. Callers outside the closure are separate review targets. Concurrent edits can still race a write.
- All memory queries accept `--json` and `--bytes N` (default 4096 UTF-8 bytes including newline). If the complete response exceeds the budget, `E_BUDGET need=N` gives the required size. A failed save leaves the prior baseline in place.

## What to review

`memory impact @NAME` scans Ahsare sources and follows incoming named calls transitively in the current project. Plain, aliased and selective local imports use the language's module loader. The node key combines file and declaration name. Two modules can define the same function without sharing callers. Local names are printed alone. Other names include the file.

`memory` follows both saved and current edges so a deleted function can still lead to a former caller. The combined graph can overestimate the impact. A changed import can redirect a call without changing a function body. File hashes also catch changes outside named definitions. A modified file with an empty `changed` list still merits inspection. Definition spans use the same source heuristics as `look`, including attached comments.

Each source is checked as an entry with its own imports. `unchecked` counts sources without that graph. This includes files needing declarations supplied by a parent, external packages, skipped imports, invalid programs, separate kernel syntax and sources exceeding the analysis budget. Dynamic calls, top-level code, contracts and shared data can have additional effects. An empty review list gives no guarantee of unchanged behavior. Run the relevant tests.

## Saved regression cases

[Caller checks](CALLER_CHECKS.md) can save a failing input with `--remember`. Inspect the saved expectations with `ahsare memory cases` and replay them with `ahsare memory test`. They survive `memory save` and follow unambiguous source IDs.

## Storage and scope

Each query walks the nearest Git project or, outside Git, the current directory. It reads and hashes eligible files locally, reusing baseline entries with matching hashes. Short addresses scan only `.ahs` sources. Only the answer goes to the caller. Files changing during the walk can give an inconsistent view.

The index contains relative paths, line numbers, names, unambiguous IDs, file and definition fingerprints, and available call edges. It omits source bodies. Keep the directory private because names and paths can be sensitive. Set `AHSARE_MEMORY_DIR` to a trusted absolute directory to override the default `ahsare/memory` under XDG_DATA_HOME, LOCALAPPDATA or ~/.local/share. Each canonical project root has a separate JSON file and writer lock. To recover a damaged index, move its JSON aside and save a new baseline.

The scan includes untracked files with source extensions recognized by `look`. It skips hidden entries, symbolic links, nested Git projects, common dependency and build directories, and the credential filenames excluded by `look`. It does not interpret `.gitignore` or detect arbitrary secrets. Limits are 100,000 directory entries, 4 MiB per UTF-8 source, 256 MiB of source and 64 MiB per saved index. Checking import closures visits up to 256 MiB in total, counting repeated dependencies, with the usual 512-module limit per entry.

## Reproduce the response counts

Run `python3 bench/edit/memory.py /path/to/ahsare` with a prebuilt CLI and Python's `tiktoken`. Each command runs in a fresh process. Four repository examples and a shipping module supply five files with 21 definitions. The script changes a premium threshold from 500 to 300, checks the callers, repeats the query, verifies the new rule, and undoes the change.

| Reply | cl100k_base | o200k_base |
| --- | ---: | ---: |
| Save baseline | 11 | 11 |
| No change | 15 | 15 |
| Threshold changed | 29 | 28 |
| Current context for free | 34 | 34 |

Counts include the final newline of each individual reply. The experiment excludes requests, setup, model reasoning, retries and tool framing. Total agent cost and accuracy need a separate paired trial.

## Address and import experiment

Run `python3 bench/edit/identity.py /path/to/ahsare` with the same prerequisites. The three modules above share a project with 997 other files declaring a function named `free`. The ID must select only the marked declaration. The script checks byte limits, the two real callers, undo, a simultaneous move and rename, stale input and duplicate IDs. Each subprocess starts without conversational history.

| Reply in the 1,000-file project | cl100k_base | o200k_base |
| --- | ---: | ---: |
| Save baseline | 13 | 13 |
| No change | 17 | 17 |
| Impact before editing | 41 | 38 |
| Threshold changed | 42 | 39 |

These are separate stdout counts. Setup, requests and model usage are outside this experiment. [MCP clients](FUNCTION_CONTEXT.md#mcp) can also use the ID for a read-only summary, impact query or preview.
