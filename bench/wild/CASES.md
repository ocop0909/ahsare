# Case ledger · Görev kayıtları

[Method / Yöntem](README.md) · [Raw runs / Ham sonuçlar](results/trials.jsonl) · [All controls / Bütün kontroller](results/checked.jsonl)

≡ Exact upstream file / Özgün dosyayla aynı · ✓ Tests passed / Testleri geçti · △ Focused module passed but grading failed / Test dosyası geçti, son denetim kaldı · × No selection / Yama seçilemedi · ! Additional check failed / Ek kontrol başarısız

Token counts include failed requests. The additional column is a separate exploratory run. Each link opens the original change.

Token sayıları başarısız istekleri içerir. Ek sütunu ayrı bir deneydir. Bağlantılar özgün değişikliği açar.

| # | Change / Değişiklik | First file / İlk dosya | Actual / Gerçek | Wide / Geniş | Lean / Dar | Extra / Ek |
|---:|---|---|---|---:|---:|---:|
| 1 | [marshmallow 020756e](https://github.com/marshmallow-code/marshmallow/commit/020756edf239727e62c210e7f8d470c5e4efa51f) | `src/marshmallow/fields.py` | ✓ | × 986 | × 442 | ≡ |
| 2 | [sqlparse f66d12c](https://github.com/andialbrecht/sqlparse/commit/f66d12c245412f28c58f045b646eb53c0e691b8b) | `sqlparse/sql.py` | ✓ | × 1177 | × 483 | × |
| 3 | [markdown dc26ab5](https://github.com/python-markdown/markdown/commit/dc26ab5c5926bcce53bddf715c590511c8a55dce) | `markdown/test_tools.py` | `markdown/extensions/toc.py` | × 598 | × 372 | × |
| 4 | [pyflakes 5f2af95](https://github.com/PyCQA/pyflakes/commit/5f2af952d81a8bead32d3ab91a60f7efbc6d8aea) | `pyflakes/checker.py` | ✓ | × 1215 | × 654 | × |
| 5 | [python-dotenv bad5771](https://github.com/theskumar/python-dotenv/commit/bad5771ce54fd643538f177aab1465e4375e2039) | `src/dotenv/parser.py` | ✓ | × 846 | × 392 | × |
| 6 | [marshmallow b4bdecd](https://github.com/marshmallow-code/marshmallow/commit/b4bdecd4749ed20cf5cdc70f157dfa781fe27bde) | `src/marshmallow/fields.py` | ✓ | × 865 | × 455 | × |
| 7 | [sqlparse 111b35c](https://github.com/andialbrecht/sqlparse/commit/111b35cffcfe44b16fbdd27507f165bafd52a2a1) | `sqlparse/sql.py` | `sqlparse/engine/grouping.py` | × 1113 | × 459 | × |
| 8 | [markdown 5e335ef](https://github.com/python-markdown/markdown/commit/5e335ef7e7be8ff6692363c56d1352e71b8ef279) | `markdown/test_tools.py` | `markdown/extensions/toc.py` | × 682 | × 446 | × |
| 9 | [pyflakes ee2bef4](https://github.com/PyCQA/pyflakes/commit/ee2bef47318fc97b599850ebf68a481f4710fa42) | `pyflakes/checker.py` | ✓ | × 1230 | × 712 | × |
| 10 | [python-dotenv f215c02](https://github.com/theskumar/python-dotenv/commit/f215c0274dc4c310e5ca5feb4c6bddade25ece21) | `src/dotenv/parser.py` | `src/dotenv/cli.py` | × 1197 | × 539 | × |
| 11 | [marshmallow 5761bea](https://github.com/marshmallow-code/marshmallow/commit/5761beab3985d654d712f9326e08bfb2e2ec9c4c) | `src/marshmallow/schema.py` | `src/marshmallow/fields.py` | × 1089 | × 565 | × |
| 12 | [sqlparse e92a032](https://github.com/andialbrecht/sqlparse/commit/e92a032c81d51a6645b4f8c32470481894818ba0) | `sqlparse/__init__.py` | `sqlparse/keywords.py` | × 405 | × 344 | × |
| 13 | [python-dotenv e0310e5](https://github.com/theskumar/python-dotenv/commit/e0310e5bb3f2b701b11bbc007ca0c82c1bd56f38) | `—` | `src/dotenv/cli.py` | × 0 | × 0 | × |
| 14 | [marshmallow 7dff08f](https://github.com/marshmallow-code/marshmallow/commit/7dff08fcb7fb40d2772728bb8d8a76b5beff3200) | `src/marshmallow/fields.py` | ✓ | × 1063 | × 415 | ✓ |
| 15 | [sqlparse 73c8ba3](https://github.com/andialbrecht/sqlparse/commit/73c8ba3ae88b608d39740c0776fb15064232258e) | `sqlparse/__init__.py` | `sqlparse/filters/others.py` | × 624 | × 356 | × |
| 16 | [markdown 175fb5a](https://github.com/python-markdown/markdown/commit/175fb5aeccf658adc5d96761277bb4b925666799) | `markdown/test_tools.py` | `markdown/extensions/abbr.py` | × 483 | × 334 | × |
| 17 | [python-dotenv bca6644](https://github.com/theskumar/python-dotenv/commit/bca6644d9aedbe287b792b756b3ae3d650cd0d3a) | `src/dotenv/parser.py` | ✓ | × 1082 | × 451 | × |
| 18 | [marshmallow 024b5d0](https://github.com/marshmallow-code/marshmallow/commit/024b5d09e9f026f0f96d220e243be69346687ce0) | `src/marshmallow/fields.py` | ✓ | × 1147 | × 434 | × |
| 19 | [sqlparse b126ba5](https://github.com/andialbrecht/sqlparse/commit/b126ba5b2004474e9ad899456c077f976b761319) | `sqlparse/sql.py` | `sqlparse/keywords.py` | × 1175 | × 470 | × |
| 20 | [markdown ddead47](https://github.com/python-markdown/markdown/commit/ddead47873e7918829e1d8b0eaee6ab725793cc9) | `markdown/test_tools.py` | `markdown/blockprocessors.py` | × 720 | × 464 | × |
| 21 | [marshmallow 252090c](https://github.com/marshmallow-code/marshmallow/commit/252090c7c707166cf4fcfcdc73eb4376b7bbc4b7) | `src/marshmallow/schema.py` | ✓ | × 1262 | × 533 | × |
| 22 | [sqlparse 0c4902f](https://github.com/andialbrecht/sqlparse/commit/0c4902f3f7aafa8c2e63a375ec307c210842f543) | `sqlparse/__init__.py` | `sqlparse/filters/others.py` | × 427 | × 332 | × |
| 23 | [markdown c438647](https://github.com/python-markdown/markdown/commit/c4386475a6b6daea43b7d7717add4271adc9a3c1) | `markdown/test_tools.py` | `markdown/htmlparser.py` | × 621 | △ 450 | × |
| 24 | [marshmallow 19ca8dc](https://github.com/marshmallow-code/marshmallow/commit/19ca8dce2d5bde94509a4a89e495f35c695442d5) | `src/marshmallow/schema.py` | `src/marshmallow/fields.py` | × 1031 | × 586 | × |
| 25 | [sqlparse 46971e5](https://github.com/andialbrecht/sqlparse/commit/46971e5a804b29e7dbd437155a8ceffab8ef1cd5) | `sqlparse/sql.py` | `sqlparse/keywords.py` | × 958 | × 451 | × |
| 26 | [markdown f2b9fd1](https://github.com/python-markdown/markdown/commit/f2b9fd10f1fc7b0683f226e6a82da8e8375bccf5) | `markdown/test_tools.py` | `markdown/extensions/md_in_html.py` | △ 598 | △ 448 | × |
| 27 | [marshmallow a45329d](https://github.com/marshmallow-code/marshmallow/commit/a45329dfde2f46bcea67b384912b21ca39fcfbd6) | `src/marshmallow/validate.py` | ✓ | × 583 | × 396 | × |
| 28 | [sqlparse 39b5a02](https://github.com/andialbrecht/sqlparse/commit/39b5a02551de051b1e888135fe71759d5b49a134) | `sqlparse/sql.py` | `sqlparse/engine/grouping.py` | × 1312 | × 507 | × |
| 29 | [markdown e466f38](https://github.com/python-markdown/markdown/commit/e466f381d09692f484f8ff022273e2ac8cea0b16) | `markdown/test_tools.py` | `markdown/htmlparser.py` | × 414 | △ 314 | × |
| 30 | [marshmallow 2b84b56](https://github.com/marshmallow-code/marshmallow/commit/2b84b56e9a80d07b65d74811673e8e5cf46cd0f1) | `src/marshmallow/fields.py` | `src/marshmallow/constants.py` | × 1108 | × 395 | × |

## Additional cases · Ek kayıtlar

These cases were outside the paired trial. The table shows the exploratory rules. / İlk karşılaştırmanın dışındaki altı kayıtta ek kuralların sonucunu gösteriyoruz.

| Change / Değişiklik | First file / İlk dosya | Actual / Gerçek | Result / Sonuç |
|---|---|---|---:|
| [sqlparse fac38cd](https://github.com/andialbrecht/sqlparse/commit/fac38cd03bea712e096222f16199a7482a4837da) | `sqlparse/tokens.py` | `sqlparse/tokens.py` | × |
| [markdown a63e6f3](https://github.com/python-markdown/markdown/commit/a63e6f3416f2e4fc7c2d5edb2768ceed9218df20) | `markdown/treeprocessors.py` | `markdown/treeprocessors.py` | × |
| [sqlparse 403de6f](https://github.com/andialbrecht/sqlparse/commit/403de6fc648ac4e012b60b49161c3f5f36dc944a) | `sqlparse/sql.py` | `sqlparse/engine/grouping.py` | × |
| [sqlparse e660467](https://github.com/andialbrecht/sqlparse/commit/e66046785b816e5c2d22f101f36faefd19c4a771) | `sqlparse/sql.py` | `sqlparse/keywords.py` | × |
| [markdown 5a2fee3](https://github.com/python-markdown/markdown/commit/5a2fee340845ee5a70f6570c35b53fd4a37ade1c) | `markdown/test_tools.py` | `markdown/extensions/admonition.py` | × |
| [sqlparse cd4a723](https://github.com/andialbrecht/sqlparse/commit/cd4a723ee509437166b0f3e0fd62322ecc7bbd99) | `sqlparse/sql.py` | `sqlparse/keywords.py` | × |

## Revised policy · Güncellenmiş yöntem

All 36 cases were known when we revised file ranking. Rows 1–30 align with the comparison above. / Dosya seçimini güncellerken 36 görev de biliniyordu. İlk 30 satır yukarıdaki karşılaştırmayla aynı sıradadır.

| # | Change / Değişiklik | First file / İlk dosya | Actual / Gerçek | Local trials / Yerel deneme | Result and tokens / Sonuç ve token |
|---:|---|---|---|---:|---:|
| 1 | [marshmallow 020756e](https://github.com/marshmallow-code/marshmallow/commit/020756edf239727e62c210e7f8d470c5e4efa51f) | `src/marshmallow/fields.py` | `src/marshmallow/fields.py` | 1 | ≡ 0 |
| 2 | [sqlparse f66d12c](https://github.com/andialbrecht/sqlparse/commit/f66d12c245412f28c58f045b646eb53c0e691b8b) | `sqlparse/sql.py` | `sqlparse/sql.py` | 15 | × 483 |
| 3 | [markdown dc26ab5](https://github.com/python-markdown/markdown/commit/dc26ab5c5926bcce53bddf715c590511c8a55dce) | `markdown/extensions/toc.py` | `markdown/extensions/toc.py` | 16 | × 592 |
| 4 | [pyflakes 5f2af95](https://github.com/PyCQA/pyflakes/commit/5f2af952d81a8bead32d3ab91a60f7efbc6d8aea) | `pyflakes/checker.py` | `pyflakes/checker.py` | 15 | × 654 |
| 5 | [python-dotenv bad5771](https://github.com/theskumar/python-dotenv/commit/bad5771ce54fd643538f177aab1465e4375e2039) | `src/dotenv/parser.py` | `src/dotenv/parser.py` | 12 | × 392 |
| 6 | [marshmallow b4bdecd](https://github.com/marshmallow-code/marshmallow/commit/b4bdecd4749ed20cf5cdc70f157dfa781fe27bde) | `src/marshmallow/fields.py` | `src/marshmallow/fields.py` | 8 | × 455 |
| 7 | [sqlparse 111b35c](https://github.com/andialbrecht/sqlparse/commit/111b35cffcfe44b16fbdd27507f165bafd52a2a1) | `sqlparse/engine/grouping.py` | `sqlparse/engine/grouping.py` | 6 | ≡ 0 |
| 8 | [markdown 5e335ef](https://github.com/python-markdown/markdown/commit/5e335ef7e7be8ff6692363c56d1352e71b8ef279) | `markdown/extensions/toc.py` | `markdown/extensions/toc.py` | 9 | × 536 |
| 9 | [pyflakes ee2bef4](https://github.com/PyCQA/pyflakes/commit/ee2bef47318fc97b599850ebf68a481f4710fa42) | `pyflakes/checker.py` | `pyflakes/checker.py` | 16 | × 712 |
| 10 | [python-dotenv f215c02](https://github.com/theskumar/python-dotenv/commit/f215c0274dc4c310e5ca5feb4c6bddade25ece21) | `src/dotenv/cli.py` | `src/dotenv/cli.py` | 1 | ✓ 0 |
| 11 | [marshmallow 5761bea](https://github.com/marshmallow-code/marshmallow/commit/5761beab3985d654d712f9326e08bfb2e2ec9c4c) | `src/marshmallow/fields.py` | `src/marshmallow/fields.py` | 1 | ✓ 0 |
| 12 | [sqlparse e92a032](https://github.com/andialbrecht/sqlparse/commit/e92a032c81d51a6645b4f8c32470481894818ba0) | `sqlparse/sql.py` | `sqlparse/keywords.py` | 11 | × 462 |
| 13 | [python-dotenv e0310e5](https://github.com/theskumar/python-dotenv/commit/e0310e5bb3f2b701b11bbc007ca0c82c1bd56f38) | `src/dotenv/cli.py` | `src/dotenv/cli.py` | 16 | × 656 |
| 14 | [marshmallow 7dff08f](https://github.com/marshmallow-code/marshmallow/commit/7dff08fcb7fb40d2772728bb8d8a76b5beff3200) | `src/marshmallow/fields.py` | `src/marshmallow/fields.py` | 1 | ✓ 0 |
| 15 | [sqlparse 73c8ba3](https://github.com/andialbrecht/sqlparse/commit/73c8ba3ae88b608d39740c0776fb15064232258e) | `sqlparse/engine/filter_stack.py` | `sqlparse/filters/others.py` | 3 | × 433 |
| 16 | [markdown 175fb5a](https://github.com/python-markdown/markdown/commit/175fb5aeccf658adc5d96761277bb4b925666799) | `markdown/extensions/abbr.py` | `markdown/extensions/abbr.py` | 16 | × 494 |
| 17 | [python-dotenv bca6644](https://github.com/theskumar/python-dotenv/commit/bca6644d9aedbe287b792b756b3ae3d650cd0d3a) | `src/dotenv/parser.py` | `src/dotenv/parser.py` | 3 | × 451 |
| 18 | [marshmallow 024b5d0](https://github.com/marshmallow-code/marshmallow/commit/024b5d09e9f026f0f96d220e243be69346687ce0) | `src/marshmallow/fields.py` | `src/marshmallow/fields.py` | 6 | × 434 |
| 19 | [sqlparse b126ba5](https://github.com/andialbrecht/sqlparse/commit/b126ba5b2004474e9ad899456c077f976b761319) | `sqlparse/tokens.py` | `sqlparse/keywords.py` | 8 | × 426 |
| 20 | [markdown ddead47](https://github.com/python-markdown/markdown/commit/ddead47873e7918829e1d8b0eaee6ab725793cc9) | `markdown/blockprocessors.py` | `markdown/blockprocessors.py` | 16 | × 439 |
| 21 | [marshmallow 252090c](https://github.com/marshmallow-code/marshmallow/commit/252090c7c707166cf4fcfcdc73eb4376b7bbc4b7) | `src/marshmallow/schema.py` | `src/marshmallow/schema.py` | 16 | × 645 |
| 22 | [sqlparse 0c4902f](https://github.com/andialbrecht/sqlparse/commit/0c4902f3f7aafa8c2e63a375ec307c210842f543) | `sqlparse/engine/filter_stack.py` | `sqlparse/filters/others.py` | 3 | × 393 |
| 23 | [markdown c438647](https://github.com/python-markdown/markdown/commit/c4386475a6b6daea43b7d7717add4271adc9a3c1) | `markdown/htmlparser.py` | `markdown/htmlparser.py` | 16 | × 555 |
| 24 | [marshmallow 19ca8dc](https://github.com/marshmallow-code/marshmallow/commit/19ca8dce2d5bde94509a4a89e495f35c695442d5) | `src/marshmallow/schema.py` | `src/marshmallow/fields.py` | 16 | × 586 |
| 25 | [sqlparse 46971e5](https://github.com/andialbrecht/sqlparse/commit/46971e5a804b29e7dbd437155a8ceffab8ef1cd5) | `sqlparse/tokens.py` | `sqlparse/keywords.py` | 8 | × 432 |
| 26 | [markdown f2b9fd1](https://github.com/python-markdown/markdown/commit/f2b9fd10f1fc7b0683f226e6a82da8e8375bccf5) | `markdown/extensions/md_in_html.py` | `markdown/extensions/md_in_html.py` | 16 | × 597 |
| 27 | [marshmallow a45329d](https://github.com/marshmallow-code/marshmallow/commit/a45329dfde2f46bcea67b384912b21ca39fcfbd6) | `src/marshmallow/validate.py` | `src/marshmallow/validate.py` | 13 | × 396 |
| 28 | [sqlparse 39b5a02](https://github.com/andialbrecht/sqlparse/commit/39b5a02551de051b1e888135fe71759d5b49a134) | `sqlparse/sql.py` | `sqlparse/engine/grouping.py` | 16 | × 459 |
| 29 | [markdown e466f38](https://github.com/python-markdown/markdown/commit/e466f381d09692f484f8ff022273e2ac8cea0b16) | `markdown/postprocessors.py` | `markdown/htmlparser.py` | 16 | × 460 |
| 30 | [marshmallow 2b84b56](https://github.com/marshmallow-code/marshmallow/commit/2b84b56e9a80d07b65d74811673e8e5cf46cd0f1) | `src/marshmallow/fields.py` | `src/marshmallow/constants.py` | 6 | × 395 |
| 31 | [sqlparse fac38cd](https://github.com/andialbrecht/sqlparse/commit/fac38cd03bea712e096222f16199a7482a4837da) | `sqlparse/tokens.py` | `sqlparse/tokens.py` | 7 | × 329 |
| 32 | [markdown a63e6f3](https://github.com/python-markdown/markdown/commit/a63e6f3416f2e4fc7c2d5edb2768ceed9218df20) | `markdown/treeprocessors.py` | `markdown/treeprocessors.py` | 5 | ! 0 |
| 33 | [sqlparse 403de6f](https://github.com/andialbrecht/sqlparse/commit/403de6fc648ac4e012b60b49161c3f5f36dc944a) | `sqlparse/engine/grouping.py` | `sqlparse/engine/grouping.py` | 16 | × 558 |
| 34 | [sqlparse e660467](https://github.com/andialbrecht/sqlparse/commit/e66046785b816e5c2d22f101f36faefd19c4a771) | `sqlparse/sql.py` | `sqlparse/keywords.py` | 16 | × 657 |
| 35 | [markdown 5a2fee3](https://github.com/python-markdown/markdown/commit/5a2fee340845ee5a70f6570c35b53fd4a37ade1c) | `markdown/extensions/admonition.py` | `markdown/extensions/admonition.py` | 7 | × 648 |
| 36 | [sqlparse cd4a723](https://github.com/andialbrecht/sqlparse/commit/cd4a723ee509437166b0f3e0fd62322ecc7bbd99) | `sqlparse/sql.py` | `sqlparse/keywords.py` | 16 | × 543 |

## Excluded before repair · Onarımdan önce elenenler

Stages show which check failed. Codes are test runner or harness status codes. / Aşama hangi kontrolün geçmediğini gösterir. Kodlar test veya deney programının çıkış durumlarıdır.

| Change / Değişiklik | Stage / Aşama | Code / Kod |
|---|---|---:|
| [prettytable 6f87f05](https://github.com/prettytable/prettytable/commit/6f87f05d0b8128b880bf96fc7b06eef15338347f) | suite | 1 |
| [pyparsing 7f38fbe](https://github.com/pyparsing/pyparsing/commit/7f38fbedb72408a3be7cd5407000765bc8c22b51) | suite | 2 |
| [toolz d2eba03](https://github.com/pytoolz/toolz/commit/d2eba0374a452c2b18fe188b04527e22bda3548c) | suite | 1 |
| [prettytable e4c9c69](https://github.com/prettytable/prettytable/commit/e4c9c69d8350f84d0b8e61540c3daa17610518e9) | after | 1 |
| [pyparsing 322dc79](https://github.com/pyparsing/pyparsing/commit/322dc793af3b271e7d5e62b4762dbd0b8408000d) | suite | 2 |
| [toolz 5a7e078](https://github.com/pytoolz/toolz/commit/5a7e078c941c990dcaca53ac6920e5d5c0b1475f) | suite | 1 |
| [markdown 7c265bc](https://github.com/python-markdown/markdown/commit/7c265bc79d8946ac42bb61a39f9052c8e261340f) | before | 0 |
| [prettytable 6ba75d4](https://github.com/prettytable/prettytable/commit/6ba75d41436d4400624c3e2f32727e127016b8c6) | after | 1 |
| [pyparsing d979037](https://github.com/pyparsing/pyparsing/commit/d979037e1851d3535884989f00dd45f9ad6f28fd) | suite | 2 |
| [pyflakes f2671ff](https://github.com/PyCQA/pyflakes/commit/f2671ffe1785754f0e73d148635cbb38e673e169) | suite | 1 |
| [toolz c696ac6](https://github.com/pytoolz/toolz/commit/c696ac6f3c2962b370fe8dda78c64cf2564e1457) | before | 2 |
| [prettytable b3de36f](https://github.com/prettytable/prettytable/commit/b3de36f62f65d1853a8f591c1469d089549ffe73) | before | 4 |
| [pyparsing 16f3486](https://github.com/pyparsing/pyparsing/commit/16f348651c167f7d557230ecbdf5a678c62e72aa) | suite | 2 |
| [pyflakes e0d7a6b](https://github.com/PyCQA/pyflakes/commit/e0d7a6be89591f913beb740af348df8b7723e7a4) | suite | 1 |
| [toolz 701712f](https://github.com/pytoolz/toolz/commit/701712f8947aa845b01eb90505104885dbc95a26) | after | 1 |
| [prettytable a18f480](https://github.com/prettytable/prettytable/commit/a18f480bd02eb297d652c4835bb7f0b884182c1d) | before | 4 |
| [pyparsing 73a8b55](https://github.com/pyparsing/pyparsing/commit/73a8b553fb5fc50b3cb2e4b5b2b8652f8d997a29) | suite | 2 |
| [pyflakes 1fae3de](https://github.com/PyCQA/pyflakes/commit/1fae3dea5108a006d35da9e9ab785ca1ed1bc998) | suite | 1 |
| [python-dotenv 137bc3d](https://github.com/theskumar/python-dotenv/commit/137bc3dc0b8cf3d417a1e800c4065c526e3fb96a) | before | 2 |
| [toolz a69f8a5](https://github.com/pytoolz/toolz/commit/a69f8a5c9d80b193fce84f5f126d09f4d3108338) | after | 1 |
| [prettytable fd24cf6](https://github.com/prettytable/prettytable/commit/fd24cf6b4dbde6b25ed79f8188d64f98e63b0cf7) | after | 1 |
| [pyparsing 0a2d906](https://github.com/pyparsing/pyparsing/commit/0a2d906a3e6b9a30b6a0701588caec3937ff271f) | suite | 2 |
| [pyflakes 26cf063](https://github.com/PyCQA/pyflakes/commit/26cf0631fe89f61d5b0ef8d6949676f051e35796) | suite | 1 |
| [python-dotenv a53d652](https://github.com/theskumar/python-dotenv/commit/a53d652f0618c27a0fd62c4a7946e609919179f3) | before | 2 |
| [prettytable 5eee176](https://github.com/prettytable/prettytable/commit/5eee1766812b811b851aacf20190948629365624) | after | 1 |
| [pyparsing d067348](https://github.com/pyparsing/pyparsing/commit/d0673488e389b36989f495d5006b78f0b9ff9527) | suite | 2 |
| [pyflakes 780bdcd](https://github.com/PyCQA/pyflakes/commit/780bdcd6fe10f34f1b3eff1c255ca50ef3b94478) | suite | 1 |
| [python-dotenv 45848bb](https://github.com/theskumar/python-dotenv/commit/45848bb780c26ef0adf7898656f7d3d3f4e2d8ae) | before | 2 |
| [prettytable 3646520](https://github.com/prettytable/prettytable/commit/3646520a025bafc220ffbe350b703bc808d88252) | before | 129 |
| [pyparsing af7e1d0](https://github.com/pyparsing/pyparsing/commit/af7e1d0211a1e133a91c2ff5becc20fe0f94757f) | after | 1 |
| [python-dotenv 6712bc8](https://github.com/theskumar/python-dotenv/commit/6712bc8a12db1e8d3f09b7bf7d3c25338992e422) | before | 2 |
| [prettytable f7c1f43](https://github.com/prettytable/prettytable/commit/f7c1f43cedba0f2ed23ab038aefbb5c4460c8c93) | before | 129 |
| [pyparsing 24b0b29](https://github.com/pyparsing/pyparsing/commit/24b0b29ea9e6335a465711d3d6e157effeaf583e) | after | 1 |
| [python-dotenv bc43967](https://github.com/theskumar/python-dotenv/commit/bc439674fe718bcff3039e3239602de3c23e42e4) | before | 2 |
| [marshmallow 94234ac](https://github.com/marshmallow-code/marshmallow/commit/94234acd1a98e5fd8b21ba3e8f78ac87a4996949) | suite | 1 |
| [markdown f5b151a](https://github.com/python-markdown/markdown/commit/f5b151ac899dd0e71bc689ecfce17ac6018789eb) | before | 0 |
| [prettytable c0896b1](https://github.com/prettytable/prettytable/commit/c0896b1a5fdeb4da6e2d1a068393b69872eb1b43) | before | 129 |
| [pyparsing 2941566](https://github.com/pyparsing/pyparsing/commit/29415662d238c1bde58a70f60c7e946a2c8b1710) | after | 1 |
| [python-dotenv b5b8ae2](https://github.com/theskumar/python-dotenv/commit/b5b8ae20d0bc0852b22e428d138ce7346c7a11bc) | before | 2 |
| [marshmallow 845f573](https://github.com/marshmallow-code/marshmallow/commit/845f573c0db34c65a7eb9092af20fa7fe7b1404d) | before | 4 |
| [pyparsing ae447cd](https://github.com/pyparsing/pyparsing/commit/ae447cd7d3d816e2dfa2fc0e60a5e2002b3733da) | after | 1 |
| [python-dotenv 4b1686f](https://github.com/theskumar/python-dotenv/commit/4b1686fcef0f54b424a68e9386f3f5377b1df796) | before | 2 |
| [marshmallow 10afde1](https://github.com/marshmallow-code/marshmallow/commit/10afde119b3b08621bdbea33d70e66b327c7da9e) | before | 4 |
| [sqlparse d7b1ee3](https://github.com/andialbrecht/sqlparse/commit/d7b1ee37ad71f77b2c7334dd8e76f27b68e18ef6) | after | 1 |
| [marshmallow 08c4d36](https://github.com/marshmallow-code/marshmallow/commit/08c4d36d6e8d3b716ce0496d7a13359ca9e00c21) | before | 4 |
| [sqlparse 990500a](https://github.com/andialbrecht/sqlparse/commit/990500a149920b02b2b6e5ffe6e747dea7c6739e) | after | 1 |
