# Learning from repairs · Düzeltmelerden öğrenme

[English](#english) · [Türkçe](#türkçe) · [Kit](../../docs/RESCUE.md) · [All cases / Tüm görevler](CASES.md) · [Protocol / Yöntem](PROTOCOL.md) · [Data / Veriler](results/summary.json)

| 93 historical bugs / 93 gerçek hata | Rescue 5 | Learned rules / Bellek | Filtered retest / Filtreli tekrar |
|---|---:|---:|---:|
| Tested edits / Sınanan öneri | 1,242 | 1,251 | 1,235 |
| Learned edits / Öğrenilmiş öneri | 0 | 174 | 129 |
| Passes / Başarı | 1 | 1 | 1 |
| Identical source files / Birebir dosya | 1 | 1 | 1 |
| Model calls / Model çağrısı | 0 | 0 | 0 |

## English

**One learned edit transferred between projects. Overall success stayed at 1/93.** The previous offline kit already solved that case using an explicit recovery rule. Neither policy solved the other 92. Both put the right source first 77 times and in the first five 90 times. Both ran locally on GitHub runners without a language model. There is no measured reduction in model spending in this comparison.

The [Ahsare learner](../../examples/ai/learn.ahs) generalized a [SemVer correction](https://github.com/python-semver/python-semver/commit/2555adfa259d560a3ef76b8ed3829f2eb45182a4) that added OverflowError to a pair of exceptions. The test trace exposed the same missing exception in [Jinja](https://github.com/pallets/jinja/commit/2eb4542cbab101910d220229a8f09c94f76c19d1). Rescue found the source file and produced the exact upstream bytes. [Independent replay](results/replay.jsonl) passed 132 module tests and 877 project tests, with 214 shared observed calls unchanged. These observations cover simple inputs only.

* **Training.** Earlier controls gave 143 eligible corrections from seven projects. The learner reconstructed [20 examples](results/training.json) exactly as [19 reusable rules](results/rules.json). It excluded 105 by diff size, six by line structure, five by token restrictions and seven without a transferable representation. The bank contains token patterns and digests. The learning demo uses two synthetic projects and is never scored.
* **Transfer.** We fixed [155 candidates](cases.json) across eleven different repositories before running controls. All [93 qualifying regressions](selected.json) came from ten projects. Both policies received a failing test module and the old source. The upstream patch, commit message and target file were withheld from search. The learned policy tried 174 learned edits across 62 cases. Only one succeeded. No selected edit was vetoed by the call monitor.
* **Follow-up.** The [conditional filter](conditions.py) skips a specific truth-test rewrite when all observed decisions in failures would stay the same. In a separate [retest](results/filtered.jsonl) it skipped 87 matches across 36 cases. Learned edits tested fell by 45 and total edits by 16 against unfiltered memory. Freed slots can be used by other proposals. This result is exploratory and limited to these cases.

## Türkçe

**Öğrenilen bir düzeltme başka projeye aktarıldı. Toplam başarı 1/93 olarak kaldı.** Önceki yerel araç aynı görevi elle yazılmış bir kuralla çözüyordu. Diğer 92 görev iki yöntemde de açık kaldı. Her ikisi doğru kaynağı 77 kez ilk sırada, 90 kez ilk beşte buldu. GitHub koşucularında iki yöntem de model çağırmadan çalıştı. Bu karşılaştırmadan model maliyetinde düşüş çıkarılamaz.

[Ahsare öğrenicisi](../../examples/ai/learn.ahs), [SemVer düzeltmesinde](https://github.com/python-semver/python-semver/commit/2555adfa259d560a3ef76b8ed3829f2eb45182a4) iki hata türüne OverflowError eklenmesini öğrendi. [Jinja'da](https://github.com/pallets/jinja/commit/2eb4542cbab101910d220229a8f09c94f76c19d1) aynı eksik hata türü test izinde göründü. Rescue kaynak dosyasını bulup özgün dosyayı bayt bayt üretti. [Ayrı tekrarda](results/replay.jsonl) dosyadaki 132 test ve projedeki 877 test geçti. Gözlenen 214 ortak çağrının sonucu değişmedi. Bu gözlemler yalnızca basit girdileri kapsıyor.

* **Öğrenme.** Önceki yedi projenin 143 uygun düzeltmesinden [20 örnek](results/training.json) birebir üretildi ve [19 kural](results/rules.json) çıkarıldı. 105 örnek değişiklik boyutu, altısı satır yapısı, beşi sözcük kısıtları yüzünden elendi. Yedi örnek aktarılabilir bir kalıba dönüşmedi. Kitaplık sözcük kalıpları ve özet değerleri tutuyor. İki yapay projenin kullanıldığı demo saha puanına katılmadı.
* **Aktarım.** On bir ayrı depodan [155 aday](cases.json) kontrollerden önce sabitlendi. On projeden [93 uygun hatanın](selected.json) tamamı sınandı. Eski kaynak ve hatayı gösteren test verildi. Özgün yama, kayıt iletisi ve hedef dosya arama sırasında saklandı. Bellekli sürüm 62 görevde 174 öğrenilmiş öneriyi sınadı. Bir tanesi başarılıydı. Çağrı izleyicisi bu koşuda ayrıca yama elemedi.
* **Devam deneyi.** [Koşul filtresi](conditions.py), gözlenen tüm hatalı çalıştırmalarda karar değişmeyecekse belirli bir doğruluk denetimi önerisini atlıyor. [Ayrı tekrarda](results/filtered.jsonl) 36 görevde 87 eşleşme atlandı. Filtresiz belleğe göre sınanan öğrenilmiş öneriler 45, toplam deneme sayısı 16 azaldı. Başka öneriler boşalan hakkı kullanabiliyor. Bu sonuç yalnızca aynı görevler üzerindeki ek deneyi anlatıyor.

### GitHub evidence · GitHub kayıtları

[Initial / İlk](https://github.com/ocop0909/ahsare/actions/runs/51988012630) · [Dependencies / Bağımlılıklar](https://github.com/ocop0909/ahsare/actions/runs/51988368602) · [Final controls / Son kontrol](https://github.com/ocop0909/ahsare/actions/runs/51988612193) · [Training / Öğrenme](https://github.com/ocop0909/ahsare/actions/runs/51988447304) · [Paired / İkili](https://github.com/ocop0909/ahsare/actions/runs/51989192992) · [Replay / Tekrar](https://github.com/ocop0909/ahsare/actions/runs/51989847988) · [Filter / Filtre](https://github.com/ocop0909/ahsare/actions/runs/51989862787) · [Kit](https://github.com/ocop0909/ahsare/actions/runs/51990002638)

```sh
python3 bench/learn/test_score.py
python3 bench/learn/score.py > bench/learn/CASES.md
python3 bench/learn/check_filter.py
```
