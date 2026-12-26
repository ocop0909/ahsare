# Finding a file from a failing test · Başarısız testten hedef dosyaya

[English](#english) · [Türkçe](#türkçe) · [All 82 cases / 82 kaydın tamamı](CASES.md) · [Locator / Dosya bulma aracı](../../docs/GUARDED_EDITS.md#find-the-file--dosyayı-bulma) · [Protocol / Protokol](PROTOCOL.md) · [Totals / Toplamlar](results/summary.json)

| Same 30 cases / Aynı 30 görev | File first / İlk dosya | Top 5 / İlk 5 | Passed / Geçti | Calls / Çağrı | Local tries / Yerel deneme | Model tokens / Model tokenı |
|---|---:|---:|---:|---:|---:|---:|
| Frozen wide / İlk geniş | 11 | 24 | 0 | 29 | 0 | 26,011 |
| Frozen lean / İlk dar | 11 | 24 | 0 | 29 | 148 | 13,199 |
| Revised on known cases / Bilinen görevlerde güncel | 21 | 25 | 5 | 25 | 306 | 12,537 |

## English

On first exposure to 30 historical bugs in five Python projects, both budgets scored **0/30**. After inspecting diagnostics and early results we revised the policy and reran the same 30. It located the correct file first for **21/30** and passed **5/30**. All five came from local rules. None of the 25 fallback model requests solved another task. The new run used 51.8% fewer model tokens than wide and 5.0% fewer than lean. Local search more than doubled from 148 to 306 attempts. Model usage alone cannot establish total cost savings.

### Inputs and scope

We chose historical Python regressions from public repositories new to Ahsare's field, blind, live and transfer trials. Pretraining exposure is unknown. The repository and a reproducing test module are given. We measure finding a source file and repairing code when a test exists. The test can reveal names and expected behavior. We did not measure understanding issue descriptions or writing regression tests.

We [froze the initial policy](https://github.com/ocop0909/ahsare/commit/d6cf2d9) before reviewing candidate changes. From recent histories up to 850 commits deep we screened commit subjects and diff statistics for non-security bug fixes with one changed Python source and one Python test module. The source change had at most nine lines added plus deleted. Selection by subject was manual. We [fixed 82 candidates](cases.json) across eight repositories before running controls. Results are specific to small changes and these projects.

In an isolated checkout the runner overlays the upstream test file on the original code. The old version must fail the test and the upstream fix must pass both the module and the project's test directory. Our initial environment qualified 23. After installing a missing command entry point, providing a placeholder for a generated version module and correcting collection of a unittest suite container, we reran all 82. The final environment qualified 36. Other records include missing dependencies, unrelated suite failures and examples that already passed. We retained both [initial](results/control.jsonl) and [final](results/checked.jsonl) controls. None from PrettyTable, pyparsing or Toolz qualified. The [first 30](selected.json) in manifest order came from Marshmallow (9), sqlparse (8), Python-Markdown (7), python-dotenv (4) and Pyflakes (2).

### Procedure and results

* Python records executed lines, failures, passing tests and exception frames. [Ahsare](../../examples/ai/find_fault.ahs) scores the lines. Python sorts those scores across files. The first file is the only one eligible for edits. The solver receives no reference patch, target path, commit message or reference line. The grader looks up the upstream file after search. An absent prediction counts as a miss.
* [Wide and lean](results/trials.jsonl) use the same initial ranking. The wide budget takes up to 3,400 source characters around the top 16 lines plus a test excerpt. The lean budget takes up to 1,100 around seven lines and tries up to 16 local proposals first. Each can make one Qwen2.5-Coder-7B-Instruct Q4_K_M call, seed 117, temperature zero, 192 output tokens maximum, prompt cache off. We record server input and output usage on all calls, including failures. Local attempts take CPU time. The token figures exclude environment setup, benchmark development, running tests and other infrastructure costs.
* The first candidate passing the failing nodes and then the test module ends search. Success requires matching the upstream file path, module outcome and project suite counts including skips. We check byte identity separately. Python runs only the test directory in an offline Docker container, with project-specific pytest addopts cleared and third-party plugin autoload disabled. No patch was proposed upstream.
* Of 30 first choices, 11 matched. The top five included the right file in 24 cases. One case had no trace. Wide used 26,011 model tokens and lean used 13,199, down 49.3%. Each made 29 calls. The lean arm tried 148 local edits. Both scored **0/30**. Wide selected one wrong file and lean selected three. These changes stripped whitespace in a Markdown test helper. The suite could pass while the feature was still broken. Our path check rejected them.
* [Exploratory rules](results/explore.jsonl) were informed by the diagnostic categories after controls. They passed two Marshmallow cases with no model requests during search. The [timestamp fix](https://github.com/marshmallow-code/marshmallow/commit/020756edf239727e62c210e7f8d470c5e4efa51f) matched upstream byte for byte. For [NaN in a time interval](https://github.com/marshmallow-code/marshmallow/commit/7dff08fcb7fb40d2772728bb8d8a76b5beff3200) upstream also included two comments. Both fixes extend an existing exception handler. In a separate [routing simulation](route.py) we counted the recorded lean calls only when recovery found no passing module. It scored 2/30 at a simulated 12,342 tokens. The revised run in the table made its own calls.
* [The revised policy](improved.py) excludes common test helper names and test directories, uses [module-name evidence](../../examples/ai/rank_module.ahs) and tries recovery before other edits under the same 16-proposal local cap. Without usable coverage it can select a unique matching module by name. We used the control diagnostics, the earlier file choices and partial trial results when developing it. The [retest](results/improved.jsonl) uses known cases. The last six are outside the paired trial. No independent generalization rate can be inferred.

## Türkçe

Beş yeni Python projesindeki 30 tarihsel hatanın ilk sınamasında iki yöntem de **0/30** yaptı. Tanı kayıtlarını ve ilk sonuçları inceleyip yöntemi güncelledik. Aynı 30 görevin tekrarında doğru dosyayı ilk sırada **21/30** kez seçti ve **5/30** görevi geçti. Beşini de yerel kurallar çözdü. Modele giden 25 görevde başarılı onarım çıkmadı. Model tokenı geniş yönteme göre %51,8, dar yönteme göre %5,0 azaldı. Yerel deneme sayısı 148’den 306’ya yükseldi. Toplam işlem maliyetindeki değişimi yalnızca model tokenıyla belirleyemeyiz.

### Girdiler ve kapsam

Ahsare’nin önceki saha deneylerinde sınanmayan açık kaynak Python depolarındaki tarihsel hataları seçtik. Modelin eğitiminde bu kodları görüp görmediği bilinmiyor. Çözücüye eski sürümle birlikte hatayı gösteren test dosyası verildi. Test hazırken kaynak dosyayı bulmayı ve kodu onarmayı ölçtük. Test, adlar ve beklenen davranış hakkında ipucu verebilir. Hata metninden kendi testini yazma becerisini ölçmedik.

Aday değişiklikleri incelemeden önce ilk kuralları sabitledik. Depo başına en fazla 850 kaydın başlıklarını ve değişiklik boyutlarını taradık. Güvenlik konularını dışarıda bıraktık. Bir Python kaynak dosyasıyla bir test dosyasının değiştiği küçük düzeltmeleri başlıklarından elle seçtik. Kaynakta eklenen ve silinen satırların toplamı en fazla dokuzdu. Kontroller başlamadan önce sekiz depodan 82 adayı sabitledik.

Yalıtılmış kopyaya geliştiricinin test dosyasını koyduk. Özgün kodun bu testte kalmasını, geliştiricinin düzeltmesinin hem test dosyasını hem proje testlerini geçmesini şart koştuk. İlk ortamda 23 kayıt uygundu. Eksik komut satırı girişini ekledik, üretilen sürüm modülü için geçici değer sağladık ve unittest test grubunun toplanmasını düzelttik. 82 kaydın tamamını yeniden denedik. Son ortamda 36 kayıt uygundu. Eksik bağımlılıklar, ilgisiz test hataları ve zaten geçen örnekler de kayda alındı. PrettyTable, pyparsing ve Toolz’dan uygun kayıt çıkmadı. Sabit sıradaki ilk 30 hata Marshmallow (9), sqlparse (8), Python-Markdown (7), python-dotenv (4) ve Pyflakes (2) projelerindendi.

### Yöntem ve sonuçlar

* Python yürütülen satırları, geçen ve kalan testleri, istisna izlerini kaydetti. Ahsare satırları puanladı. Python bu puanlara göre dosyaları sıraladı. Yalnızca ilk dosyada değişiklik denendi. Hedef dosya, düzeltme, ileti ve doğru satır çözücüye verilmedi. Dosya bulunamaması başarısızlık sayıldı.
* Geniş yöntem en yüksek puanlı 16 satırın çevresinden en fazla 3.400 kaynak karakteri ve bir test alıntısı kullandı. Dar yöntem yedi satırın çevresinden en fazla 1.100 karakter aldı ve önce en fazla 16 yerel öneriyi sınadı. İki yöntem de aynı dosya sıralamasını ve en fazla bir model çağrısını kullandı. Qwen2.5-Coder-7B-Instruct Q4_K_M, 117 tohumu, sıfır sıcaklık, kapalı istem önbelleği ve 192 çıktı tokenı sınırıyla çalıştı. Başarısız çağrılar dahil sunucunun bildirdiği tüm girdi ve çıktılar sayıldı. Yerel denemeler işlemci kullanır. Test yazma, altyapı ve çalıştırma maliyetleri model tokenlarının dışındadır.
* Önce başarısız testleri ardından test dosyasını geçen ilk öneride arama durdu. Başarı için dosya yolunun, test dosyası sonucunun ve atlananlar dahil proje test sayılarının geliştiricinin düzeltmesiyle uyuşması gerekti. Bayt eşitliği ayrıca ölçüldü. Projenin test dizini ağ erişimi kapalı Docker içinde çalıştı. Projeye özgü pytest ek seçenekleri ve otomatik eklenti yükleme devre dışıydı. Projelere yama göndermedik.
* İlk 30 görevde doğru dosya 11 defa ilk sırada, 24 defa ilk beşte çıktı. Bir görevde iz yoktu. Geniş yöntem 26.011, dar yöntem 13.199 model tokenı harcadı. Tüketim %49,3 düştü. İki yöntem de 29 kez modeli çağırdı. Dar yöntem 148 yerel öneri denedi. İkisi de **0/30** yaptı. Geniş yöntemde bir, dar yöntemde üç yama Markdown test yardımcısında boşlukları silerek testleri geçirdi. Dosya denetimi bunları eledi.
* Kontrol sonuçlarından sonra geliştirdiğimiz ek kurallar iki Marshmallow hatasını model çağırmadan çözdü. Zaman damgası düzeltmesi özgün dosyayla bayt bayt aynıydı. Zaman aralığında NaN için geliştiricinin dosyasında ayrıca iki yorum satırı vardı. İki düzeltme de var olan istisna işleyicisini genişletti. Ayrı bir benzetimde ek kurallar test dosyasını geçen öneri bulamazsa dar yöntemin kayıtlı çağrılarını saydık. Sonuç 12.342 token ve 2/30 oldu. Tablodaki güncel yöntem kendi çağrılarını yaptı.
* Güncel yöntem yaygın test yardımcısı adlarını ve test dizinlerini dışlar, modül adlarını puanlar ve 16 yerel deneme içinde önce ek kuralları kullanır. İz yoksa test adıyla eşleşen tek modülü seçebilir. Geliştirmede kontrol sonuçlarını, ilk dosya seçimlerini ve ilk karşılaştırmanın kısmi sonuçlarını gördük. Tekrar ölçümü bilinen örneklerdedir. Son altı kayıt ilk karşılaştırmaya dahil değildir. Yeni projelerdeki başarı oranı henüz bilinmiyor.

## Patch review · Yama denetimi

| Change / Değişiklik | Mechanism / Yöntem | Project tests / Proje testleri | Comparison / Karşılaştırma |
|---|---|---|---|
| [Marshmallow 020756e](https://github.com/marshmallow-code/marshmallow/commit/020756edf239727e62c210e7f8d470c5e4efa51f) | Handle timestamp overflow / Zaman damgası taşmasını yakala | 1,198 passed | Same bytes / Aynı baytlar |
| [sqlparse 111b35c](https://github.com/andialbrecht/sqlparse/commit/111b35cffcfe44b16fbdd27507f165bafd52a2a1) | Compare AS without case sensitivity / AS karşılaştırmasında harf farkını kaldır | 489 passed, 2 skipped | Same bytes / Aynı baytlar |
| [python-dotenv f215c02](https://github.com/theskumar/python-dotenv/commit/f215c0274dc4c310e5ca5feb4c6bddade25ece21) | Keep empty values / Boş değeri koru | 257 passed | Separate inputs / Ek girdiler |
| [Marshmallow 5761bea](https://github.com/marshmallow-code/marshmallow/commit/5761beab3985d654d712f9326e08bfb2e2ec9c4c) | Keep an empty data key / Boş anahtarı koru | 1,192 passed | Same syntax tree / Aynı sözdizimi ağacı |
| [Marshmallow 7dff08f](https://github.com/marshmallow-code/marshmallow/commit/7dff08fcb7fb40d2772728bb8d8a76b5beff3200) | Handle NaN / NaN hatasını yakala | 1,190 passed | Same syntax tree / Aynı sözdizimi ağacı |

On a [fresh replay](results/replay.jsonl), we rebuilt the selected files, checked hashes and reran module and suite checks. Four of the revised first 30 repairs matched upstream Python syntax trees including two exact files. We compared the fifth with upstream on 48 [additional inputs](witness.py) for python-dotenv. The original CLI differed on 12. The proposed repair matched the exit code and output on all 48. This finite check leaves untested behavior open.

Across **all 36** revised tasks, the locator ranked 25 correct files first. The solver made 30 calls using 15,272 model tokens, plus 373 local attempts. Six patches met the original suite criterion. One on [Python-Markdown](https://github.com/Python-Markdown/markdown/commit/a63e6f3416f2e4fc7c2d5edb2768ceed9218df20) passed 978 tests with 130 skips but returned the wrong answer for two AtomicString values in seven additional checks. This candidate changed a helper contract and was rejected. **Five of 36 survived review**, all in the first 30. The post-trial probes were written after inspecting the candidates. Both suite results and the stricter review count are retained. Across all model runs, wide, lean and revised together used 54,482 tokens. The simulated route adds no model calls.

[Temiz kopyalarda](results/replay.jsonl) seçilen dosyaları yeniden ürettik, özet değerlerini karşılaştırdık ve testleri tekrarladık. İlk 30 görevdeki beş onarımdan dördü geliştiricinin Python sözdizimi ağacıyla eşleşti. Bu dördün ikisi bayt bayt aynıydı. Beşinci onarım için python-dotenv komutunu [48 ek girdide](witness.py) karşılaştırdık. Hatalı sürüm 12 girdide farklı sonuç veriyordu. Onarımın çıkış kodu ve çıktısı 48 girdinin tamamında geliştiricinin çözümüyle eşleşti. Sınanmayan davranışlar için garanti veremeyiz.

**36 görevin tamamında** güncel yöntem 25 dosyayı ilk sırada buldu. 373 yerel deneme ve 30 model çağrısı yapıldı, 15.272 model tokenı harcandı. Altı yama ilk test ölçütünü sağladı. Python-Markdown’daki bir yama 978 testi geçti, 130 test atlandı. Yedi ek girdiden iki AtomicString değerinde yardımcı işlevin davranışını bozduğu için bu yamayı eledik. **İnceleme sonunda 36 görevden beşi geçti.** Beşi de ilk 30 içindeydi. Ek kontrolleri önerileri gördükten sonra yazdık. İlk puan ve inceleme sonrası sonuç ayrı ayrı kaydedildi. Geniş, dar ve güncel yöntemlerin bütün çağrıları toplam 54.482 token tüketti. Benzetim ek model çağrısı yapmadı.

## Evidence · Kanıtlar

[Initial controls](https://github.com/ocop0909/ahsare/actions/runs/51971357050) · [Final controls](https://github.com/ocop0909/ahsare/actions/runs/51971598143) · [Paired / İlk sınama](https://github.com/ocop0909/ahsare/actions/runs/51972091059) · [Exploration / Ek kurallar](https://github.com/ocop0909/ahsare/actions/runs/51972336158) · [Revised / Güncel](https://github.com/ocop0909/ahsare/actions/runs/51973445211) · [Replay / Tekrar](https://github.com/ocop0909/ahsare/actions/runs/51974642390)

The [GitHub workflow](../../.github/workflows/wild.yml) pins model and runner downloads. To check the saved accounting and table without running third-party projects, use the commands below.

[GitHub iş akışı](../../.github/workflows/wild.yml) model ve çalıştırıcı indirmelerinin özetlerini doğrular. Kayıtları ve tabloyu üçüncü taraf projelerini çalıştırmadan denetlemek için aşağıdaki komutları kullanın.

```sh
python3 bench/wild/test_report.py
python3 bench/wild/final_report.py | diff -u bench/wild/results/summary.json -
python3 bench/wild/table.py | diff -u bench/wild/CASES.md -
python3 bench/wild/verify_replay.py
```
