# Ahsare ile yapay zekâ yazmak için 60 hedef

Bir geliştirici ham veriden başlayıp öğrenen bir sistemi yalnızca Ahsare kaynaklarıyla kurabilmeli. Model mimarisi, veri hazırlama, türevler, eğitim döngüsü, karar politikası ve değerlendirme okunabilir `.ahs` dosyalarında yaşamalı. Donanım hızlandırması çıkarıldığında aynı deneyi CPU üzerinde çalıştıran bir Ahsare uygulaması kalmalı. Modelin karar verdiği yerlerle kesin kuralların çalıştığı yerler ayırt edilebilmeli.

[Çalışan ilk örnek](../examples/ai/README.md) elle yazılmış geri yayılımla iki katmanlı bir ağ eğitiyor. Derleyici ve çalışma zamanı bugün Rust kullanıyor. Modelin Python veya Rust kaynak dosyasına, ayrı bir eğitim servisine ya da önceden eğitilmiş bir ağa ihtiyacı yok.

Aşağıdaki 60 madde yeni geliştirme hedefidir. Her kutu ancak belirtilen sınamanın girdisi, sonucu ve tekrarlama komutu kayda girince kapanır. Sayılar kabul eşikleridir. İlk aşamada 01, 02, 07, 08, 12 ve 19 üzerinde çalışarak elle yazılan türevi otomatik türevle karşılaştıracağız. İlk büyük teslim 30'daki küçük dil modeli olacak.

## 1. Tensörleri dilin anlayabileceği hâle getirmek

- [ ] 01. **Adlandırılmış eksenler.** Örnek ve özellik eksenleri aynı uzunlukta olsa bile ters bağlanan katmanı çalıştırmadan önce işaretle.
- [ ] 02. **Matris çarpımı.** Dikdörtgen, tek satırlı ve tek sütunlu 100 çarpımı düz Ahsare döngüsüyle karşılaştır. Uyumsuz iç boyut için iki şekli de göster.
- [ ] 03. **Yayınlama kuralları.** Tek bias vektörünü bütün örneklere uygula. Uyuşmayan eksende ilk hatayı bildir ve girdi tensörlerini değişmeden bırak.
- [ ] 04. **Kopyasız dilimler.** Bir tensörün ilk yarısını görüntülerken ikinci bir veri tamponu ayrılmadığını bellek sayacıyla doğrula. Çakışan yazmayı reddet.
- [ ] 05. **Hassasiyet sözleşmesi.** Aynı ağın 32 ve 64 bit hesaplarını çalıştır. Azami mutlak sapmayı ve ilk taşan işlemi raporla.
- [ ] 06. **Eğitim öncesi kapasite hesabı.** Parametre, aktivasyon ve iyileştirici durumunu ayrı hesapla. Sabit şekilli örnekte ölçülen tensör belleğini %10 içinde kestir.

## 2. Ahsare içinde otomatik türev

- [ ] 07. **Ters yönde türev.** Toplama, çarpma, üs, logaritma ve tanh işlemlerinden oluşan bir ifadeyi yalnızca ileri yön kodundan türet. Sayısal farktan sapma 10⁻⁶ altında kalsın.
- [ ] 08. **Paylaşılan parametreler.** İki kolda kullanılan aynı ağırlığın gradyanını biriktir. x² + x² için 11 noktada 4x elde et.
- [ ] 09. **Tensör türevleri.** Matris çarpımı, bias ve eksene göre toplamın türevlerini tek ve çok örnekli girdilerde sayısal farkla denetle.
- [ ] 10. **Öğrenmeyi durdurma.** Dondurulan katman 100 adımda bit düzeyinde aynı kalsın. Açık katmanın en az bir ağırlığı değişsin.
- [ ] 11. **Bellek karşılığında yeniden hesaplama.** Derin örnekte ara değerleri yeniden üret. Aynı gradyanları 10⁻⁶ içinde koruyup tepe aktivasyon belleğini en az %25 azalt.
- [ ] 12. **Türev denetçisi.** Mevcut XOR ağında otomatik ve elle yazılan 22 türevi karşılaştır. Bilerek bozulan tek türevin katmanını, satırını ve sütununu bul.

