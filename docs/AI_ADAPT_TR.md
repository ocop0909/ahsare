# Ahsare ile tek katman uyarlaması

[30 yeni hedef](AI_NEXT_TR.md) · [Önceki ölçek deneyleri](AI_SCALE_TR.md) · [Ahsare paketi](../lib/ai/README.md)

Bir modelin ilk 21 matrisini sabit tutup yalnızca son matrisi değiştirebilirsiniz. Yeni dosya, son katmanın tüm ağırlıklarını içerir. Temel dosyanın üzerine yazılmaz. Temel modeli tek başına açmak eski davranışı geri getirir. Hangi katmanı kullanacağınızı siz belirlersiniz. Otomatik konu seçimi yoktur.

## Tekrar çalıştırma

Depo kökünden başlayın. `CLI` değişkenine geliştirme dalı için GitHub Actions üzerinde derlenmiş hazır yürütücünün mutlak yolunu verin. Örnek Bash, `sha256sum` veya `shasum` ve depodaki Ahsare paketini kullanır.

```sh
set -euo pipefail
export AHSARE_PYTHON=0
work=$(mktemp -d)
data=examples/ai/corpus
session() {
    "$CLI" run --interp --no-return-value examples/ai/session.ahs "$@"
}
session start "$data/train.txt" 64 48 789 48 >"$work/full"
session export <"$work/full" >"$work/base"
adapt() {
    bash scripts/adapt.sh "$CLI" "$work/base" "$@"
}
adapt fit "$data/shipping.txt" 5 134217728 >"$work/shipping"
adapt score "$work/shipping" "$data/train.txt" "$data/shipping.txt" "$data/shipping_test.txt"
adapt score "$work/shipping" "$data/train.txt" "$data/shipping.txt" "$data/test.txt"
adapt generate "$work/shipping" 'kargo ' 32
session generate 'kargo ' 32 <"$work/base"
```

`fit` veri dosyasını, tur sayısını (1–100) ve ara değerler için ayrılan ham f64 bayt bütçesini alır. Sıfır bütçede her seferinde yeniden hesaplar. Girdiler temel sözlükte olmalı. Yeni veri için [kaynak ve izin kaydı](../examples/ai/corpus/shipping.txt.meta.json) gereklidir. `score` iki eğitim kümesindeki tam ve tek düzenleme uzaklığındaki kopyaları sınamadan dışlamak için çakışma varsa durur.

[Komut](../scripts/adapt.sh) temel dosyanın SHA-256 özetini hesaplar. Yükleyici dosya eşleşmesini, biçimi ve katman boyutlarını kontrol eder. Temel eğitim kaydı ve ondan dışa aktarılan çıkarım kaydı farklı dosyalardır. Uyarlarken kullandığınız dosyayı daha sonra aynı baytlarla kullanın. Yalnızca güvenilir, işlem sırasında değişmeyen dosyaları açın. Katman dosyası sınırı 4 MiB. Dosya özeti kaynağın güvenilirliğini göstermez.

## Hangi işlem azalıyor?

[Uyarlama kodu](../lib/ai/adapt.ahs) son çarpımdan önceki X değerini mevcut hesaplama grafından alır. Çıktı XW için kayıp türevi G ise son matrisin gradyanı XᵀG olur. Gövde değişmediği için aynı cümlede aynı X tekrar kullanılabilir. Katman güncellenirken yalnızca W için iki AdamW momenti gerekir. Kırpma da bu katman üzerinde yapılır. Başlangıç adımı sıfır, öğrenme hızı 0,2 / genişlik, ağırlık azalması 0,01. Temel eğitimdeki momentler devralınmaz.

[Kontrol örneğinde](../examples/ai/adapt_test.ahs) üç belge ve dört tur kullanıldı. Tam geri yayılımla karşılaştırılan gradyanlarda en büyük mutlak fark 0 çıktı. 0, 192 ve 640 bayt bütçeyle 12 güncellemede sırasıyla 0, 3 ve 9 kez yeniden hesaplama önlendi. Her seçenek tam geri yayılımdan yalnız son katman gradyanını alan referansla aynı ağırlıkları verdi. Bütçe, önbellekteki sayıların ham boyutunu sınırlar. Liste, geçici tensör ve yorumlayıcı belleği buna dahil değildir.

## Konu değiştiğinde sonuç

[Deney](../scripts/check_shipping.sh) temel modeli 48 sentetik Türkçe cümlede bir tur eğitti. Genişlik 64 ve sözlük boyutu 31. 69.504 parametrenin 1.984'ü beş tur boyunca [16 kargo cümlesi](../examples/ai/corpus/shipping.txt) ile güncellendi. Sekiz ayrı kargo cümlesi ile önceki 12 test cümlesinde UTF-8 bayt başına negatif log olasılık ölçüldü. Küçük değer iyidir.

| Tohum | Kargo önce | Kargo sonra | Eski test önce | Eski test sonra | Katman baytı |
|---:|---:|---:|---:|---:|---:|
| 123 | 2,9294 | 2,6252 | 2,6006 | 2,7244 | 41.256 |
| 456 | 2,8819 | 2,6080 | 2,6372 | 2,7205 | 41.216 |
| 789 | 2,8034 | 2,5499 | 2,4808 | 2,6265 | 41.178 |

