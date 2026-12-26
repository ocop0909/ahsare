# GitHub Actions · Deney kayıtları

[English](README.md) · [Türkçe](README_TR.md) · [Protocol](PROTOCOL.md) · [Case list](CASES.md)

| Stage / Aşama | Branch / Dal | Evidence / Kayıt |
|---|---|---|
| NetworkX environment | `blind/controls` | [Original](https://github.com/ocop0909/ahsare/actions/runs/51951646020) · [Per-version backend settings](https://github.com/ocop0909/ahsare/actions/runs/51951920147) |
| NetworkX paired search | `blind/repair` | [Rules and model](https://github.com/ocop0909/ahsare/actions/runs/51952080166) |
| Packaging + More Itertools | `blind/extra-controls`, `blind/extra-repair` | [Controls](https://github.com/ocop0909/ahsare/actions/runs/51952329675) · [Search](https://github.com/ocop0909/ahsare/actions/runs/51952329925) |
| Interrupted iterator | `blind/extra-retry` | [One case with a memory limit](https://github.com/ocop0909/ahsare/actions/runs/51952711500) |
| Context rules | `blind/context`, `blind/extra-context` | [NetworkX](https://github.com/ocop0909/ahsare/actions/runs/51952961235) · [Other two](https://github.com/ocop0909/ahsare/actions/runs/51952961109) |
| Shared exception imports | `blind/exception`, `blind/extra-exception` | [NetworkX](https://github.com/ocop0909/ahsare/actions/runs/51953530409) · [Other two](https://github.com/ocop0909/ahsare/actions/runs/51953530602) |
| Three additional projects | `blind/transfer` | [Incompatible test environment](https://github.com/ocop0909/ahsare/actions/runs/51953121671) · [Complete rerun](https://github.com/ocop0909/ahsare/actions/runs/51953290691) |
| Extra inputs | `blind/compare` | [Old, candidate and original fix](https://github.com/ocop0909/ahsare/actions/runs/51953431225) |
| Two selected cases | `blind/proof` | [Fresh downloads and separate grader](https://github.com/ocop0909/ahsare/actions/runs/51953921844) |
| 2026 | `blind/year` | [27 changes](https://github.com/ocop0909/ahsare/actions/runs/51954922762) |
| 2026 extra inputs | `blind/year-check` | [Two more behavioral comparisons](https://github.com/ocop0909/ahsare/actions/runs/51956230890) |
| Five selected cases | `blind/five` | [Mismatched dependency profile](https://github.com/ocop0909/ahsare/actions/runs/51956360501) · [Original dependencies](https://github.com/ocop0909/ahsare/actions/runs/51956488650) |

Save artifacts fresh-0 through fresh-8 from the 2026 run to folders 0 through 8 in DIR. Run `python3 bench/blind/fresh_table.py DIR` to collect the data. The first five-case replay used the older image for every task. The 2026 cases need the same dependency profile used in their initial trial. The solver is unchanged.

2026 çalışmasındaki fresh-0 ile fresh-8 arasındaki çıktıları DIR altında 0 ile 8 arasında numaralanmış klasörlere alın. `python3 bench/blind/fresh_table.py DIR` verileri birleştirir. İlk beşli tekrarda her görev için eski ortamı kullandık. 2026 görevlerinde ilk sınamadaki bağımlılıkları geri yükledik. Çözücü değişmedi.

## English

The first configuration hardcoded a newer NetworkX backend name. We repeated all ten controls with the checkout's own metadata and pandas. Two additional-project jobs stopped in the final case of shard zero when the old code eagerly consumed an infinite input. We kept both completed rows in each shard and appended only the interrupted case from a memory-bounded retry. Python now has a 768 MiB address-space limit on More Itertools. The transfer rerun used pytest 7 for historical hooks, treating an edit that broke imports as a failed candidate. All earlier valid and invalid outcomes remain visible in the linked runs. Counts refer to completed trial transcripts. They exclude setup retries, downloads, our development work and wall time for running the entire suite.

The [workflow](../../.github/workflows/blind.yml) uses Linux runners, Python 3.12.10 in the [test container](Dockerfile), the digest-checked field preview CLI, llama.cpp b6500 and Qwen2.5-Coder-3B-Instruct Q4_K_M on CPU. The model uses seed 117, greedy decoding, no prompt cache and up to 128 output tokens per attempt. It can select a traced row by number, so it need not repeat the original line. A candidate may be invalid because it is unchanged, malformed, too long or fails Python parsing. The logs do not distinguish these reasons. Each test run uses an isolated, unprivileged container with networking disabled. We ran default pytest discovery on networkx or tests, including the updated test file. Slow opt-in tests and optional dependencies outside that profile are not covered. The summary checks counts, not equivalence of individual test IDs.

For full reruns use fresh branches in a fork with Actions enabled. The model jobs download weights and use five shards each. Save the contents of artifacts nx-0 through nx-4 in folders numbered 0 through 4 under a directory per run. Use `python3 bench/blind/collect.py NETWORKX_DIR EXTRA_DIR` for each of controls, trial, context and exception. Use `python3 bench/blind/collect.py transfer DIR result.jsonl` for the transfer trial and substitute control.jsonl or context.jsonl for its companion files. The [saved data](results/) contains IDs, outcomes and hashes without model-generated source. The program and test suite versions can influence results.

## Türkçe

İlk kurulumda yeni bir NetworkX sürümündeki eklenti adını sabit kullanmıştık. Her sürümün kendi ayarını okuyarak ve pandas ekleyerek on kontrolü yeniden yaptık. Ek projelerde sıfır numaralı grubun son görevinde eski kod sonsuz girdiyi belleğe almaya çalışınca iki çalışma durdu. İki tamamlanmış satırı koruduk ve yalnızca yarım kalan kaydı sınırlı bellekle tekrarladık. More Itertools için Python adres alanını 768 MiB ile sınırladık. Diğer üç projeyi eski test arabirimleri için pytest 7 ile tekrarladık. Bir değişiklik modül yüklemeyi bozuyorsa denemeyi başarısız saydık. Önceki çalışmaların bağlantıları tabloda yer alıyor. Sayılar tamamlanmış deney kayıtlarını kapsıyor. Kurulum tekrarları, indirmeler, geliştirme çalışması ve tüm test takımını çalıştırma süresi dahil değil.

[İş akışı](../../.github/workflows/blind.yml) Linux üzerinde [test ortamında](Dockerfile) Python 3.12.10, dosya özeti doğrulanmış ön sürüm, llama.cpp b6500 ve işlemci üzerinde Qwen2.5-Coder-3B-Instruct Q4_K_M kullanıyor. Modelde tohum 117, sıcaklık sıfır ve çıktı sınırı 128 token. İstem önbelleği kapalı. Model eski satırı yeniden yazmadan sıra numarasıyla seçim yapabiliyor. Değişiklik yapmayan, biçimi yanlış, fazla uzun veya Python ayrıştırmasından geçmeyen yanıtlar geçersiz sayılıyor. Kayıtlar bu nedenleri ayrı ayrı tutmuyor. Her test yeni, yetkileri sınırlı ve ağ erişimi kapalı bir ortamda çalışıyor. Güncellenmiş test dahil networkx veya tests altında varsayılan pytest taramasını çalıştırdık. Özel olarak açılan yavaş testler ve kurulumda bulunmayan ek bağımlılıklar kapsam dışında. Özet test sayılarını karşılaştırıyor. Her bir test kimliğinin aynı olduğunu denetlemiyor.

Tam tekrar için GitHub Actions açık bir depo kopyasında tabloda belirtilen yeni dalları kullanın. Model işleri ağırlıkları indirir ve beş grup çalıştırır. nx-0 ile nx-4 arasındaki çıktıları her iş için 0 ile 4 arasında numaralanmış klasörlere kaydedin. İlk grupları `python3 bench/blind/collect.py NETWORKX_DIR EXTRA_DIR` ile birleştirin. Son üç proje için `python3 bench/blind/collect.py transfer DIR result.jsonl` kullanın. Diğer iki çıktı için dosya adını control.jsonl veya context.jsonl olarak değiştirin. [Kayıtlar](results/) görev kimliklerini, sonuçları ve dosya özetlerini içeriyor. Program ve test sürümleri sonuçları etkileyebilir.
