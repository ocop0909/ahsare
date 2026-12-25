# Security Policy

## Supported Versions

Ahsare is alpha software. Only the current `0.3.x` alpha line receives security fixes.

| Version | Supported          |
| ------- | ------------------ |
| 0.3.x (alpha) | :white_check_mark: |
| < 0.3   | :x:                |

## Reporting a Vulnerability

Please report vulnerabilities responsibly, for example memory-safety problems in the `unsafe` SIMD code of `ahsare-matrix`, sandbox escapes or limit bypasses in `ahsare-mcp`, crashes or resource exhaustion from untrusted `.safetensors` / `.ahsq` input, injection through generated C, or weaknesses in the installer.

- **How:** use GitHub Security Advisories (private vulnerability reporting) on the repository, or contact the maintainers directly.
- **Response time:** we aim to acknowledge within 48 hours and give a detailed assessment within 7 days. This is a best-effort target for a small alpha project.

## Real Security Surface

- **MCP server (`ahsare mcp`, stdio JSON-RPC, 7 default tools):** request lines are limited to 4 MiB, kernel and program sources to 64 KiB, and tensors and files are bounded. The benchmark tool has a 10 s wall-clock budget. `ahsare_context` reads one standalone .ahs file by path. Its optional ID form walks up to 100,000 entries under the same root and reads eligible .ahs sources through verified handles (64 KiB each, 8 MiB total). It skips symlinks, hidden entries and nested Git projects. It resolves imports from this input only and previews changes in memory. No tool runs a program: `ahsare_check_program` only parses and statically checks it. File access is confined to `AHSARE_MCP_ROOT` (default: the current directory). `.safetensors` files are read through a single size-capped handle; `ahsare_check_program` reads a `.ahs` file by a relative path without `..`, and refuses a program that imports a file outside the root (the imported file is read during the check, but no report is returned). Limits can be changed with `AHSARE_MCP_MAX_FILE_BYTES`, `AHSARE_MCP_MAX_LINE_BYTES` and `AHSARE_MCP_BENCH_BUDGET_MS`. Run the server with a dedicated, minimal `AHSARE_MCP_ROOT`.
- **Optional MCP writes** require [a separate startup grant](docs/GOALS.md#ownership-and-one-approved-mcp-write) for one saved revision with the project root explicitly set. Only enable this for a trusted client. The process can then apply the host-approved change once, including all files in that plan. It reads private project memory and writes an undo journal outside the source tree. Use private host-controlled directories. Revision codes detect stale inputs. Agent names and team assignments provide cooperative locking only. Protect the project, memory and journal against unrelated writers.
- **Tool scripts and the gateway (`ahsare run --tools`, `ahsare mcp --tools`):** the servers of a tools file are started as that file says, with the command, arguments and environment written there, so a tools file is as trusted as a shell script. A script reaches a server only through `tool(..)` calls, which the runner carries out under the file's policy: an allow list of tool names per server, a limit on calls (500), on the time of one call (60 s) and on the size of one result (8 MiB). A tool counts as a read only when its server marks it `readOnlyHint` or the tools file lists it under `reads`; every other tool is a change, and a change is written down and not made unless the run was started with `--writes allow` or carries an approved plan (`--apply`), in which case each change must equal the plan's next entry or the run stops. The gateway runs every script in a process of its own, started with an empty environment and `--sandbox` (no file built-ins, no imports), stops it after `run_timeout_s` (120 s) and returns at most `max_output_bytes` (20,000) of its output; the tools file, the servers' commands and their `env` values stay in the gateway's process. Not bounded: the memory a script uses (a script that exhausts it ends its own process, not the gateway). Not checked: what a server does with a call, and whether a server's `readOnlyHint` is true; list tools under `changes` in the tools file when in doubt. An approved plan fixes the changes, not what the script reads on the second run. Who may approve a plan is the MCP client's matter: the gateway carries out a plan for whoever sends its id.
- **Untrusted model files:** the SafeTensors parser enforces the layout rules (contiguous, fully covering, no overlap, no duplicate keys, string-to-string metadata) and rejects NaN/Inf weights; sharded `index.json` files are protected against path traversal; `.ahsq` files are checksum-verified, and `ahsare quantize` writes to a temp file, reads it back, verifies it and renames it atomically. Treat model files from unknown sources as untrusted input anyway and report any crash or hang.
- **Generated C compiled by `clang`:** `ahsare build` and the bare-metal C99 path generate C source and invoke `clang`. Only build `.ahs` programs you trust, as you would any source you compile. Generated code is differential-tested against the reference evaluator, which is not a proof of absence of bugs.
- **GPU code:** the WGSL path runs on a real `wgpu` device (device limits are checked before allocation and device errors are returned). The CUDA emitter produces source only; it has never been compiled with `nvcc` or executed in this repository.
- **Installer and releases:** `scripts/install.sh` downloads prebuilt binaries only for linux-x86_64 and macos-arm64, verifies the SHA-256 checksum, smoke-tests the binary, installs atomically and keeps the previous binary as `ahsare.previous`. Releases carry GitHub build-provenance attestations (`gh attestation verify`). Prefer downloading the script, reading it, then running it over piping `curl` into `bash`, and pin a version with `AHSARE_VERSION`.
- **Supply chain in CI:** warnings and clippy lints are errors, and `cargo audit` checks `Cargo.lock` against the RustSec database.

## What Is Not Guaranteed

- `secret(...)` and `uses` capabilities are **compile-time checks** performed by the Ahsare checker. There is no cryptographic memory pinning or wiping and no side-channel protection, and an ordinary `ahsare run` reads and writes files as the user who started it (`--sandbox` takes the file built-ins and imports away; see the tool-script entry above for what that does and does not bound). Do not rely on them to protect real secrets.
- `verify_shapes` checks symbolic shapes, not numerical correctness or safety.
- Testing limits: no coverage-guided fuzzing and no `miri` runs yet (only deterministic fuzz-style tests); the NEON path is not exercised by local x86 development; CUDA is not executed anywhere.
