# Ahsare ile yapay zekâ yazmak

[Türkçe işlem tarifinden kod üretimi](code/README.md) ile yerel bir sınıflandırıcı eğitin, üç işlev önerisini örneklerle denetleyin ve belirsizliği gösteren girdiyi alın.

[Tek katman uyarlaması](../../docs/AI_ADAPT_TR.md) için `adapt.ahs` ve `scripts/adapt.sh` kullanın. Hazır temel modeli koruyarak başka bir konu için küçük bir çıktı katmanı üretebilirsiniz.

Model kodu [yerel ai paketinde](../../lib/ai/README.md) bulunur. Bu dizindeki `ahsare.toml` paketi göreli yolla yükler. Örnekleri kopyalarken iki dizini ve aralarındaki yolu koruyun.

[Eğitime ara vermek ve devam etmek](../../docs/AI_SCALE_TR.md) için [session.ahs](session.ahs) kullanın. `plan` parametre sayısını hesaplar. `start` ve `resume` tam eğitim kaydını, `export` yalnız ağırlıkları ve üst veriyi yazar. `score` ve `generate` iki kaydı da okur.

## Türkçe metinden iki bloklu bir Transformer eğitme

Bu dizinde veri kodlama, ters yönde türev, dikkat, AdamW, model kaydı, puanlama ve üretim Ahsare kaynaklarından çalışır. Geliştirme dalının hazır yorumlayıcısını kullanın. Örnek küçük bir eğitim deneyidir.

Depo kökünden başlayın. Aşağıdaki komutlar eğitim dosyasını değiştirmez. Model yeni bir geçici klasöre yazılır.

```sh
cd examples/ai
export AHSARE_PYTHON=0
work=$(mktemp -d)
ahsare run --interp --no-return-value lm_train.ahs lm_train.txt 789 > "$work/lm.json"
ahsare run --interp --no-return-value lm_score.ahs "$work/lm.json" lm_train.txt lm_test.txt
ahsare run --interp --no-return-value lm_generate.ahs "$work/lm.json" 'ışıl ' 20
```

Beklenen tamamlama `ışıl eve gitti`. Sondaki boşluk istemin parçasıdır. Sekiz kısa satırdan öğrenilen 21 kimlikli karakter sözlüğü, 1.360 parametre ve 24 tur kullanılır. Kayıt yalnızca sözlükteki karakterleri tanır. Başlangıç ve üretim uzunlukları toplamı en fazla 128 olabilir. [Ölçümler ve başarısız örnekler](../../docs/AI_RESULTS_TR.md) dört sınama satırının genel Türkçe başarısını ölçmeye yetmediğini açıklar.

Kendi veriniz için UTF-8 dosyanızda 2–128 dolu satır, her satırda en fazla 128 karakter ve toplamda en fazla 127 farklı karakter kullanın. Boşluklar normalleştirilir. `ahsare run --interp --no-return-value provenance.ahs benim.txt` ile veri özetini alın. [Örnek kayıt](lm_train.txt.meta.json) biçiminde `benim.txt.meta.json` oluşturun. Kaynak, izin, sürüm, ayırma yöntemi ve hesaplanan özet size ait olmalı. Testte yalnızca eğitim sözlüğündeki karakterleri kullanın. Tek karakter farkıyla ayrılan satırlar yakın kopya sayılır. Doğrudan örnekler dosyayı bütün olarak okur. Boyutu sınırlayarak üretmek için depo kökünde `bash scripts/lm_generate.sh ahsare "$work/lm.json" 'ışıl ' 20` kullanın.

| İncelenecek parça | Kaynak |
|---|---|
| Matrisler ve otomatik türev | [tensor](../../lib/ai/tensor.ahs), [autodiff](../../lib/ai/autodiff.ahs) |
| Karakter, UTF-8 ve ayrı BPE deneyi | [transformer](../../lib/ai/transformer.ahs), [codec](../../lib/ai/codec.ahs) |
| Dikkat ve eğitim | [attention](../../lib/ai/attention.ahs), [optim](../../lib/ai/optim.ahs) |
| Üretim ve model sınırları | [sampling](../../lib/ai/sampling.ahs), [model_io](../../lib/ai/model_io.ahs), [decisions](decisions.ahs) |
| Sentetik görüntü ve ses | [signals](signals.ahs), [sınamalar](signals_test.ahs) |

## İlk örnek · İki sözcükten üçüncüsünü bulma

