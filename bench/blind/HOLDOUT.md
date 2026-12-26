# 2026 · Frozen rules / Sabit kurallar

[English](README.md) · [Türkçe](README_TR.md) · [Protocol / Deney planı](PROTOCOL.md) · [Data / Veriler](results/fresh.jsonl)

**27** screened / taranan · **15** eligible / geçerli · **1** exact / birebir · **2** different patches / farklı yama · **343** proposals / öneri

The solver received the parent checkout with one updated test file. The last two numbers count passed and skipped tests for the selected candidate. The original fix was read after search. For both SUITE rows, 67,863 extra calls each agreed with upstream in a [separate comparison](results/fresh-witness.jsonl). No model was called.

Çözücüye projenin önceki sürümü ve bir güncel test dosyası verildi. Son iki sayı seçilen aday için geçen ve atlanan testleri gösteriyor. Özgün düzeltme arama bitince okundu. SUITE işaretli iki yamada da [ek karşılaştırmada](results/fresh-witness.jsonl) 67.863’er çağrı özgün çözümle aynı sonucu verdi. Model çağrılmadı.

| Code | English | Türkçe |
|---|---|---|
| NO | Old version already passes | Eski sürüm zaten geçiyor |
| ENV | No usable failure trace | Kullanılabilir hata izi yok |
| REF | Reference failed checks | Özgün düzeltme doğrulanamadı |
| MISS | No candidate passed the module | Modülü geçen aday yok |
| FAIL | Suite failed or counts differ | Test takımı başarısız veya sayılar farklı |
| SUITE | Suite counts match, patch differs | Test sayıları aynı, yama farklı |
| EXACT | Matching suite counts, file and bytes | Test sayıları, dosya ve içerik birebir |

| Project | Fix | Date | Attempts | Passed | Skipped | Result |
|---|---|---|---:|---:|---:|---|
| networkx | [2fbfa14](https://github.com/networkx/networkx/commit/2fbfa1447c2780e80d357df01e5c940186356a05) | 2026-12-01 | 30 | – | – | REF |
| networkx | [9f6079c](https://github.com/networkx/networkx/commit/9f6079c0120416599ea5d4018bbaba229ea2e456) | 2026-09-25 | 24 | – | – | REF |
| networkx | [73cb92b](https://github.com/networkx/networkx/commit/73cb92bbaed12828848f2609340442119e7e0fe8) | 2026-08-29 | 25 | – | – | REF |
| networkx | [6eb2a1d](https://github.com/networkx/networkx/commit/6eb2a1db962286b5e26c2ccd8901cfeccd960b44) | 2026-08-04 | 13 | – | – | REF |
| networkx | [139259c](https://github.com/networkx/networkx/commit/139259c6c5479b35ddde9318203ae715b25a3192) | 2026-08-04 | 33 | – | – | REF |
| networkx | [2ebe5f8](https://github.com/networkx/networkx/commit/2ebe5f80a114a181e03e18acc9491e45346598c0) | 2026-07-30 | 0 | – | – | NO |
| networkx | [e9eac8a](https://github.com/networkx/networkx/commit/e9eac8a7e04df0b9cdcff8ed1682b3971678f4ed) | 2026-07-02 | 6 | – | – | REF |
| networkx | [f50c0c1](https://github.com/networkx/networkx/commit/f50c0c101368c77d371fc05aaa31fa88e4dcff76) | 2026-01-06 | 7 | – | – | MISS |
| packaging | [1751710](https://github.com/pypa/packaging/commit/17517100c95af0ffb8ad304c1cca77258c35c29b) | 2026-12-07 | 0 | – | – | MISS |
| packaging | [ae9d39c](https://github.com/pypa/packaging/commit/ae9d39c13b5f5485b6295eb100b08ef9c3dde852) | 2026-10-13 | 1 | 62493 | 0 | SUITE |
| packaging | [0625596](https://github.com/pypa/packaging/commit/0625596e502163179b9a82796aee82c178efc16d) | 2026-10-05 | 2 | 62462 | 0 | SUITE |
| packaging | [2602dd0](https://github.com/pypa/packaging/commit/2602dd07d8bd5d6c54a3ce0e212f52eb2e127f3e) | 2026-10-01 | 4 | – | – | MISS |
| packaging | [b80e6eb](https://github.com/pypa/packaging/commit/b80e6eb0a6c0f61dcaa9b1587f3aab370263dc65) | 2026-08-05 | 37 | – | – | MISS |
| packaging | [8af7590](https://github.com/pypa/packaging/commit/8af75907bf1140071a6a706874fcf1d73cc39c71) | 2026-07-20 | 1 | 62334 | 0 | EXACT |
| packaging | [abf0005](https://github.com/pypa/packaging/commit/abf000549c2ec5b31357046498d6e4f0f9d7d743) | 2026-07-20 | 9 | – | – | MISS |
| packaging | [2566863](https://github.com/pypa/packaging/commit/256686340e6b9247fae23045715d54bac9b3204c) | 2026-06-19 | 1 | – | – | MISS |
| packaging | [82ca37d](https://github.com/pypa/packaging/commit/82ca37d936dfcfa4d64f57d52d0a24ccfbf1be61) | 2026-06-19 | 9 | – | – | MISS |
| packaging | [ba17fce](https://github.com/pypa/packaging/commit/ba17fcea2367a70cba21d6bfb0931ae476ee8583) | 2026-06-08 | 2 | – | – | MISS |
| packaging | [08bb047](https://github.com/pypa/packaging/commit/08bb047794f4e70b157dacef4538b3a6e3492743) | 2026-06-05 | 11 | – | – | MISS |
| packaging | [553582d](https://github.com/pypa/packaging/commit/553582d9162c761e4ab97ccc6cea43ac14ff2a8b) | 2026-03-18 | 6 | – | – | MISS |
| packaging | [42d1a7b](https://github.com/pypa/packaging/commit/42d1a7bd5c98e98a6c6acaedd0399c8f4533e269) | 2026-02-10 | 0 | – | – | NO |
| more-itertools | [e5e0765](https://github.com/more-itertools/more-itertools/commit/e5e076557ad92641081b5c136fc2f47ae00c36de) | 2026-12-10 | 2 | – | – | REF |
| more-itertools | [f661ed5](https://github.com/more-itertools/more-itertools/commit/f661ed5adececb4dae2a94da964060aedcbf62c0) | 2026-12-08 | 0 | – | – | ENV |
| more-itertools | [c0ede7f](https://github.com/more-itertools/more-itertools/commit/c0ede7fcd50340170bc7f428b7b658f6e767a34c) | 2026-11-17 | 0 | – | – | REF |
| click | [8b44edf](https://github.com/pallets/click/commit/8b44edfff7d9a6c895fa804148c16b3a0bc9efb5) | 2026-08-14 | 40 | – | – | REF |
| click | [1458800](https://github.com/pallets/click/commit/1458800409ed12076f18451889b0857db36aa522) | 2026-04-08 | 40 | – | – | MISS |
| attrs | [a572c3a](https://github.com/python-attrs/attrs/commit/a572c3a4c558a8b9b48cf989fcd956ab1a279439) | 2026-03-14 | 40 | – | – | MISS |
