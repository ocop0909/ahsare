# Guarded repairs on six public reports · Altı gerçek hata kaydında denetimli onarım

[English](#english) · [Türkçe](#türkçe) · [Tool / Araç](../../docs/GUARDED_EDITS.md) · [Protocol / Protokol](PROTOCOL.md) · [Records / Kayıtlar](results/trials.jsonl) · [Summary / Özet](results/summary.json)

| Report / Kayıt | Full / Tam | Compact / Kısa | Guarded / Denetimli |
|---|---:|---:|---:|
| [boltons #879](https://github.com/mahmoud/boltons/issues/879) | ✗ 2694 | ✗ 1691 | ✗ 1437 |
| [boltons #880](https://github.com/mahmoud/boltons/issues/880) | ✗ 534 | ✗ 530 | ✗ 468 |
| [dpath-python #215](https://github.com/dpath-maintainers/dpath-python/issues/215) | ✗ 1339 | ✗ 1103 | ✗ 913 |
| [dpath-python #224](https://github.com/dpath-maintainers/dpath-python/issues/224) | ✗ 2406 | ✗ 2091 | ✗ 1593 |
| [jmespath.py #380](https://github.com/jmespath/jmespath.py/issues/380) | ✗ 1120 | ✗ 1120 | ✓ 953 |
| [python-ftfy #241](https://github.com/rspeer/python-ftfy/issues/241) | ✗ 2549 | ✗ 2631 | ✗ 1969 |
| Passed / Başarı | 0 | 0 | 1 |
| Input / Girdi | 9900 | 8043 | 6718 |
| Output / Çıktı | 742 | 1123 | 615 |
| Total tokens / Toplam token | 10642 | 9166 | 7333 |
| Model calls / Çağrı | 11 | 11 | 11 |
| Syntax or indentation / Sözdizimi veya girinti | 6 | 6 | 2 |
| Identical replies / Aynı yanıt | 4 | 4 | 0 |
| Local proposals / Yerel öneri | 0 | 0 | 70 |
| Summed seconds / Toplam saniye | 880.2 | 822.99 | 661.06 |

## English

In six assisted Python repairs, guarded Ahsare edits passed **1/6** with **7,333 model tokens**. The earlier compact procedure passed 0/6 with 9,166 tokens and full functions passed 0/6 with 10,642. Guarded edits used 20.0% fewer model tokens than compact and 31.1% fewer than full functions, counting failed calls. We supplied the target function. The sample is too small to estimate general savings.

The only passing case was [JMESPath #380](https://github.com/jmespath/jmespath.py/issues/380). The compact baseline repeated a malformed edit of line 184. A guarded retry changed only the end calculation on line 185 and passed the extra checks plus 991 tests with one skip. None of the 70 initial local variants passed the reported examples. The guarded approach used fewer tokens on all six tasks, with the same 11 calls. Two proposals still failed syntax validation. On #215 both model answers matched a local proposal already tried. We charged the calls and skipped duplicate executions.

### What was tested

Four third-party Python projects were new to this Ahsare trial series. We chose six reproducible, non-security reports with a specific expected outcome and a relevant function. We did not randomly sample the issues. Exposure of the pretrained model to these public projects is unknown. A person or agent identifying the right function still has work to do. Each arm received that location. We measured the subsequent editing step.

The initial editing rules were [frozen before project selection](https://github.com/ocop0909/ahsare/commit/b368dea). The [cases and probes](https://github.com/ocop0909/ahsare/commit/f505865) preceded generation. The [model protocol and runner](https://github.com/ocop0909/ahsare/commit/f25982b) were finalized after selection. The first ftfy control lacked its console entry point. We supplied the entry point, then reran every control before scoring.

**Prompt disclosure.** The protocol called for avoiding target lines and solutions. We supplied no separate target line, reference patch or issue comments. The retained portions of reports still contain hints. For example, #241 gives a line number and identifies a missing argument, #380 suggests the end calculation and #215 includes one boundary example. The exact cuts and digests are in [cases.json](cases.json). The additional checks were withheld from the solver, though some inputs also appear in the report. Treat this as assisted repair with public information.

### Scoring

* Each arm starts from identical source bytes. The full view numbers the complete function. Compact uses the earlier Ahsare view. Guarded uses the same compact text. It first tries up to 32 local changes from [Ahsare rules](../../examples/ai/guarded_edit.ahs) on the reported example. The model receives allowed line addresses, Ahsare restores indentation, and Python checks syntax before any tests. Retry uses one unique fragment and a short error. Repeated patches are blocked.
* All arms use Qwen2.5-Coder-7B-Instruct Q4_K_M on GitHub CPU runners with llama.cpp b6500, seed 117, temperature 0, prompt caching off and up to two calls of 384 output tokens each. Per case the fixed order is guarded, compact, full. Token totals include the server's input and output usage on every call, including failures. They exclude test writing, locating functions, runner time and local computation. Seconds cover proposals and public checks, excluding setup, extra checks and suites.
* A first public pass ends search. An additional [probe](probes.py) and the existing [project tests](check.sh) must then pass with unchanged suite counts. The original code failed both probes in each case and passed its existing tests. The Docker grader runs without network access. No changes were sent upstream. Passing here establishes only the tested behaviors.
* Boltons #880 illustrates a false positive. All three proposals counted a soft miss before a callback returned successfully. The public example and 621 upstream tests passed. A callback raising an exception exposed the error. All three scored zero for this case.

## Türkçe

Altı Python hatasında denetimli Ahsare düzenlemeleri **7.333 model tokenıyla 1/6** başarı sağladı. Eski kısa yöntem 9.166 tokenla 0/6, tam işlevler 10.642 tokenla 0/6 yaptı. Başarısız çağrılar dahil denetimli yöntem kısa yönteme göre %20,0, tam işlevlere göre %31,1 daha az model tokenı kullandı. Hedef işlevi önceden verdik. Örneklem genel tasarrufu tahmin etmek için küçük.

Tek başarı [JMESPath #380](https://github.com/jmespath/jmespath.py/issues/380) oldu. Eski kısa yöntem 184. satırdaki bozuk öneriyi tekrarladı. Denetimli ikinci deneme 185. satırda yalnızca bitiş hesabını değiştirdi. Ek kontrollerle birlikte 991 test geçti, biri atlandı. İlk 70 yerel öneriden hiçbiri örneği geçemedi. Denetimli yöntem altı görevin her birinde daha az token harcadı. Her yöntem toplam 11 model çağrısı yaptı. Denetimli yöntemde iki öneri sözdizimi denetiminden geçemedi. #215 için iki yanıt da daha önce sınanmış yerel öneriyi üretti. Bu çağrıları saydık ve aynı yamayı yeniden çalıştırmadık.

### Nasıl sınadık

Bu Ahsare deney serisinde daha önce kullanılmayan dört Python projesinden altı açık hata seçtik. Yeniden üretilebilen, beklenen sonucu ve ilgili işlevi belirlenebilen kayıtlara baktık. Güvenlik konularını kapsam dışında tuttuk. Seçim rastgele yapılmadı. Modelin eğitiminde bu projeleri görüp görmediğini bilmiyoruz. Üç yönteme aynı hedef işlev verildi. Doğru işlevi bulmanın maliyeti bu ölçümün dışında.

İlk düzenleme kurallarını proje seçiminden önce sabitledik. Örnekleri ve ek testleri model çalışmadan önce yazdık. Model iletişim biçimini ve deney programını seçimden sonra tamamladık. İlk ftfy kontrolünde komut satırı giriş noktası eksikti. Giriş noktasını ekledikten sonra tüm kontrolleri yeniden çalıştırdık.

**İpuçları.** Protokolde hedef satırın ve çözümün verilmemesini amaçladık. Ayrı bir hedef satır, hazır yama veya yorum eklemedik. Kayıtların kullanılan bölümlerinde ipuçları kaldı. #241 satır numarasını ve eksik argümanı, #380 bitiş konumunun nasıl hesaplanacağını, #215 ise bir sınır örneğini içeriyor. Kesim noktaları ve özet değerleri [cases.json](cases.json) içinde. Ek testlerin kodu çözücüye verilmedi. Bazı girdiler hata metninde de geçiyor. Sonuçları bu yardımla değerlendirin.

### Puanlama

* Her yöntem aynı özgün baytlardan başladı. Tam görünüm işlevin tamamını, kısa görünüm Ahsare’nin seçtiği satırları kullandı. Denetimli yöntem aynı kısa görünümde önce en fazla 32 yerel değişikliği bildirilen örnekte denedi. Modelin seçebileceği satırlar sınırlandı. Ahsare girintiyi geri koydu, Python sözdizimini kontrol etti. İkinci istekte kısa hata ve satırda bir kez geçen tek parça kullanıldı. Yinelenen yamalar elendi.
* Üçü de GitHub işlemcilerinde aynı Qwen2.5-Coder-7B-Instruct Q4_K_M modelini, llama.cpp b6500, 117 tohumu ve sıfır sıcaklıkla kullandı. İstem önbelleği kapalıydı. Her yöntem en fazla iki çağrı yaptı. Her çağrı en çok 384 token üretebildi. Her görevde sıralama denetimli, kısa ve tam görünüm olarak sabitti. Başarısız çağrılar dahil sunucunun bildirdiği tüm girdi ve çıktı tokenlarını topladık. Test yazma, hedefi bulma, çalıştırıcı ve yerel işlem maliyeti bu sayıya dahil değil. Süreler önerileri ve ilk örnek denetimlerini içeriyor. Kurulum, ek kontroller ve proje testleri hariç.
* İlk örneği geçen ilk öneride arama durdu. Başarı için [ek kontrolün](probes.py) ve [proje testlerinin](check.sh) önceki test sayıları korunarak geçmesi gerekti. Altı özgün sürüm de iki kontrolde başarısız oldu ve mevcut testlerini geçti. Testler ağ erişimi kapalı Docker ortamında çalıştı. Projelere yama göndermedik. Sonuçlar sınanan davranışlarla sınırlı.
* Boltons #880 üç yöntemi de yanılttı. Dönen değeri almadan önce sayacı artırdılar. İlk örnek ve 621 test geçti. Geri çağırma işlevi hata verdiğinde sayaç yanlış arttı. Üç yönteme de bu görevde sıfır verdik.

## Follow-up on known failures · Bilinen hatalarda ikinci çalışma

[GitHub run / GitHub sınaması](https://github.com/ocop0909/ahsare/actions/runs/51968062961) · [Five proposals / Beş öneri](results/patterns.jsonl) · [Implementation / Uygulama](followup.py)

After inspecting the failures we wrote four optional structural rules. Python finds the expressions and Ahsare emits replacements. We ran only these rules, starting from the original files, with no model requests during the search. Five proposals across six known tasks yielded **four passes**. Boltons #880 and JMESPath #380 received no proposal. The rules had access to same-file declarations. Development involved AI assistance. These cases informed the implementation, so this is a regression result. We have no estimate of the new rules’ success or token savings on unseen projects.

Başarısızlıkları inceledikten sonra isteğe bağlı dört yapısal kural yazdık. Python ifadeleri buluyor, Ahsare değişiklikleri üretiyor. Özgün dosyalardan başlayarak yalnızca bu kuralları çalıştırdık. Arama sırasında model çağrılmadı. Altı bilinen görev için beş öneri üretildi ve **dört görev geçti**. Boltons #880 ve JMESPath #380 için öneri çıkmadı. Kurallar aynı dosyadaki tanımları görebiliyordu. Geliştirmede yapay zekâ yardımı kullanıldı. Kuralları bu örneklere bakarak yazdığımız için bu sonuç bir regresyon ölçümüdür. Yeni kuralların başka projelerde başarı oranı ve token tasarrufu henüz bilinmiyor.

| Report / Kayıt | Change / Değişiklik | Existing tests / Mevcut testler |
|---|---|---|
| Boltons #879 | Tuple membership accepts unhashable values, with linear lookup cost. / Demet içinde arama karma değeri üretilemeyen girdileri kabul ediyor. Arama maliyeti doğrusal. | 621 passed / geçti |
| dpath #215 | Strip complete delimiters. / Yalnızca tam ayraçları kaldır. | 79 passed / geçti |
| dpath #224 | Forwarding a keyword failed. Update both signed index checks together. / Argüman aktarımı başarısız oldu. İki işaretli indis denetimini birlikte düzelt. | 79 passed / geçti |
| ftfy #241 | Pass configuration to the inner call. / Ayarları iç çağrıya ilet. | 358 passed, 10 expected failures / 358 geçti, 10 beklenen hata |

## Reproduction · Tekrar

[Controls / İlk durum](https://github.com/ocop0909/ahsare/actions/runs/51965715166) · [Model trials / Model sonuçları](https://github.com/ocop0909/ahsare/actions/runs/51965715237) · [Replay / Yeniden doğrulama](https://github.com/ocop0909/ahsare/actions/runs/51967796079) · [Workflow / İş akışı](../../.github/workflows/transfer.yml)

```sh
python3 bench/transfer/test_accounting.py
python3 bench/transfer/report.py | diff -u bench/transfer/results/summary.json -
```

The ledger includes every call's usage and reply hash. For each proposal passing the example, replay rebuilds the exact file from the saved model reply or local proposal index. It checks hashes and repeats the controls and grading without invoking the model. A replay uses the same tests. It provides no new sample.

Kayıtta her model çağrısının tüketimi ve yanıt özeti yer alıyor. Tekrar çalışması örneği geçen dosyaları kayıtlı model yanıtından veya yerel öneri sırasından oluşturur. Modeli çağırmadan özet değerlerini, ilk durumu ve sonuçları aynı testlerle doğrular. Bu tekrar örnek sayısını artırmaz.
