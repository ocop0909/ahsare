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

## Read and change by name

For the [shipping example](FUNCTION_CONTEXT.md), these queries work even before the first save.

```sh
ahsare memory find free
ahsare context @free 512
ahsare delta @free 'premium&amount>=500' 300
```

The last command previews the change. To write it, append `--apply REV` with the first word of the context or preview response. Run `ahsare memory` to see the affected names. Use `ahsare undo` to restore the edit if needed.

- The CLI looks for a unique name in current `.ahs` files. On `E_AMBIGUOUS`, check the locations and use the explicit `FILE FN` form. Moving a file preserves name lookup. A rename requires the new name. The revision covers the entire file content and cannot prevent simultaneous writes.
- All memory queries accept `--json` and `--bytes N` (default 4096 UTF-8 bytes including newline). If the complete response exceeds the budget, `E_BUDGET need=N` gives the required size. A failed save leaves the prior baseline in place.
- File hashes catch changes even outside named definitions. A modified file with an empty `changed` list still merits inspection. Definition spans use the same source heuristics as `look`, including attached comments. A file move appears as removal and addition.
- For standalone Ahsare sources that pass the checker, `review` follows named calls backwards through both the old and new function bodies within a file. It excludes already changed names. Dynamic calls, imports and changes to shared data can have additional effects. `unchecked` counts current `.ahs` sources without a checked call graph, including separate kernel syntax. Always run the relevant tests.

## Storage and scope

Each query walks the nearest Git project or, outside Git, the current directory. It reads and hashes eligible files locally, reusing baseline entries with matching hashes. Short addresses scan only `.ahs` sources. Only the answer goes to the caller. Files changing during the walk can give an inconsistent view.

The index contains relative paths, line numbers, names, file and definition fingerprints, and available local call edges. It omits source bodies. Keep the directory private because names and paths can be sensitive. Set `AHSARE_MEMORY_DIR` to a trusted absolute directory to override the default `ahsare/memory` under XDG_DATA_HOME, LOCALAPPDATA or ~/.local/share. Each canonical project root has a separate JSON file and writer lock. To recover a damaged index, move its JSON aside and save a new baseline.

The scan includes untracked files with source extensions recognized by `look`. It skips hidden entries, symbolic links, nested Git projects, common dependency and build directories, and the credential filenames excluded by `look`. It does not interpret `.gitignore` or detect arbitrary secrets. Limits are 100,000 directory entries, 4 MiB per UTF-8 source, 256 MiB of source and 64 MiB per saved index.

## Reproduce the response counts

Run `python3 bench/edit/memory.py /path/to/ahsare` with a prebuilt CLI and Python's `tiktoken`. Each command runs in a fresh process. Four repository examples and a shipping module supply five files with 21 definitions. The script changes a premium threshold from 500 to 300, checks the callers, repeats the query, verifies the new rule, and undoes the change.

| Reply | cl100k_base | o200k_base |
| --- | ---: | ---: |
| Save baseline | 11 | 11 |
| No change | 15 | 15 |
| Threshold changed | 29 | 28 |
| Current context for free | 34 | 34 |

Counts include the final newline of each individual reply. The experiment excludes requests, setup, model reasoning, retries and tool framing. Total agent cost and accuracy need a separate paired trial.
