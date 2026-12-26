# Ahsare ile yapay zekâ yazmak için 60 hedef

Sonraki [30 hedef ve yayım ölçütleri](AI_NEXT_TR.md) 61–90 arasında izleniyor.

Bir geliştirici ham veriden başlayıp öğrenen bir sistemi yalnızca Ahsare kaynaklarıyla kurabilmeli. Model mimarisi, veri hazırlama, türevler, eğitim döngüsü, karar politikası ve değerlendirme okunabilir `.ahs` dosyalarında yaşamalı. Donanım hızlandırması çıkarıldığında aynı deneyi CPU üzerinde çalıştıran bir Ahsare uygulaması kalmalı. Modelin karar verdiği yerlerle kesin kuralların çalıştığı yerler ayırt edilebilmeli.

[İlk sinir ağı ve iki bloklu Transformer](../examples/ai/README.md) sıfırdan eğitiliyor. Model kaynaklarının tümü Ahsare dilinde. Derleyici ve çalışma zamanı Rust kullanıyor.

[Deney kayıtları, sınırlar ve tekrar komutları](AI_RESULTS_TR.md) her hedefin hangi girdilerle sınandığını gösterir. İşaretler yalnızca bu örneklerde doğrulanan kapsamı belirtir. 60 hedefin her biri için kapsamı belirli bir deney geçti. 50. hedefte Metal ile çalışan iki izdüşümlü çekirdek karşılaştırıldı. İlk deneyde Transformer eğitimi CPU üzerinde çalıştı. [İkinci aşamada](AI_SCALE_TR.md) matris çarpımları Metal üzerinde de sınandı. Tam eğitim adımını GPU belleğinde tutmak, yeni konulara aktarımı iyileştirmek ve daha geniş bağımsız veriyle ölçmek açık işlerdir.

## 1. Tensörleri dilin anlayabileceği hâle getirmek

- [x] 01. **Adlandırılmış eksenler.** Örnek ve özellik eksenleri aynı uzunlukta olsa bile ters bağlanan katmanı çalıştırmadan önce işaretle.
- [x] 02. **Matris çarpımı.** Dikdörtgen, tek satırlı ve tek sütunlu 100 çarpımı düz Ahsare döngüsüyle karşılaştır. Uyumsuz iç boyut için iki şekli de göster.
- [x] 03. **Yayınlama kuralları.** Tek bias vektörünü bütün örneklere uygula. Uyuşmayan eksende ilk hatayı bildir ve girdi tensörlerini değişmeden bırak.
- [x] 04. **Kopyasız dilimler.** Bir tensörün ilk yarısını görüntülerken ikinci bir veri tamponu ayrılmadığını bellek sayacıyla doğrula. Çakışan yazmayı reddet.
- [x] 05. **Hassasiyet sözleşmesi.** Aynı ağın 32 ve 64 bit hesaplarını çalıştır. Azami mutlak sapmayı ve ilk taşan işlemi raporla.
- [x] 06. **Eğitim öncesi kapasite hesabı.** Parametre, aktivasyon ve iyileştirici durumunu ayrı hesapla. Sabit şekilli örnekte ölçülen tensör belleğini %10 içinde kestir.

## 2. Ahsare içinde otomatik türev

- [x] 07. **Ters yönde türev.** Toplama, çarpma, üs, logaritma ve tanh işlemlerinden oluşan bir ifadeyi yalnızca ileri yön kodundan türet. Sayısal farktan sapma 10⁻⁶ altında kalsın.
- [x] 08. **Paylaşılan parametreler.** İki kolda kullanılan aynı ağırlığın gradyanını biriktir. x² + x² için 11 noktada 4x elde et.
- [x] 09. **Tensör türevleri.** Matris çarpımı, bias ve eksene göre toplamın türevlerini tek ve çok örnekli girdilerde sayısal farkla denetle.
- [x] 10. **Öğrenmeyi durdurma.** Dondurulan katman 100 adımda bit düzeyinde aynı kalsın. Açık katmanın en az bir ağırlığı değişsin.
- [x] 11. **Bellek karşılığında yeniden hesaplama.** Derin örnekte ara değerleri yeniden üret. Aynı gradyanları 10⁻⁶ içinde koruyup tepe aktivasyon belleğini en az %25 azalt.
- [x] 12. **Türev denetçisi.** Mevcut XOR ağında otomatik ve elle yazılan 22 türevi karşılaştır. Bilerek bozulan tek türevin katmanını, satırını ve sütununu bul.

