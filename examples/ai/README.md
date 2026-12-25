# Ahsare ile sıfırdan küçük bir sinir ağı

İlk iki sözcükten üçüncüsünü tahmin eden bir sınıflandırıcı. Örnek dokuz satırdan öğreniyor. Ağırlıklar eğitim sırasında oluşturuluyor. Veri okuma, kodlama, ağ, türev, ağırlık güncelleme, kayıt ve değerlendirme Ahsare ile yazıldı. Çalıştırmak için hazır Ahsare yorumlayıcısı yeterli. Yorumlayıcı ve derleyici Rust ile gerçekleştiriliyor.

## Çalıştırma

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

## Model ne öğrendi?

[İlk veri kümesinde](turkish.txt) sonuç ilk sözcüğe bağlı. [Kontrol kümesinde](labels.txt) aynı dokuz girdiyle sonuç ikinci sözcüğe bağlı. Sözcük sırası, sözlük, başlangıç ağırlıkları ve eğitim ayarları aynı. Kontrol kümesi kasıtlı olarak dil bilgisiyle çelişiyor.

```sh
ahsare run --interp --no-return-value train.ahs labels.txt > "$work/control.json"
ahsare run --interp --no-return-value predict.ahs "$work/control.json" ben şimdi
```

İkinci ağ `gelir` döndürür. Bu deney tahminin etiketlerle değiştiğini gösterir. Üç kapalı sınıflı, iki sözcük bağlamlı bu küçük deney genel Türkçe bilgisi veya serbest metin üretimi ölçmez.

## İçerik ve sınırlar

- [network.ahs](network.ahs) sabit tohumlu başlangıç, iki tam bağlı katman, tanh, kararlı softmax, çapraz entropi, analitik geri yayılım ve örnek başına gradyan inişi içerir.
- [words.ahs](words.ahs) ilk iki konum için ayrı sözlükler oluşturur. Her girdi vektöründe iki konum etkindir. Çıkış sözlüğü üçüncü sütundan gelir. Bilinmeyen girdi sözcüğü hata verir.
- [train.ahs](train.ahs) örnekte 7 giriş, 6 gizli birim, 3 çıkış ve 69 öğrenilebilir parametre kullanır. Tohum 831, tur sayısı 24 ve öğrenme hızı 0,12. Linux yorumlayıcısında ortalama eğitim kaybı 1,30543'ten 0,02333'e indi.
- [verify.ahs](verify.ahs) ayrı bir 2 → 4 → 2 ağının 22 türevini merkezî farkla sınar. Gözlenen en büyük mutlak hata yaklaşık 1,99 × 10⁻¹¹. XOR'un dört eğitim örneğindeki kayıp 0,80488'den 0,06050'ye indi. Dördü de doğru sınıflandı.
- [predict.ahs](predict.ahs) kayıt biçimi ve katman genişlikleri denetlendikten sonra bir etiket seçer. [evaluate.ahs](evaluate.ahs) beklenen etiketi yalnızca skorlama için kullanır.

Kendi küçük UTF-8 dosyanızda her satıra tek boşlukla ayrılmış iki girdi ve bir etiket yazın. En çok 256 dolu satır, her sütunda en çok 64 farklı sözcük ve en az iki farklı etiket kullanın. Dosyalar bütün olarak okunur. Yalnızca güvendiğiniz küçük verileri ve kayıtları kullanın. Eğitim kaybı düşmezse program kayıt vermeden durur.

Depo kökünde `bash scripts/check_ai_examples.sh /tam/yol/ahsare` komutu aynı ortamda tekrarlanan eğitimin aynı kaydı verdiğini, kontrol deneyini ve hatalı girdilerin reddini sınar. [60 geliştirme hedefi](../../docs/AI_ROADMAP_TR.md)
