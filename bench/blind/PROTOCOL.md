# NetworkX repository repair trial

NetworkX was absent from our earlier field tests. This is a new project for the harness. A public model may have seen its code in training.

Use the 2024–2025 non-merge first-parent history ending at b8ddbea92fd41f6c6086d73197922bceed6d9924. Select commits touching one production Python file with one addition and one deletion, with additions to a single Python test file. Exclude security-related titles. Ten records matched by filename. One only changes test configuration and has no test module. Keep that exclusion visible. Freeze all IDs before running. Never filter on repair outcomes.

Give the solver a source archive from the parent commit and the changed test module from the fix. No Git history, commit message, production filename, line number or reference patch. The added test can contain useful identifiers. This is test-driven repair, with a reproducer provided. Run the entire test module before editing, record the failing nodes and their executed source lines, then rank and mutate only production code. Keep all failed attempts in the denominator. The reference change is for grading only. Check it fixes the regression and passes the default networkx pytest suite under the same dependency profile. Report skips and unusable controls.

Require a candidate to pass the originally failing tests, the test module, then the suite. Check exact upstream bytes separately. Use the first candidate that passes development checks. Do not select by similarity to the solution. A suite pass is evidence only for the tests run. All upstream execution takes place in isolated containers on GitHub Actions.
