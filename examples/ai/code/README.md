# Türkçe işlem tarifinden Ahsare işlevi üretme

[36 hedef](../../../docs/AI_CODE_TR.md) · [Öğrenme ve kod üretimi](../../../lib/ai/codegen.ahs) · [Örneklerle karar verme](verify.ahs) · [Ölçüm](../../../scripts/check_codegen.mjs)

[İki ad, eşikler, liste işlemleri, kısa oturum ve güvenli düzenleme](../../../docs/AI_ORDER_TR.md) ayrı sınandı.

Bu ilk deney tek bir `Int` girdi alan ve `Int` ya da `Bool` döndüren küçük işlevlerle sınırlıdır. Ahsare ile eğitilen bir doğrusal sınıflandırıcı, her cümle parçası için on işlemden birini tahmin eder. İfadeyi ve işlev imzasını Ahsare kodu kurar. Serbest metinden genel amaçlı program yazma veya büyük bir dil modeli eğitme yeteneği ölçülmüyor.

## Bir örnek

Depo kökünden başlayın. `CLI` değişkeni GitHub Actions üzerinde derlenmiş geliştirme yürütücüsünün mutlak yoludur. Model için Python veya başka bir model hizmeti gerekmez. Denetimli komut Node.js üzerinden yerel Ahsare süreçlerini çağırır.

```sh
export AHSARE_PYTHON=0 AHSARE_JIT=0
work=$(mktemp -d)
src=examples/ai/code
"$CLI" run --interp --no-return-value "$src/train.ahs" "$src/train.txt" 789 >"$work/model"
node scripts/checked_code.mjs "$CLI" "$work/model" Bool \
    '3 ekle sonra 2 ile çarp sonra 7 büyük mü' '[[0,false],[1,true]]'
```

Standart çıktıya yalnızca seçilen kaynak yazılır. Deneme sayısı stderr'e gider.

```text
fn apply(x: Int) -> Bool:
    return (((x + 3) * 2) > 7)
```

Denetimsiz ilk öneriyi incelemek için aşağıdaki komutu kullanabilirsiniz.

```sh
"$CLI" run --interp --no-return-value "$src/complete.ahs" "$work/model" Int '3 ekle'
```

Her işlemde −999 ile 999 arasında tek bir tamsayı kullanın. İlk 124 görevde 1–9 aralığı korunmuştur. Bir ile üç parçayı küçük harfle `sonra` sözcüğüyle birleştirin. [Eğitim kümesi](train.txt) hangi kelimelerin bilindiğini gösterir. Kelime sırası ve tekrar sayısı, tek parça içinde öğrenilen özelliklere girmez. Parçaların sırası ise korunur. Aynı işlem sözleri başka sabitlerle yinelendiğinde bir aday içinde yorum aynı kalır. İstenen tür ilk tahminle çelişirse `E_TYPE_CONFLICT` döner. Adaylar yalnızca tamsayı işlemleri ve son adımda üç karşılaştırma içerebilir.

## Belirsizlikte nasıl davranır?

[Komut](../../../scripts/checked_code.mjs) yalnızca izinli ifadeleri geçici dizinde denetler. Önce `check --json` çıktısını, ardından yorumlayıcıdaki değer türlerini sınar. Örneğin `7597899` sürümünde `Int` dönüşlü bir işlevin `return "bad"` satırı statik denetimden geçebildi. Tür sayımı gerçek çalıştırmayı da kapsar.

Denetleyici en fazla üç adayı, 1–65 farklı örnek girdiyle ve −32 ile 32 arasındaki bütün tamsayılarla çalıştırır. Kullanıcı girdileri −10.000 ile 10.000 arasında olmalıdır. Beklenen çıktısı verilen örnekleri geçen adaylar arasında bir fark varsa farkı gösteren en küçük mutlak değerli girdiyi bildirir. Eşitlikte önce negatif girdi gelir. Uyan aday yoksa `E_NO_MATCH` döner. İki durumda da kaynak yazılmaz. Sonlu karşılaştırma, tüm girdiler için doğruluk kanıtı vermez. Program izinli sözcük ve işlemleri farklı anlamda yorumlayabilir. Güvenilir, küçük model dosyaları kullanın.

```sh
node scripts/checked_code.mjs "$CLI" "$work/model" Int \
    '3 kadar düş sonra 2 ters farkı hesapla sonra 8 minimum sınır uygula' \
    '[[-9,14],[-1,8],[0,8],[3,8],[11,8]]'
```

Bu örnek `E_AMBIGUOUS [14,[9,8]]` döndürür. Beklenen sonuç 8 ise listeye `[14,8]` ekleyerek tekrarlayın. Seçilen ifade `max((2 - (x - 3)), 8)` olur.

## Ölçüm

```sh
node scripts/check_codegen.mjs "$CLI"
```