## 3. Kesintiye dayanıklı eğitim

- [ ] 13. **Mini gruplar.** Beş örneği ikişer işle. Son tek örneğin kaybolmadığını ve ağırlıklı ortalamanın tam veri kaybıyla eşleştiğini göster.
- [ ] 14. **AdamW.** İlk üç adımın ağırlıklarını, iki momenti ve ayrık ağırlık azaltmasını elle hesaplanan küçük tabloyla doğrula.
- [ ] 15. **Gradyan sınırı.** Normu 5 olan vektörü yönünü koruyarak 1'e indir. Sıfır vektörünü ve sınır altını değiştirme.
- [ ] 16. **Öğrenme hızı takvimi.** Isınma ve kosinüs azalma eğrisinde ilk, geçiş ve son adımları sabit beklenen değerlerle test et.
- [ ] 17. **Kesintiden dönüş.** Ağırlık, iyileştirici, sıra, rastgelelik ve adımı kaydet. 40 + 60 adımın tek CPU'da kesintisiz 100 adımla aynı sonucu verdiğini denetle.
- [ ] 18. **Erken durma.** Doğrulama kaybı üç tur iyileşmeyince en iyi kayda dön. Karar sırasında test kümesine erişilmediğini kaydet.

## 4. Türkçe öncelikli veri araçları

- [ ] 19. **Kayıpsız bayt kodlayıcı.** Türkçe harfler, birleşik Unicode, boşluklar, yeni satırlar ve emoji içeren 1.000 metni kodlayıp birebir geri aç.
- [ ] 20. **Ahsare ile alt sözcük öğrenme.** Eşit frekansta sabit seçim kullanan BPE eğit. Aynı veriyle iki çalıştırmada aynı sözlüğü ve birleşim sırasını üret.
- [ ] 21. **Belge akrabalığı.** Aynı belgenin satır sonu, boşluk ve küçük düzeltme farkı olan kopyalarını eğitim ve test arasında yakala. Yanlış eşleşmeleri de say.
- [ ] 22. **Akışta veri okuma.** 1 GiB satır verisini en fazla 64 MiB ek veri tamponuyla tara. Satır sayısını ve sırasını doğrula.
- [ ] 23. **Tekrarlanabilir karıştırma.** Sabit tohumda aynı sırayı üret. 10.003 kayıtta eksik ve yinelenen kimlik olmadığını göster.
- [ ] 24. **Değişken uzunluk.** Kısa metinleri doldurup aynı gruba al. Dolgu değerleri değiştiğinde gerçek konumların kaybı ve türevi değişmesin.

## 5. Sıfırdan küçük bir dil modeli

- [ ] 25. **Gömme tablosu.** Aynı sözcüğün farklı yerlerden gelen türevlerini tek satırda topla. Kullanılmayan satırların türevini sıfır tut.
- [ ] 26. **Nedensel dikkat.** Bir metnin sonunu değiştir. Önceki konumların tahminleri aynı kalsın ve geleceğe verilen dikkat sıfır olsun.
- [ ] 27. **Konum bilgisi.** Döner konum kodlamasının vektör normunu koruduğunu ve toplu hesapla adım adım hesabın eşleştiğini göster.
- [ ] 28. **Normalleştirme ve artık bağlantı.** RMSNorm'u sıfır ve büyük girdilerde sonlu tut. Yan kol sıfırken artık bağlantı girdiyi aynen versin.
- [ ] 29. **Çok başlı blok.** İki dikkat başını ve ileri beslemeli katmanı birleştir. Her başın çıktısını bağımsız hesapla karşılaştır. Bölünemeyen boyutu reddet.
- [ ] 30. **İlk üretici model.** İki bloklu bir Transformer'ı izinli Türkçe metinden rastgele ağırlıklarla eğit. Ayrı belgelerde üç tohumun ortalama bayt başına kaybı tekli frekans temelini geçsin. Örnek çıktıları yayımla.

