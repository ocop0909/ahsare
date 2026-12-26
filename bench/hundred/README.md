# 100 bugs · 100 hata

[English](#english) · [Türkçe](#türkçe) · [Try Rescue / Rescue dene](../../docs/RESCUE.md) · [Cases / Görevler](CASES.md) · [Data / Veriler](results/summary.json) · [Protocol / Yöntem](PROTOCOL.md)

| Measure / Ölçüm | Field Preview 4 | Rescue + Qwen |
|---|---:|---:|
| First file / İlk dosya | 86 | 86 |
| First two / İlk iki | 92 | 92 |
| Top five / İlk beş | 98 | 98 |
| No ranking / Sıralama yok | 0 | 0 |
| Second file tried / İkinci dosya denendi | 0 | 55 |
| Second file passed / İkinci dosya geçti | 0 | 0 |
| Module passed and selected / Dosya testini geçip seçildi | 5 | 6 |
| Right path and matching tests / Doğru yol ve eşleşen testler | 4 | 5 |
| Of these, local / Bunlardan yerel | 2 | 2 |
| Reproduced / Tekrarlandı | 4 | 5 |
| Same bytes / Aynı baytlar | 2 | 4 |
| Same Python AST / Aynı Python söz dizimi ağacı | 2 | 4 |
| Extra review / Ek denetim | 2 | 4 |
| Local proposals tested / Sınanan yerel öneri | 947 | 1223 |
| Model calls / Model çağrısı | 97 | 97 |
| Input tokens / Girdi tokenı | 42684 | 30799 |
| Output tokens / Çıktı tokenı | 7112 | 6554 |
| All tokens / Tüm tokenlar | 49796 | 37353 |
| Search seconds, summed / Toplam arama saniyesi | 4779.2 | 4024.06 |

| Project / Proje | n | Preview 4 passed / geçti | Rescue passed / geçti |
|---|---:|---:|---:|
| Suor/funcy | 14 | 1 | 2 |
| Textualize/rich | 5 | 0 | 0 |
| dgilland/pydash | 36 | 2 | 1 |
| lepture/mistune | 12 | 0 | 0 |
| msiemens/tinydb | 12 | 0 | 1 |
| python-semver/python-semver | 11 | 1 | 1 |
| tkem/cachetools | 10 | 0 | 0 |

## English

The old policy passed 4/100. Rescue with optional Qwen passed 5/100. It gained 2 cases and lost 1. Token usage fell 25.0% including failed answers. This measures tokens spent on these tasks. The local tool ships without a model. Search time sums runner seconds through selection and excludes compilation, setup, the final suite and replay. Runner loads vary.

We screened public historical Python fixes by commit subject and change size. We required one changed source file with at most 18 added plus removed lines and one changed test module. The projects had no scored cases in the previous trials. Training exposure is unknown. Of [182 fixed candidates](cases.json), [143 qualified](results/control.jsonl). On the original version with the upstream test module overlaid, that module must fail. With the upstream source fix applied, both the module and project test directory must pass. We took the [first 100](selected.json) in manifest order. The sample clusters by project and covers small fixes with reproducing tests. It cannot estimate success on arbitrary issues.

* Each solver gets old source and the reproducing test module, which may contain useful names and examples. The grader withholds the source target, fix and commit message. [Field Preview 4](../wild/improved.py) is unchanged. We developed [Rescue](assist.py) separately and froze it before inspecting repair results. The two policies share [Ahsare line ranking](../../examples/ai/find_fault.ahs) and module scores. A second file can be edited without getting credit for ranking it first.
* Up to 16 local attempts per bug. Rescue first tries [additional Ahsare rules](../../examples/ai/rescue.ahs), reserves four slots for a second file when needed and blocks direct constant Boolean return flips. It rejects a provisional edit on a changed observed return or observation failure. It blocked 6 proposals before testing and vetoed 0 after the module. Both stop at the first accepted module result, then run the test directory once.
* Both can request Qwen2.5-Coder-7B-Instruct Q4_K_M once per unresolved ranked case, seed 117, temperature zero, no prompt cache. Baseline budgets are 1,100 source characters, 630 test characters, 240 error characters and 192 output tokens. Rescue uses 510, 300, 140 and 128 respectively. Counts come from server usage. Local checks still consume CPU. The measurement cannot isolate the effect of any single change.
* A pass requires the upstream path and matching module and project counts including skips. We rebuilt selected patches with no model, checked edit digests and repeated both tests. Review additionally requires no observed regression and either identical Python syntax trees or a distinguishing neighbor test that agrees with upstream on every comparable input. For eligible top-level functions the offline audit perturbs simple arguments and keeps only repeatable comparisons across old code, upstream and proposal. It compared 53 and 53 neighboring inputs, with 0 and 0 disagreements. No shared calls means no evidence from that check. These checks cannot prove equivalence.

The four byte-identical Rescue results were SemVer 19, TinyDB 45, Funcy 76 and Funcy 94. PyDash 82 passed the suites in both runs. Its 53 neighboring inputs gave the same result even with the original bug, so it remains unconfirmed. The second-file search tried 55 cases and delivered zero extra passes. A change of one pass in 100 does not establish a general improvement in accuracy.

## Türkçe

Önceki yöntem 4/100, gerektiğinde Qwen çağıran Rescue 5/100 sonuç aldı. Yeni yöntemin kazandığı görev sayısı 2, kaybettiği 1. Hatalı yanıtlar dahil model tokenları %25,0 azaldı. Bu oran yalnızca bu görevlerdeki model kullanımını ölçer. Kullanıcı paketi model çağırmaz. Arama süresi seçim anına kadar tüm koşuculardaki saniyelerin toplamıdır. Derleme, kurulum, son proje testleri ve tekrarlar hariçtir. Koşucuların yükü değişir.

Açık Python projelerinin geçmişinde hata düzeltmelerini kayıt başlığı ve değişim boyutuyla taradık. Tek kaynak dosyasında eklenen ve silinen toplam satır sayısı en çok 18 olmalıydı. Tek test dosyası değişmiş olmalıydı. Projeler önceki sınamalarda puanlanmamıştı. Modelin eğitiminde görüp görmediğini bilmiyoruz. [182 adaydan](cases.json) [143'ü uygun çıktı](results/control.jsonl). Özgün test dosyası eski kaynakta hata vermeli, geliştiricinin düzeltmesiyle hem dosya hem proje test dizini geçmeliydi. Kayıt sırasındaki [ilk 100'ü](selected.json) aldık. Örneklem bazı projelerde yoğunlaşıyor ve hatayı gösterebilen testi olan küçük düzeltmelerle sınırlı.

* Çözücüye eski kod ve hatayı gösteren test dosyası verildi. Test ipucu içerebilir. Hedef kaynak yolu, yama ve kayıt iletisi saklandı. [Field Preview 4](../wild/improved.py) aynı kaldı. [Rescue](assist.py) ayrı geliştirildi ve onarım sonuçları incelenmeden sabitlendi. İkisi de [Ahsare satır sıralamasını](../../examples/ai/find_fault.ahs) ve modül puanlarını kullanıyor. İkinci dosyada bulunan çözüm ilk seçim puanına katılmadı.
* Hata başına en çok 16 yerel deneme var. Rescue [ek Ahsare kurallarını](../../examples/ai/rescue.ahs) dener. Gerekirse ikinci dosyaya dört hak ayırır. Sabit mantıksal dönüşü tersine çeviren düzenlemeleri engeller. Gözlenen dönüş değişirse veya gözlem çalışmazsa öneriyi eler. Sınama öncesi 6 öneri, dosya testlerinden sonra 0 öneri elendi. İlk kabulden sonra proje testleri bir kez çalışır.
* Sıralama varsa ve yerel çözüm yoksa iki yöntem de en çok bir Qwen2.5-Coder-7B-Instruct Q4_K_M çağrısı yapabilir. Tohum 117, sıcaklık sıfır, istek önbelleği kapalı. Eski yöntemde kaynak, test ve hata sınırları 1.100, 630, 240 karakter ve yanıt 192 token. Rescue için sırayla 510, 300, 140 karakter ve 128 token. Sayılar model sunucusundan alındı. Yerel denemeler işlemci kullanır. Değişikliklerin tek tek etkisini bu ölçümden çıkaramayız.
* Başarı için özgün kaynak yolu ve atlananlar dahil dosya ve proje test sayıları eşleşmeli. Seçilen yamaları modelsiz yeniden oluşturduk, düzenleme özetlerini ve testleri tekrarladık. Ek denetim, gözlenen davranışın korunmasını ve özgün düzeltmeyle aynı Python söz dizimi ağacını veya eski davranışı ayırt edip tüm karşılaştırmalarda özgün düzeltmeyle uyuşan komşu örnekleri gerektirir. Uygun üst düzey işlevlerde basit girdileri değiştirip yalnızca üç sürümde de tekrarlanabilen sonuçları karşılaştırdık. Sırasıyla 53 ve 53 komşu girdi karşılaştırıldı, 0 ve 0 uyuşmazlık çıktı. Ortak çağrı yoksa o denetimden kanıt yoktur. Bu işlemler eşdeğerliği ispatlamaz.

Rescue, 19 numaralı SemVer, 45 numaralı TinyDB ve 76 ile 94 numaralı Funcy görevlerinde özgün dosyayı bayt bayt üretti. PyDash 82 iki yöntemde de testleri geçti. Ek 53 girdide eski hatalı sürüm de aynı sonucu verdiği için bu yamayı doğrulanmış saymadık. İkinci dosya araması 55 görevde denendi ve ek başarı getirmedi. 100 görevde bir ek başarı genel bir doğruluk artışını kanıtlamaz.

[Controls / Kontroller](https://github.com/ocop0909/ahsare/actions/runs/51980423753) · [Preview 4](https://github.com/ocop0909/ahsare/actions/runs/51980762684) · [Rescue](https://github.com/ocop0909/ahsare/actions/runs/51981119310) · [Replay / Tekrar](https://github.com/ocop0909/ahsare/actions/runs/51983395492) · [Scoring / Puanlama](measure.py)

## Local rules after review · İnceleme sonrası yerel kurallar

The [Linux kit](../../docs/RESCUE.md) tries five [additional rules](../../examples/ai/recipes.ahs) first. We wrote these after inspecting the reference changes. In a separate [model-free trial](results/recipes.jsonl) of those five rules alone, six of the original 100 cases produced an edit. Five reproduced the exact upstream file and passed the project tests. The remaining 43 eligible PyDash cases had no matching edit. This demonstrates reuse on known fixes. It does not show generalization. The combined kit was smoke-tested separately on [GitHub](https://github.com/ocop0909/ahsare/actions/runs/51983684186). The paired scores above refer to the earlier policies.

[Linux paketi](../../docs/RESCUE.md) önce beş [ek kuralı](../../examples/ai/recipes.ahs) dener. Bunları özgün değişiklikleri gördükten sonra yazdık. Yalnızca bu kuralları [modelsiz sınadığımızda](results/recipes.jsonl) bilinen 100 görevin altısında öneri çıktı. Beşinde özgün dosya birebir üretildi ve proje testleri geçti. Kalan 43 uygun PyDash görevinde eşleşme bulunamadı. Bilinen düzeltmeleri tekrar üretebildik. Yeni hatalara genelleme henüz gösterilemedi. Birleşik paket [GitHub'da](https://github.com/ocop0909/ahsare/actions/runs/51983684186) ayrıca sınandı. Üstteki karşılaştırma daha önceki yöntemlere aittir.

| Case / Görev | Local edit | Yerel düzenleme |
|---|---|---|
| 35 | Remove a duplicate argument in a conditional call | Koşullu çağrıda yinelenen argümanı düzelt |
| 45 | Test key membership when updating an entry | Kaydı güncellerken anahtarın varlığını denetle |
| 76 | Forward a keyword-only option | Adlandırılmış seçeneği sonraki çağrıya aktar |
| 82 | Pass the iterable without testing its truth value | Diziyi doğruluk değerine bakmadan aktar |
| 94 | Call a method on the instance after a type check | Tip denetiminden sonra metodu örnek üzerinden çağır |

### Verify records · Kayıtları doğrula

From the checkout root, recompute scores without model calls. Depo kökünden model çağırmadan puanları yeniden hesaplayın.

```sh
export PYTHONPATH="$PWD/bench/wild"
python3 bench/hundred/test_measure.py
python3 bench/hundred/measure.py > bench/hundred/CASES.md
python3 bench/hundred/check_recipes.py
```