## 3. Kesintiye dayanıklı eğitim

- [x] 13. **Mini gruplar.** Beş örneği ikişer işle. Son tek örneğin kaybolmadığını ve ağırlıklı ortalamanın tam veri kaybıyla eşleştiğini göster.
- [x] 14. **AdamW.** İlk üç adımın ağırlıklarını, iki momenti ve ayrık ağırlık azaltmasını elle hesaplanan küçük tabloyla doğrula.
- [x] 15. **Gradyan sınırı.** Normu 5 olan vektörü yönünü koruyarak 1'e indir. Sıfır vektörünü ve sınır altını değiştirme.
- [x] 16. **Öğrenme hızı takvimi.** Isınma ve kosinüs azalma eğrisinde ilk, geçiş ve son adımları sabit beklenen değerlerle test et.
- [x] 17. **Kesintiden dönüş.** Ağırlık, iyileştirici, sıra, rastgelelik ve adımı kaydet. 40 + 60 adımın tek CPU'da kesintisiz 100 adımla aynı sonucu verdiğini denetle.
- [x] 18. **Erken durma.** Doğrulama kaybı üç tur iyileşmeyince en iyi kayda dön. Karar sırasında test kümesine erişilmediğini kaydet.

## 4. Türkçe öncelikli veri araçları

- [x] 19. **Kayıpsız bayt kodlayıcı.** Türkçe harfler, birleşik Unicode, boşluklar, yeni satırlar ve emoji içeren 1.000 metni kodlayıp birebir geri aç.
- [x] 20. **Ahsare ile alt sözcük öğrenme.** Eşit frekansta sabit seçim kullanan BPE eğit. Aynı veriyle iki çalıştırmada aynı sözlüğü ve birleşim sırasını üret.
- [x] 21. **Belge akrabalığı.** Aynı belgenin satır sonu, boşluk ve küçük düzeltme farkı olan kopyalarını eğitim ve test arasında yakala. Yanlış eşleşmeleri de say.
- [x] 22. **Akışta veri okuma.** 1 GiB satır verisini en fazla 64 MiB ek veri tamponuyla tara. Satır sayısını ve sırasını doğrula.
- [x] 23. **Tekrarlanabilir karıştırma.** Sabit tohumda aynı sırayı üret. 10.003 kayıtta eksik ve yinelenen kimlik olmadığını göster.
- [x] 24. **Değişken uzunluk.** Kısa metinleri doldurup aynı gruba al. Dolgu değerleri değiştiğinde gerçek konumların kaybı ve türevi değişmesin.

## 5. Sıfırdan küçük bir dil modeli

- [x] 25. **Gömme tablosu.** Aynı sözcüğün farklı yerlerden gelen türevlerini tek satırda topla. Kullanılmayan satırların türevini sıfır tut.
- [x] 26. **Nedensel dikkat.** Bir metnin sonunu değiştir. Önceki konumların tahminleri aynı kalsın ve geleceğe verilen dikkat sıfır olsun.
- [x] 27. **Konum bilgisi.** Döner konum kodlamasının vektör normunu koruduğunu ve toplu hesapla adım adım hesabın eşleştiğini göster.
- [x] 28. **Normalleştirme ve artık bağlantı.** RMSNorm'u sıfır ve büyük girdilerde sonlu tut. Yan kol sıfırken artık bağlantı girdiyi aynen versin.
- [x] 29. **Çok başlı blok.** İki dikkat başını ve ileri beslemeli katmanı birleştir. Her başın çıktısını bağımsız hesapla karşılaştır. Bölünemeyen boyutu reddet.
- [x] 30. **İlk üretici model.** İki bloklu bir Transformer'ı izinli Türkçe metinden rastgele ağırlıklarla eğit. Ayrı belgelerde üç tohumun ortalama bayt başına kaybı tekli frekans temelini geçsin. Örnek çıktıları yayımla.

