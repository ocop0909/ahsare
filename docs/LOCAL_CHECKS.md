# Local operations acceptance plan

Baseline `ee9b930`. Every operation is local. No inference service, prompt, API key or fallback to a model is part of the execution path. The native commands must run with Python absent. The bilingual bridge may use an isolated Python standard library. The following are acceptance targets until verified.

| # | Task | Acceptance condition |
| ---: | --- | --- |
| 1 | Explain a marked threshold | Include the active guard, literal cutoff and accepted integer interval |
| 2 | Evaluate a list of inputs | Report the Boolean result for each supplied value in order |
| 3 | Count accepted and rejected integers | Count exactly even over the full signed 64-bit domain |
| 4 | Find the closest satisfying input | Return null when no solution exists |
| 5 | Generate boundary cases | Keep valid neighbors of both open and closed endpoints |
| 6 | Find overlap between two rules | Return the common interval or an empty result |
| 7 | Detect a coverage gap | Show the uncovered interval within specified bounds |
| 8 | Check implication | Provide a concrete counterexample when the implication fails |
| 9 | Scale a limit by a rational factor | Reject fractional results, zero denominators and overflow |
| 10 | Round upward to a multiple | Preserve an already aligned value |
| 11 | Round downward to a multiple | Reject a zero step |
| 12 | Clamp to a permitted range | Reject reversed bounds and skip an in-range cutoff |
| 13 | Tighten a threshold | Respect the direction of the comparison |
| 14 | Relax a threshold | Preserve the comparison and active scope |
| 15 | Align two rules | Translate an open bound into a closed bound when needed |
| 16 | Maintain a fixed offset from a reference | Derive the new accepted edge from the original snapshot |
| 17 | Swap two accepted boundaries | Apply both edits together and undo both together |
| 18 | Permit an interval | Change only previously rejected inputs |
| 19 | Exclude an interval | Change only previously accepted inputs |
| 20 | Change isolated points | Deduplicate inputs and preserve intervening values |
| 21 | Execute a batch | Reject duplicate writes, block the whole batch on a bad operation |
| 22 | Require an expected result | Check assertions against the final combined plan before writing |
| 23 | Route Turkish and English requests directly | Resolve known requests and return unresolved questions without model calls |
| 24 | Bind approvals to plans and recover | Reject stale previews, enforce exclusions and ownership, and verify exact undo |
