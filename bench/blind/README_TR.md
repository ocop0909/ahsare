# Başarısız bir testten Python onarımına

[English](README.md) · [Türkçe](README_TR.md) · [İlk 30 kayıt](CASES.md) · [Sonraki 27 kayıt](HOLDOUT.md) · [Beş tekrar](https://github.com/ocop0909/ahsare/actions/runs/51956488650) · [Deney planı](PROTOCOL.md) · [Ölçümler](results/summary.json)

Çözücüye **projenin eski sürümünü ve geliştiricilerin güncellediği test dosyasını** verdik. Üretim dosyasını, değişecek satırı ve yeni içeriği kendisi buldu. Testte isimler ve beklenen davranış görülebilir. Serbest metinden hata anlama ve hatayı gösteren testi yazma becerilerini ölçmedik. Bu deney herkese açık geçmiş kodları kullanıyor. Model eğitimde bu kayıtları görmüş olabilir.

## Kuralları sabitleyip sonraki değişiklikleri denedik

Ahsare, [Packaging’de satır sonuyla biten wheel adı hatasını](https://github.com/pypa/packaging/commit/8af75907bf1140071a6a706874fcf1d73cc39c71) ilk öneride düzeltti. `utils.py` dosyasının 69. satırını buldu ve düzenli ifadenin sonundaki `$` işaretini `\Z` ile değiştirdi. Üretilen dosya geliştiricilerin düzeltmesiyle bayt bayt aynıydı. 62.334 test geçti.

Çözücüyü [a7820ac](https://github.com/ocop0909/ahsare/commit/a7820ac0cdf10441aeb25e3151b739622dfdfa56) sürümünde sabitleyip daha önce çalıştığımız beş projede [27 yeni değişikliği](HOLDOUT.md) denedik. **15 görev ölçüme uygundu. Bir birebir onarım ve testleri geçen iki farklı yama elde ettik. 12 görev çözülemedi.** Çözücü dil modeli çağırmadı. 15 görevin 12’si Packaging’dendi. Üç olumlu sonuç da bu projenin dosya adlarındaki satır sonlarıyla ilgili. Bu, aynı hata türünde kuralların yeniden kullanılabildiğini gösteriyor.

- [Kilit dosyası adlarında](https://github.com/pypa/packaging/commit/ae9d39c13b5f5485b6295eb100b08ef9c3dde852) Ahsare düzenli ifadenin bitiş koşulunu değiştirdi. Geliştiriciler `fullmatch` kullandı. 62.493 test geçti.
- [Wheel derleme numaralarında](https://github.com/pypa/packaging/commit/0625596e502163179b9a82796aee82c178efc16d) Ahsare `fullmatch` kullandı. Geliştiriciler düzenli ifadeyi değiştirdi. 62.462 test geçti.

[Ayrı karşılaştırmada](results/fresh-witness.jsonl) 12 karakterlik kümeden uzunluğu sıfır ile dört arasındaki tüm dizileri oluşturduk. Her görevde üç dosya adı kalıbı kullandık. Her iki yamada da 67.863’er çağrıda sonuçlar ve hatalar özgün çözümlerle eşleşti. Her iki eski sürümde de fark çıktı. Bu sınırlı deneme, tüm girdilerde eşdeğerlik kanıtı sağlamıyor.

27 kayıtta 343 öneri sınandı. İkisinde eski sürüm zaten geçti. Birinde kodun çalışmasını izlerken süre doldu. NetworkX’te altı özgün çözümün testleri 420 saniye sınırını aştı. More Itertools’ta iki özgün çözüm eş zamanlılık testlerinde kaldı. Click’te bir özgün çözümün tüm testleri yüklenemedi. [Deney kayıtlarında](RUNS.md) hepsi yer alıyor. Bu turda model karşılaştırması yapılmadı. Token tasarrufu kanıtlanmadı.

## Kuralları geliştirdikten sonra elde edilen sonuçlar

- [NetworkX](https://github.com/networkx/networkx/commit/fbd96ecfb58b39d0265c6011504a00f1534eb727) için yeni istisna kuralı özgün dosyayı bayt bayt aynen üretti. Varsayılan test takımında 5.406 test geçti, 55 test atlandı.
- [Packaging](https://github.com/pypa/packaging/commit/258202ed7f796bdb8a65252a66c3fbd3e69e97f6) için Ahsare adın eşleştirilme biçimini değiştirdi. Proje geliştiricileri düzenli ifadeyi değiştirmişti. 27.096 testin tamamı geçti. [Ek karşılaştırmada](results/witness.jsonl) 354.312 çağrının tamamında dönüş değerleri ve hatalar eşleşti. Boşluk, satır sonu ve Unicode içeren on bir karakterlik bir kümeden uzunluğu sıfır ile beş arasındaki tüm dizileri oluşturduk. Doğrulama açık ve kapalı ayrı denedik. Daha uzun girdiler ve diğer karakterler bu sınamanın dışında.

İki çözüm de dil modeli çağrısı olmadan üretildi. Kuralları eklemeden önce başarısız testleri görmüştük. [Seçili görevlerin tekrarında](https://github.com/ocop0909/ahsare/actions/runs/51953921844) eski kaynak arşivi ve güncellenen test dosyası ayrı indirilir. İkisi için de aynı çözücü çalışır. İki arama bittikten sonra ayrı bir iş sonuçları kayıtlı dosya özetleriyle karşılaştırır.

## Bizi yanıltan sonuçlar

[İlk kurallar](../../examples/ai/repair.ahs) [NetworkX’teki bir çizge hesabında](https://github.com/networkx/networkx/pull/7804) 5.532 testi geçen bir değişiklik seçti. Ahsare çıkarmayı toplamaya çevirmişti. Doğru düzeltme üs almayı çarpmaya çeviriyordu. İki tarafında da eşit sayıda düğüm bulunan tam iki parçalı çizgelerle denedik. Taraf başına dört, beş, altı, yedi ve sekiz düğümde aday her defasında `True`, özgün çözüm `False` döndürdü. Adayı reddettik. Çözümü gördükten sonra elde edilen birebir eşleşmeyi tabloda K ile işaretledik.

[More Itertools](https://github.com/more-itertools/more-itertools/commit/7de169f) için ikinci turda 679 test geçti, biri atlandı. Ek altı girdinin ikisinde özgün çözümden farklı sonuç aldık. Ters çevirme niteliği mantıksal olarak doğru sayılan ama çağrılamayan bir değer olduğunda fark ortaya çıktı. [Karşılaştırma programı](witness.py) eski, önerilen ve özgün sürümleri çalıştırır. [Denetleyici](compare.py) daha önce seçilmiş dosyayı yeniden oluşturup dosya özetini doğrular. İki program da arama sırasında kullanılmaz.

## İlk karşılaştırma

İlk 21 kayıt NetworkX’ten on, Packaging’den sekiz ve More Itertools’tan üç değişikliği içeriyor. Birinde yalnızca test ayarı değişmişti. Yedi test modülü eski kaynakta da geçti. Üçünde özgün çözümle bile testler başarısız oldu. Son üç kaydın maliyetlerini koruduk. Geçerli on görevde doğru dosya yedi kez ilk sırada, on kez sıralamanın içinde yer aldı. Değişen satır sekiz görevde görüldü ve altısında ilk on satır arasındaydı.

| Yöntem | Öneri | Teste ulaşan | Model tokenı | Geçerli birebir onarım |
|---|---:|---:|---:|---:|
| Qwen2.5-Coder-3B | 26 | 0 | 28.648 | 0 |
| Ahsare kuralları | 286 | 263 | 0 | 0 |
| Yerel arama sonuçsuzsa kayıtlı model yanıtını kullanma | 308 | 263 | 23.453 | 0 |

Modelin yanıtlarının tamamı tek satırlık geçerlilik denetiminde elendi. Bu nedenle karşılaştırma zayıf. Son satır bir hesaplama. Yerel arama aday seçmediğinde aynı model çağrılarının kullanılacağını varsayıyor. Bu politika hatalı çizge değişikliğinde bile modeli atlayacaktı. **Başarılı onarım başına tasarruf kanıtlanmadı.** Kurallara en fazla 40, Qwen’e iki deneme hakkı tanındı. Testler işlemci ve zaman tüketiyor. Token sayıları altyapıyı, deney geliştirmeyi ve sonraki araştırma turlarını kapsamıyor. Python testleri izliyor ve kod parçalarını çıkarıyor. Ahsare satırları sıralıyor ve düzenleme önerileri oluşturuyor. Bazı ek öneriler Python’da üretiliyor. Ahsare komut satırı aracı değişikliği denetleyip uyguluyor.

## İyileştirme başka projelere taşındı mı?

Aynı kuralları Click, attrs ve Jinja’dan dokuz farklı kayıtta sınadık. Dördü ölçüme uygundu. İkisinde özgün çözüm tüm testleri geçemedi, ikisinde eski sürümde hata oluşmadı, birinde kaynak izi yoktu. Geçerli dört görevin üçünde doğru dosya ilk sıradaydı. Yalnızca birinde değişen satır ilk ondaydı. **Dört hatanın hiçbiri çözülemedi.** Denenen altı görevdeki 16.571 Qwen tokenını hesaba kattık. Model yine geçerli bir düzenleme üretemedi.

İki grupta model, tekrarlar dahil 45.219 token kullandı. İlk tur için yerel arama sonuçsuz kaldığında modeli çağıran politikanın hesabı 40.024 token. Bu politika yanlış olduğunu saptadığımız bir değişikliği de kabul edecekti. İkinci turdaki iki olumlu örnek uçtan uca kazancı kanıtlamıyor. Sonraki karşılaştırma için geçerli düzenleme üretebilen bir model ve yeni bağımsız test örnekleri gerekli.

## Tekrarlama

Depo kökünde Python 3.12 ile aşağıdaki komutları çalıştırın. Rapor kayıtlı sayıları kullanarak görev listesini, denemeleri, eşleşmeleri ve dosya özetlerini denetler. Tabloda her özgün değişikliğe bağlantı bulunur.

```sh
python3 -B bench/blind/verify.py
python3 bench/blind/report.py > /tmp/repair-summary.json
diff -u bench/blind/results/summary.json /tmp/repair-summary.json
python3 bench/blind/table.py
```

Seçili beş modelsiz deneme için GitHub Actions açık bir depo kopyasında bu sürümü yeni bir `blind/proof` dalına gönderin. [İş akışı](../../.github/workflows/blind-proof.yml) ve [bütün deney kayıtları](RUNS.md) açık. Model anahtarı gerekmez. Adayı doğrudan canlı projeye uygulamayın. Testleri geçse bile davranışı bağımsız olarak denetleyin.
