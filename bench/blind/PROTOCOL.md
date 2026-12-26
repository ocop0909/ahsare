# NetworkX repository repair trial

NetworkX was absent from our earlier field tests. This is a new project for the harness. A public model may have seen its code in training.

Use the 2024–2025 non-merge first-parent history ending at b8ddbea92fd41f6c6086d73197922bceed6d9924. Select commits touching one production Python file with one addition and one deletion, with additions to a single Python test file. Exclude security-related titles. Ten records matched by filename. One only changes test configuration and has no test module. Keep that exclusion visible. Freeze all IDs before running. Never filter on repair outcomes.

Give the solver a source archive from the parent commit and the changed test module from the fix. No Git history, commit message, production filename, line number or reference patch. The added test can contain useful identifiers. This is test-driven repair, with a reproducer provided. Run the entire test module before editing, record the failing nodes and their executed source lines, then rank and mutate only production code. Keep all failed attempts in the denominator. The reference change is for grading only. Check it fixes the regression and passes the default networkx pytest suite under the same dependency profile. Report skips and unusable controls.

Require a candidate to pass the originally failing tests, the test module, then the suite. Check exact upstream bytes separately. Use the first candidate that passes development checks. Do not select by similarity to the solution. A suite pass is evidence only for the tests run. All upstream execution takes place in isolated containers on GitHub Actions.

## Paired decisions

Freeze before solution generation. Python reports per-line passing and failing test coverage, function names mentioned in the reproducer, order, and token spans. Ahsare ranks the executed lines, generates boundary, name and operator changes on the first 80 and assigns costs. Try at most 40 unique ranked replacements, including invalid ones. Every deterministic proposal must pass Ahsare pack and edit with byte equality before testing. Never alter the tests.

Run the paired model baseline on every reproducible case. Qwen2.5-Coder-3B-Instruct Q4_K_M gets the same localization, up to 2,000 characters of the failing function, a maximum of 48 ranked lines and 4,400 bytes of excerpts. It selects a visible row and supplies one replacement. Give a generic error and one retry. Count every evaluated input and generated token. The direct baseline can write legal replacements without the pack check. It benefits from Ahsare's ranking. This measures the extra effect of local search.

Report model alone, rules alone and the counterfactual policy of using the identical model transcript only where rules did not select a patch. A held-out suite failure after selection still counts as a loss. Charge no model tokens for local tests, and show extra attempts and elapsed search time separately. No price or speed claim. Compare successes, exact matches, total tokens and tokens per suite pass. Keep cases without a red test and reference issues visible. This small, selected cohort cannot prove general savings.

## Additional projects

The NetworkX pilot had only four red modules in the initial environment. Before inspecting its ranked outputs, add two separate pure Python libraries with lightweight test suites. Apply the same one-addition/one-deletion and test selection to the 2021–2025 first-parent history of pypa/packaging at 219904a1428b96bf7031d11738dc45b42c241b2b and more-itertools/more-itertools at dee080e17b6f9130c3e381f49578caa258e08a36. Include merges against the first parent. Freeze all eleven IDs. Only the import path, dependency setup and production/test roots change. Keep the scoring rules, mutation budget, model and selection policy fixed. Report these results separately.

## Exploratory context rules

After seeing the first execution traces, the public failing tests and the upstream correction for 0989e06, run a separate experiment on all the same IDs. Include raised exceptions, literal arguments, protocol methods, display of lengths and regex anchors. Do not mix this run into the first experiment or use it for an independent savings claim. The arithmetic operator correction for 0989e06 is a known-answer regression check only. Cap the new search at 40 additional proposals. Use the same first-acceptable selection and independent suite and byte checks.

## Transfer check

Before reviewing the second-pass results, freeze nine more records from three projects unused in either round. Use the same first-parent selection as the additional projects for 2021–2025. Endpoints are pallets/click fb0a8e1a6283e5267478120a6cc0a01909fff3b0, python-attrs/attrs bc28ba9b990378ae74de9243aba5adcad562f9f7 and pallets/jinja b09c8735acaa4c2672efd24a254c417c161c0ded. Load the checkout from src and require its imported module to resolve there. Apply the same two searches independently and run the paired model. Use this set to check transfer, not to tune. Keep the results separate.

## Expected exception types

An exploratory follow-up for the first 21 IDs only. The first context pass required the expected exception name to appear elsewhere in the source file. Also permit a class named by pytest.raises when the raised and expected types share a module alias declared by that source file. Test only these new proposals. No production path, task-specific symbol or patch is used to generate them. Report separately because this rule was motivated by a failing test in this set.

## 2026 holdout · 2026 sınaması

Freeze the exact replay solver and rule files at a7820ac. Take all 27 qualifying changes dated 2026 through the same six history endpoints using the additional-project first-parent procedure including merges. Jinja had no matching changes. Give the solver the parent tree and updated test file only. Run it once per case with no model or fallback, then read the reference. Require a reproducible failure with production coverage, green reference module and default suite, and count only identical production bytes in the right file with passing tests and matching suite counts as exact. List other suite passes separately. Keep every failure. This tests later changes in familiar projects. No token comparison.

a7820ac sürümünün tekrar programını ve kurallarını sabitledik. Aynı altı projede aynı son kayıtlara kadar, birleştirmeleri de içeren seçim yöntemiyle 2026 tarihli 27 kayıt bulduk. Jinja’da koşula uyan kayıt çıkmadı. Her projede eski kaynak ve güncel testle tek arama yapıp ardından özgün çözümü okuyoruz. Üretim koduna ulaşan başarısız test ve özgün çözümle geçen modül ve test takımı gerekiyor. Birebir sonuç için doğru dosyanın içeriği ve geçen test takımının sayıları da eşleşmeli. Diğer sonuçları ayrı gösteriyoruz. Bu turda tanıdık projelerdeki yeni değişiklikleri sınıyoruz. Model ve token karşılaştırması yok.