Ortalamalar üzerinden kargo kaybı %9,65 düştü, eski test kaybı %4,57 arttı. Üretim hâlâ yetersiz. Örneğin 789 tohumunda `kargo karer kar kar dededededededi eee` çıktı. Aynı küçük sınama kümeleri üç kez kullanıldı. Bunlar gerçek müşteri verileri veya bağımsız dil yeterliliği ölçümü değildir.

## Süre ölçümü

[Ölçüm komutu](../scripts/bench_adapt.mjs) temel modelin 48 cümlesinde beş tur daha yalnız son katmanı eğitir. Birer ısınmadan sonra sıralamayı dönüşümlü değiştirerek beşer koşu yapar. Dosya özeti, program açılışı, kayıt okuma, eğitim ve dosya yazma dahildir. Bütün çıktı dosyaları bayt bayt karşılaştırılır. Kıyas, aynı katmanı yeniden hesaplayarak ve önbellek kullanarak eğitmek arasındadır.

GitHub üzerinde `6fd2720` kaydının sonuçları aşağıdadır. Her iki makinede ve bütün çalıştırmalarda 41.058 baytlık katman üretildi. Bayt eşitliği her makinenin kendi denemeleri arasında sınandı.

| GitHub işi | Önbelleksiz süreler (ms) | Önbellekli süreler (ms) | Ortancalar (ms) | Azalma |
|---|---|---|---|---:|
| [Linux](https://github.com/ocop0909/ahsare/actions/runs/51900409459/job/160462304399) | 2153, 2129, 2145, 2164, 2156 | 695, 699, 690, 695, 699 | 2153 → 695 | %67,70 |
| [macOS 15](https://github.com/ocop0909/ahsare/actions/runs/51900409459/job/160462304073) | 2390, 2490, 2342, 2322, 2395 | 719, 744, 798, 825, 871 | 2390 → 798 | %66,59 |

Tek bir sentetik görevde tekrarlar aynı metinleri kullanıyor. Tek turda, her adımda başka bir veri geldiğinde ya da dondurulan katmanlar değiştiğinde aynı kazanç beklenmez. Bu ölçüm, ajanların harcadığı tokenları veya tam model eğitiminin hızını ölçmez. İki bağımsız gerçek kullanım senaryosu henüz sınanmadı.

## On milyon parametre

21 simge ve genişlik 792 ile 16w² + 2vw = 10.069.488 parametre bulunur. Ham ağırlıklar 80.555.904 bayt, iki AdamW momenti 161.111.808 bayt gerektirir. Tek örnekte beş konum ve 789 tohumuyla gradyan normu 44,9721 çıktı. 0,0001 öğrenme hızıyla bir AdamW adımı aynı örneğin kaybını 3,6976'dan 1,0501'e indirdi. Öğrenme kalitesini ayrı veride sınamak gerekir.

[Metal çalışmasında](https://github.com/ocop0909/ahsare/actions/runs/51900409459/job/160462304073) 121 GPU çarpımı tamamlandı. 44 gradyan örneğinin CPU değerlerinden en büyük mutlak farkı 2,01 × 10⁻⁷ altında kaldı. Süreler süreç açılışı dahil CPU için 3.334 ms, sanallaştırılmış Metal için 4.632 ms oldu. Bu kısa örnekte GPU daha yavaştı.

[Oturum sınaması](../scripts/check_ten_million.sh) sekiz eğitim ve dört eski test cümlesini kullanır. GitHub üzerinde derlenen Linux yürütücüsüyle 2 + 2 adım ve kesintisiz dört adım, 672.652.655 baytlık aynı tam kaydı üretti. Bu koşuda 69 hedef işlendi. Dışa aktarılan ağırlık kaydı 213.567.367 bayt tuttu. Bunun üzerine üç turda eğitilen son katmanın dosyası 352.260 bayt, temel kaydın yaklaşık %0,165'i kadardı. Alıcının temel kayda zaten sahip olması gerekir.

Dört eski test cümlesinde kayıp 2,7711'den 1,8692'ye indi. Başlangıç modeli tekli sıklığın 2,5454 kaybından kötüydü. Aynı küçük veri daha önce kullanıldığından bu sonucu genelleme kanıtı saymıyoruz.

[Yeni sayı yazımı](../crates/ahsare-lang/src/json_numbers.rs) JSON için en kısa ondalık basamakları doğrudan alır ve Ahsare'nin gösterim kurallarını uygular. Önceki basamak araması karşılaştırma testi olarak korunur. İki ve dört adımlık eğitim kayıtları eski `45e2368` ve yeni `608bb9e` yürütücüleriyle aynı Ahsare kaynaklarında bayt bayt eşleşti. Tekrarlanan deney için aşağıdaki komutlar kullanılabilir.

## Denetim komutları

```sh
bash scripts/check_adapt.sh "$CLI"
bash scripts/check_shipping.sh "$CLI"
node scripts/bench_adapt.mjs "$CLI" "$work/base" "$data/train.txt" 5
bash scripts/check_ten_million.sh "$CLI"
```

Son komut için yaklaşık 3 GiB geçici disk alanı ayırın. Eğitim kayıtları ve ölçüm günlükleri depoya eklenmez.