[50 eğitim ifadesi](train.txt) bu deney için yazıldı. Her sınıfta beş örnek bulunur. Sözlükte 62 sözcük, modelde 620 ağırlık var. Tam veri üzerinde 48 AdamW güncellemesi yapılır. Girdi, sözcüklerin varlığını gösteren bir vektördür. Model yalnızca işlem seçimini öğrenir. Sayılar kopyalanır. Karşılaştırma için [sözcük sayımı](counts.ahs) aynı eğitim girdileri ve aynı kod üreticisiyle çalışır. İki etiketin yer değiştirdiği kontrolde aynı `3 ekle` girdisi toplama yerine çıkarma üretti.

[İlk 100 görev](tasks.ahs) tek bir sabit üreteçten gelir. Her görev iki veya üç işlem içerir. İlk 50 görevde işlem sözleri eğitimle aynı, diğer 50 görevde ise bilinen sözcüklerin yeni birleşimleridir. İlk adayın ayrıştırması, statik denetimi ve yorumlayıcıda gerçek sonuç türü her koşuda 100/100 geçti. Her görevin −32 ile 32 arasındaki sonuç dizisi farklıdır. Aday üreticisine yalnızca istek ve dönüş türü gönderilir. Beş örneğin sonuçları seçim aşamasında verilir. Diğer 60 beklenen değer puanlayıcıda kalır.

| Yöntem | İlk aday doğru | İlk eşleşme doğru | İlk eşleşme yanlış | Denetimli doğru | Denetimli yanlış | Soru | Eşleşme yok |
|---|---:|---:|---:|---:|---:|---:|---:|
| Sözcük sayımı | 87 | 88 | 2 | 79 | 2 | 9 | 10 |
| Tohum 123 | 87 | 98 | 2 | 88 | 0 | 12 | 0 |
| Tohum 456 | 87 | 98 | 2 | 88 | 0 | 12 | 0 |
| Tohum 789 | 87 | 98 | 2 | 89 | 0 | 11 | 0 |

İlk aday tanıdık ifadelerde 50/50, yeni birleşimlerde 37/50 doğru çıktı. Önceki sürümde aynı işlem sözlerine farklı anlamlar verilebiliyordu. Bu hatayla örnekleri geçen ilk aday 96 görevde doğruydu ve denetimli seçimde bir yanlış kabul kaldı. Kural bu sonuç görüldükten sonra eklendi. İlk 100 görev artık geliştirme verisidir. Üç farklı başlangıç, üç bağımsız sınama kümesi oluşturmaz.

Bir ek deneyde sorulan girdinin doğru yanıtı puanlayıcıdan alındı. Bu yanıtın açıldığı 11–12 görevde geri kalan 59 değer de doğru çıktı. Bu, kullanıcı yardımı benzetimidir. Tablodaki otomatik başarıya dahil edilmedi.

## Sonradan hazırlanan 24 görev

[Takip sınaması](fresh.ahs) tekrar kuralı eklendikten sonra yazıldı. İşlevlerin beklenen davranışı elle yazılmış ayrı Ahsare ifadeleriyle hesaplanır. Önceki görevlerle aynı sonuçları veren dört görev model çalıştırılmadan önce değiştirildi. −32 ile 32 arasında bütün görevlerin sonuç dizileri birbirinden farklıdır. Beş örneğin girdileri bu kez −3, 0, 1, 6 ve 9 oldu. Kalan 60 değer ve ayrıca −100 ile 100 yalnızca puanlamada kullanıldı.

| Yöntem | İlk aday doğru | İlk eşleşme doğru | İlk eşleşme yanlış | Denetimli doğru | Denetimli yanlış | Soru | Eşleşme yok |
|---|---:|---:|---:|---:|---:|---:|---:|
| Sözcük sayımı | 19 | 21 | 1 | 19 | 0 | 3 | 2 |
| Üç tohumun her biri | 21 | 23 | 1 | 22 | 0 | 2 | 0 |

Bu takip sınaması aynı dar görev ailesindedir. Serbest Türkçeyi, gerçek depolarda düzenleme yapmayı, ajan token maliyetini veya her olası girdi için doğru davranışı sınamaz. Komut öneri verir ve proje dosyalarını değiştirmez. Model ve görev kaynakları depodadır. Eğitimden çıkan dosyayı yukarıdaki komutla tekrar oluşturabilirsiniz.

## Platformlar arasında karşılaştırma

Her işletim sisteminde `node scripts/check_codegen.mjs "$CLI" reports` komutu o sistemin karar dosyasını oluşturur. `code-linux.json`, `code-darwin.json` ve `code-win32.json` dosyalarını aynı dizine alın. Depo kökünden `node scripts/check_codegen.mjs compare reports` çalıştırın. Karşılaştırma her başlangıç ve sözcük sayımı için 124 görevin ilk önerisini, seçilen işlevi, varsa ayırıcı girdiyi ve puanlama sonucunu eşleştirir. Platformlar arasında eğitim kaybının son ondalık basamakları değişebilir. [Taşınabilirlik iş akışı](../../../.github/workflows/ai-portability.yml) bu dosyaları GitHub üzerinde bir araya getirir.