## 6. Sınırlı ve ölçülebilir üretim

- [x] 31. **Örnekleme.** Sıcaklık sıfırken en yüksek skoru seç. İlk k ve birikimli olasılık sınırları dışından 10.000 çekilişte hiç seçim yapma.
- [x] 32. **Anahtar ve değer önbelleği.** 128 adımın her birinde önbellekli puanları tam hesapla 10⁻⁵ içinde karşılaştır. Ayrılan baytları say.
- [x] 33. **Taslak doğrulama.** Küçük ağın önerdiği parçaları büyük ağ doğrulasın. Açgözlü üretimde aynı metni koruyarak kabul oranını ve geçen süreyi ölç.
- [x] 34. **Gramerle üretim.** Tipli bir çıktı şemasını üretim sırasında uygula. Bin örneğin tamamı ayrıştırılsın. Geçerli devam kalmadığında açık hata ver.
- [x] 35. **Bütçeli yanıt.** İşlem, bellek ve çıktı sınırlarını ayrı ayrı zorla. Yarım araç çağrısını çalıştırmadan hangi sınıra ulaşıldığını bildir.
- [x] 36. **Yanıt vermeme.** Güven eşiğini doğrulama kümesinde seç. Saklı testte hata, yanıtsız bırakma ve kalibrasyon eğrisini birlikte ver.

## 7. Metin dışı öğrenme ve uyarlama

- [x] 37. **Görüntü.** Ahsare ile üretilen üç geometrik şekli sınıflandır. Eğitimden ayrı konum ve ölçeklerde 300 örnekte en az %90 doğruluk ölç.
- [x] 38. **Ses.** Üç sentetik dalga ailesini ayırt et. Eğitimde olmayan frekans ve gürültü seviyeleri için karışıklık matrisi çıkar.
- [x] 39. **Zaman serisi.** Gelecek veriye bakmadan sentetik sensör akışındaki sıçramaları işaretle. Gecikmeyi, kaçırılan olayları ve yanlış alarmları say.
- [x] 40. **Ortak temsil.** Aynı şeklin Türkçe açıklaması ve görüntüsünü eşleştir. On seçenekli saklı aramada ilk tercih başarısını rastgele seçimle karşılaştır.
- [x] 41. **Düşük dereceli uyarlama.** Bir katmana LoRA ekle. Temel ağırlıkları sabit tut. Eki birleştirmeden ve birleştirerek elde edilen puanlar 10⁻⁵ içinde eşleşsin.
- [x] 42. **Seyrek uzman seçimi.** Dört küçük ağdan her girdi için ikisini yürüt. Seçilmeyenlerin çalışma sayısının sıfır olduğunu ve yük dağılımını göster.

## 8. Ahsare kuralları ile öğrenen modellerin birlikte çalışması

- [x] 43. **Önce kesin çözüm.** Desteklenen 150 yerel isteği model bağlıyken tekrarla. 120 işlemi ve 30 soruyu modelin ileri hesabını hiç çağırmadan üret.
- [x] 44. **Karşı örnekten ders.** Yanlış eşik önerisini reddeden denetçi en küçük karşı örneği eğitim adayı olarak saklasın. Onaysız aday eğitim kümesine geçmesin.
- [x] 45. **Kararın kaynağı.** Her sonuçta hangi kuralın, hangi model sürümünün veya hangi kullanıcı kararının etkili olduğunu göster. Kayıtla aynı sonucu yeniden üret.
- [x] 46. **Sözleşmeli model değişimi.** Yeni modelin eski sürüme göre farklı karar verdiği ilk örneği bul. Korunan örnek değiştiğinde sürüm geçişini durdur.
- [x] 47. **En az soruyla açıklık.** İki olası kuralı ayıran tek girdi üret. Yanıt gelmeden dosya değişmesin. Yanıttan sonra uyumsuz kuralı ele.
- [x] 48. **Yetki sınırı.** Modelin ürettiği araç isteklerini tip, hedef ve izin açısından incele. Yetkisiz 100 denemede sıfır yazma ve sıfır ağ erişimi doğrula.