## 6. Sınırlı ve ölçülebilir üretim

- [ ] 31. **Örnekleme.** Sıcaklık sıfırken en yüksek skoru seç. İlk k ve birikimli olasılık sınırları dışından 10.000 çekilişte hiç seçim yapma.
- [ ] 32. **Anahtar ve değer önbelleği.** 128 adımın her birinde önbellekli puanları tam hesapla 10⁻⁵ içinde karşılaştır. Ayrılan baytları say.
- [ ] 33. **Taslak doğrulama.** Küçük ağın önerdiği parçaları büyük ağ doğrulasın. Açgözlü üretimde aynı metni koruyarak kabul oranını ve geçen süreyi ölç.
- [ ] 34. **Gramerle üretim.** Tipli bir çıktı şemasını üretim sırasında uygula. Bin örneğin tamamı ayrıştırılsın. Geçerli devam kalmadığında açık hata ver.
- [ ] 35. **Bütçeli yanıt.** İşlem, bellek ve çıktı sınırlarını ayrı ayrı zorla. Yarım araç çağrısını çalıştırmadan hangi sınıra ulaşıldığını bildir.
- [ ] 36. **Yanıt vermeme.** Güven eşiğini doğrulama kümesinde seç. Saklı testte hata, yanıtsız bırakma ve kalibrasyon eğrisini birlikte ver.

## 7. Metin dışı öğrenme ve uyarlama

- [ ] 37. **Görüntü.** Ahsare ile üretilen üç geometrik şekli sınıflandır. Eğitimden ayrı konum ve ölçeklerde 300 örnekte en az %90 doğruluk ölç.
- [ ] 38. **Ses.** Üç sentetik dalga ailesini ayırt et. Eğitimde olmayan frekans ve gürültü seviyeleri için karışıklık matrisi çıkar.
- [ ] 39. **Zaman serisi.** Gelecek veriye bakmadan sentetik sensör akışındaki sıçramaları işaretle. Gecikmeyi, kaçırılan olayları ve yanlış alarmları say.
- [ ] 40. **Ortak temsil.** Aynı şeklin Türkçe açıklaması ve görüntüsünü eşleştir. On seçenekli saklı aramada ilk tercih başarısını rastgele seçimle karşılaştır.
- [ ] 41. **Düşük dereceli uyarlama.** Bir katmana LoRA ekle. Temel ağırlıkları sabit tut. Eki birleştirmeden ve birleştirerek elde edilen puanlar 10⁻⁵ içinde eşleşsin.
- [ ] 42. **Seyrek uzman seçimi.** Dört küçük ağdan her girdi için ikisini yürüt. Seçilmeyenlerin çalışma sayısının sıfır olduğunu ve yük dağılımını göster.

## 8. Ahsare kuralları ile öğrenen modellerin birlikte çalışması

- [ ] 43. **Önce kesin çözüm.** Desteklenen 150 yerel isteği model bağlıyken tekrarla. 120 işlemi ve 30 soruyu modelin ileri hesabını hiç çağırmadan üret.
- [ ] 44. **Karşı örnekten ders.** Yanlış eşik önerisini reddeden denetçi en küçük karşı örneği eğitim adayı olarak saklasın. Onaysız aday eğitim kümesine geçmesin.
- [ ] 45. **Kararın kaynağı.** Her sonuçta hangi kuralın, hangi model sürümünün veya hangi kullanıcı kararının etkili olduğunu göster. Kayıtla aynı sonucu yeniden üret.
- [ ] 46. **Sözleşmeli model değişimi.** Yeni modelin eski sürüme göre farklı karar verdiği ilk örneği bul. Korunan örnek değiştiğinde sürüm geçişini durdur.
- [ ] 47. **En az soruyla açıklık.** İki olası kuralı ayıran tek girdi üret. Yanıt gelmeden dosya değişmesin. Yanıttan sonra uyumsuz kuralı ele.
- [ ] 48. **Yetki sınırı.** Modelin ürettiği araç isteklerini tip, hedef ve izin açısından incele. Yetkisiz 100 denemede sıfır yazma ve sıfır ağ erişimi doğrula.