İlk iki sözcükten üçüncüsünü tahmin eden bir sınıflandırıcı. Örnek dokuz satırdan öğreniyor. Ağırlıklar eğitim sırasında oluşturuluyor. Veri okuma, kodlama, ağ, türev, ağırlık güncelleme, kayıt ve değerlendirme Ahsare ile yazıldı. Çalıştırmak için hazır Ahsare yorumlayıcısı yeterli. Yorumlayıcı ve derleyici Rust ile gerçekleştiriliyor.

### Çalıştırma

Depo kökünden, geliştirme dalına ait hazır `ahsare` komutuyla çalıştırın. Eğitim çıktısı yalnızca modelin JSON kaydıdır. Yeni bir geçici klasör kullanıyoruz.

```sh
cd examples/ai
export AHSARE_PYTHON=0
work=$(mktemp -d)
ahsare run --interp --no-return-value verify.ahs
ahsare run --interp --no-return-value train.ahs turkish.txt > "$work/model.json"
ahsare run --interp --no-return-value predict.ahs "$work/model.json" ben şimdi
ahsare run --interp --no-return-value evaluate.ahs "$work/model.json" turkish.txt test.txt
```

`predict.ahs` bu örnekte `gelirim` döndürür. Değerlendirme, verilen eğitim dosyasındaki herhangi bir girdi çifti test dosyasında bulunursa durur. Kayıt ile eğitim dosyasının eşleştiğini kullanıcı sağlamalıdır.

```text
ben şimdi gelirim
sen bugün gelirsin
o yarın gelir
held_out 3 3
```

### Model ne öğrendi?

[İlk veri kümesinde](turkish.txt) sonuç ilk sözcüğe bağlı. [Kontrol kümesinde](labels.txt) aynı dokuz girdiyle sonuç ikinci sözcüğe bağlı. Sözcük sırası, sözlük, başlangıç ağırlıkları ve eğitim ayarları aynı. Kontrol kümesi kasıtlı olarak dil bilgisiyle çelişiyor.

```sh
ahsare run --interp --no-return-value train.ahs labels.txt > "$work/control.json"
ahsare run --interp --no-return-value predict.ahs "$work/control.json" ben şimdi
```

İkinci ağ `gelir` döndürür. Bu deney tahminin etiketlerle değiştiğini gösterir. Üç kapalı sınıflı, iki sözcük bağlamlı bu küçük deney genel Türkçe bilgisi veya serbest metin üretimi ölçmez.

### İçerik ve sınırlar

- [network.ahs](../../lib/ai/network.ahs) sabit tohumlu başlangıç, iki tam bağlı katman, tanh, kararlı softmax, çapraz entropi, analitik geri yayılım ve örnek başına gradyan inişi içerir.
- [words.ahs](words.ahs) ilk iki konum için ayrı sözlükler oluşturur. Her girdi vektöründe iki konum etkindir. Çıkış sözlüğü üçüncü sütundan gelir. Bilinmeyen girdi sözcüğü hata verir.
- [train.ahs](train.ahs) örnekte 7 giriş, 6 gizli birim, 3 çıkış ve 69 öğrenilebilir parametre kullanır. Tohum 831, tur sayısı 24 ve öğrenme hızı 0,12. Linux yorumlayıcısında ortalama eğitim kaybı 1,30543'ten 0,02333'e indi.
- [verify.ahs](verify.ahs) ayrı bir 2 → 4 → 2 ağının 22 türevini merkezî farkla sınar. Gözlenen en büyük mutlak hata yaklaşık 1,99 × 10⁻¹¹. XOR'un dört eğitim örneğindeki kayıp 0,80488'den 0,06050'ye indi. Dördü de doğru sınıflandı.
- [predict.ahs](predict.ahs) kayıt biçimi ve katman genişlikleri denetlendikten sonra bir etiket seçer. [evaluate.ahs](evaluate.ahs) beklenen etiketi yalnızca skorlama için kullanır.

Kendi küçük UTF-8 dosyanızda her satıra tek boşlukla ayrılmış iki girdi ve bir etiket yazın. En çok 256 dolu satır, her sütunda en çok 64 farklı sözcük ve en az iki farklı etiket kullanın. Dosyalar bütün olarak okunur. Yalnızca güvendiğiniz küçük verileri ve kayıtları kullanın. Eğitim kaybı düşmezse program kayıt vermeden durur.

Depo kökünde `bash scripts/check_ai_examples.sh /tam/yol/ahsare` komutu aynı ortamda tekrarlanan eğitimin aynı kaydı verdiğini, kontrol deneyini ve hatalı girdilerin reddini sınar. [60 geliştirme hedefi](../../docs/AI_ROADMAP_TR.md)