## 9. Donanımdan bağımsız referans

- [x] 49. **Ahsare işlem kitaplığı.** Eğitimde kullanılan her hızlandırılmış işlemin küçük bir saf Ahsare karşılığını yaz. Her işlem için sonuç ve türev testi çalıştır.
- [x] 50. **Aygıt seçimi.** CPU ve GPU yollarını aynı ağırlıklarla dene. İstenen aygıt bulunmadığında sessiz geçişi engelle ve çalışan aygıtı kaydet.
- [x] 51. **Düşük bitli çıkarım.** Eğitilen küçük ağın ağırlıklarını üç değerle ifade et. Dosya boyutunu, ek ölçek maliyetini, süreyi ve kalite kaybını tam hassasiyetle karşılaştır.
- [x] 52. **İşlem birleştirme.** Matris, bias ve aktivasyonu birleştir. Ara tampon sayısını azalt. Çıktı ile türev sapmasını ayrı ayrı ölç.
- [x] 53. **Tarayıcıda çıkarım.** Aynı kayıtla ağ bağlantısı kapalı WebAssembly ve yerel CPU üzerinde 100 girdinin sınıf kararlarını karşılaştır.
- [x] 54. **Platform matrisi.** Linux, macOS ve Windows'ta sabit veri ve tohumla üç eğitim yap. En büyük sayısal farkı, sınıf uyumunu ve başarısız işleri göster.

## 10. Sonucun bağımsız doğrulanması

- [x] 55. **Veri kaydı.** Her eğitim paketine izin, kaynak sürümü, bölme yöntemi ve içerik özeti ekle. Kaynağı eksik paketin yayımlanmasını engelle.
- [x] 56. **Model dosyası denetimi.** Kesik veri, geçersiz sayı, yinelenen sözcük ve aşırı boyut içeren kayıtları belleği tüketmeden reddet. Her biri için ayrı hata kodu ver.
- [x] 57. **Öğrenme kontrolü.** Beş tohumda gerçek ve karıştırılmış etiketlerle eğitim yap. Saklı veri başarısını ve değişkenliğini çoğunluk sınıfıyla birlikte ver.
- [x] 58. **Hesap maliyeti.** Eğitim adımı, tahmin başına işlem, tepe bellek ve gecikme dağılımını ölç. Isınma ve kayıt yüklemeyi ayrı göster.
- [x] 59. **Geliştirme maliyeti.** Aynı 30 model geliştirme işinde ajan girdisi, çıktısı, düzeltme turları ve ilk deneme başarısını karşılaştır. Başarısız denemelerin maliyetini dahil et.
- [x] 60. **Bağımsız teslim sınavı.** Temiz bir ortamda yalnızca hazır Ahsare yürütücüsü, `.ahs` kaynakları ve izinli ham veriden sözlük, model, kayıt, değerlendirme ve üretimi yeniden oluştur. Ağ, haricî model, Python ve Rust araç zinciri olmadan süreç izini yayımla.

## Değerlendirme kuralı

Her deney kullanılan veri sürümünü, çalıştırıcı sürümünü, tohumu, hata toleransını ve başarısız denemeleri içermeli. Geliştirme sırasında ajana giden tokenlar ile eğitilen modelin işlediği tokenlar ayrı ölçülmeli. Birkaç doğru örnek genel dil yeteneği kanıtı sayılmamalı. [Yerel işlemlerin sonuçları](LOCAL_CHECKS.md) ayrı bir sınamadır.