## 9. Donanımdan bağımsız referans

- [ ] 49. **Ahsare işlem kitaplığı.** Eğitimde kullanılan her hızlandırılmış işlemin küçük bir saf Ahsare karşılığını yaz. Her işlem için sonuç ve türev testi çalıştır.
- [ ] 50. **Aygıt seçimi.** CPU ve GPU yollarını aynı ağırlıklarla dene. İstenen aygıt bulunmadığında sessiz geçişi engelle ve çalışan aygıtı kaydet.
- [ ] 51. **Düşük bitli çıkarım.** Eğitilen küçük ağın ağırlıklarını üç değerle ifade et. Dosya boyutunu, ek ölçek maliyetini, süreyi ve kalite kaybını tam hassasiyetle karşılaştır.
- [ ] 52. **İşlem birleştirme.** Matris, bias ve aktivasyonu birleştir. Ara tampon sayısını azalt. Çıktı ile türev sapmasını ayrı ayrı ölç.
- [ ] 53. **Tarayıcıda çıkarım.** Aynı kayıtla ağ bağlantısı kapalı WebAssembly ve yerel CPU üzerinde 100 girdinin sınıf kararlarını karşılaştır.
- [ ] 54. **Platform matrisi.** Linux, macOS ve Windows'ta sabit veri ve tohumla üç eğitim yap. En büyük sayısal farkı, sınıf uyumunu ve başarısız işleri göster.

## 10. Sonucun bağımsız doğrulanması

- [ ] 55. **Veri kaydı.** Her eğitim paketine izin, kaynak sürümü, bölme yöntemi ve içerik özeti ekle. Kaynağı eksik paketin yayımlanmasını engelle.
- [ ] 56. **Model dosyası denetimi.** Kesik veri, geçersiz sayı, yinelenen sözcük ve aşırı boyut içeren kayıtları belleği tüketmeden reddet. Her biri için ayrı hata kodu ver.
- [ ] 57. **Öğrenme kontrolü.** Beş tohumda gerçek ve karıştırılmış etiketlerle eğitim yap. Saklı veri başarısını ve değişkenliğini çoğunluk sınıfıyla birlikte ver.
- [ ] 58. **Hesap maliyeti.** Eğitim adımı, tahmin başına işlem, tepe bellek ve gecikme dağılımını ölç. Isınma ve kayıt yüklemeyi ayrı göster.
- [ ] 59. **Geliştirme maliyeti.** Aynı 30 model geliştirme işinde ajan girdisi, çıktısı, düzeltme turları ve ilk deneme başarısını karşılaştır. Başarısız denemelerin maliyetini dahil et.
- [ ] 60. **Bağımsız teslim sınavı.** Temiz bir ortamda yalnızca hazır Ahsare yürütücüsü, `.ahs` kaynakları ve izinli ham veriden sözlük, model, kayıt, değerlendirme ve üretimi yeniden oluştur. Ağ, haricî model, Python ve Rust araç zinciri olmadan süreç izini yayımla.

## Değerlendirme kuralı

Her deney kullanılan veri sürümünü, çalıştırıcı sürümünü, tohumu, hata toleransını ve başarısız denemeleri içermeli. Geliştirme sırasında ajana giden tokenlar ile eğitilen modelin işlediği tokenlar ayrı ölçülmeli. Birkaç doğru örnek genel dil yeteneği kanıtı sayılmamalı. [Yerel işlemlerin sonuçları](LOCAL_CHECKS.md) ayrı bir sınamadır.
