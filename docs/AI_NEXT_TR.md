# Ahsare ile yapay zekâ geliştirme · 30 yeni hedef

[İlk 60 hedef](AI_ROADMAP_TR.md) ve [önceki deneyler](AI_SCALE_TR.md) üzerine kurulan çalışma listesi. İlk öncelik, eldeki modeli daha düşük maliyetle yeni verilere uyarlamak. [Ölçümler ve sınırlar](AI_ADAPT_TR.md) ayrı tutulur.

**Yayım kararı.** Geliştirme dalında kal. Parametre artışı, tek eğitim örneğindeki düşüş veya testlerin geçmesi tek başına yayıma yetmez. Bu aşama için önerilen somut kazanım, aynı uyarlama sonucunda iki farklı ortamda yükleme dahil ortanca süreyi en az %20 düşürmek. Karşılaştırma 75. hedefteki düzenle yapılır. Eğitimdeki iyileşmeden ajan token tasarrufu sonucu çıkarılmaz. Yayım öncesinde bağımsız tekrar, hata kontrolleri ve mevcut sürüm sınamaları aranır.

**Durum.** İlk 14 hedef ve 85. hedef belirtilen örneklerde doğrulandı. [91–126 arasındaki yeni hedefler](AI_CODE_TR.md) ayrı izleniyor. [Oturum ve düzenleme maliyetleri](AI_ORDER_TR.md) belirli iletiler üzerinden ölçüldü. İki bağımsız ajanla yapılacak 88. hedef açık kalıyor. 75. hedef açık. Bir sentetik görev iki işletim sisteminde tekrarlandı. İzinli iki gerçek iş yükü ile bellek ve süre ölçümleri bekleniyor. GPU sınaması hız kazancı göstermedi.

## 1. Büyük modeli çalıştırma

- [x] 61. 792 genişlikte ve 21 simgede 10.069.488 parametreyi oluşturmadan say. Ham ağırlık ve iki momentin bellek maliyetini ayrı ver.
- [x] 62. Aynı boyutta sıfırdan ileri geçiş, geri yayılım ve AdamW adımı yap. Sonlu gradyanları ve tek örnekte kayıp düşüşünü denetle.
- [x] 63. İki adım eğit, kaydet, iki adım daha eğit. Tüm durumu kesintisiz dört adımla bayt bayt karşılaştır.
- [x] 64. 10 milyon parametreli kaydı yalnızca ağırlıklara indir. Yeniden yükle ve ayrılmış metinde puanla.
- [x] 65. Genişlik sınırı, bozuk kayıt ve plan aşımını ayrı hata kodlarıyla reddet. Küçük eski kayıtların okunabildiğini sına.

## 2. Taşınabilir ve küçük uyarlamalar

- [x] 66. İlk 21 matrisi dondur. Sadece son izdüşüm için gradyan ve iki AdamW momenti oluştur.
- [x] 67. Tam geri yayılımın son katman gradyanlarını doğrudan hesapla karşılaştır. En büyük mutlak fark 10⁻⁹ altında kalsın.
- [x] 68. Tekrarlanan metinlerin son katmana girişlerini bellekte tut. Aynı örnek için donmuş gövdeyi bir kez çalıştır.
- [x] 69. Ara değerler için bayt bütçesi koy. Yetersiz bütçede yeniden hesapla ve önbellekli güncellemeyle aynı sonucu al.
- [x] 70. Son katmanı ayrı bir dosyada taşı. Hatalı temel model, biçim ve şekli reddet. Asıl kaydı değişmeden koru.

## 3. Kullanıcıya yansıyan maliyeti ölçme

- [x] 71. Uyarlamanın kaydını açıp puanla ve metin üret. Uyarlamayı kaldırınca eski çıktıyı geri al.
- [x] 72. Yeni katman dosyasını tam ağırlık dosyasıyla bayt cinsinden karşılaştır. 10 milyon parametreli modelde %1'in altını hedefle.
- [x] 73. Donmuş modelin aynı görevi tam geri yayılımla çözen referansıyla ağırlıkları karşılaştır. İki yöntemde aynı veriyi ve sırayı kullan.
- [x] 74. Aynı girişlerle önbellekli ve önbelleksiz çalışmayı dönüşümlü sırada en az beşer kez ölç. Yükleme ve yazma dahil süreleri sakla.
- [ ] 75. İki gerçek veri işinde Linux ve macOS üzerinde aynı deneyi bağımsız tekrarla. Beş eşleştirilmiş koşunun ortancasını, bellek tepesini ve olumsuz sonuçları yayımdan önce listele.

## 4. Donanım ve büyük veri

- [ ] 76. GPU çalışmasında katman başına gönderilen ve geri okunan baytları say. GPU kurulum süresini ayır.
- [ ] 77. Aynı gövdeyi kullanan iki istekte donmuş ağırlıkları GPU belleğinde tut. İkinci istekte tekrar yükleme yapılmadığını doğrula.
- [ ] 78. Bellek sınırı aşılınca ayrılmış tamponları bırak ve istenen aygıttan sessizce ayrılmadan hata döndür.
- [ ] 79. Birleştirilmiş matris işlemini CPU ile üç boyutta karşılaştır. Isınma sonrasında 30 örnekte ortanca ve yüzde 95 gecikmeyi raporla.
- [ ] 80. İzin kaydı olan en az 10.000 belgeyi parçalarla eğitime al. Kesintiden sonra sıra ve örnek sayısı aynı kalsın.

## 5. Genelleme ve Ahsare kodu

- [ ] 81. Kaynak ve konu temelinde ayrılmış yeni Türkçe sınama kümesini eğitimden önce sabitle. Yakın kopya ve örtüşme raporunu kaydet.
- [ ] 82. Karakter, bayt ve BPE sözlüklerini aynı eğitim bütçesiyle karşılaştır. Bilinmeyen karakter için kayıpsız geri dönüşü sına.
- [ ] 83. En az üç başlangıçta daha önce görülmeyen konularda ikili sıklık ve karışım tahmincilerini geçip geçmediğini ölç.
- [ ] 84. İzinli Ahsare kaynaklarını proje bazında ayır. Aynı işlevin küçük değişikliklerinin sınamaya sızmasını engelle.
- [x] 85. Ahsare ile yazılmış modeli 100 ayrı kod tamamlama işinde sına. Ayrıştırma, tip denetimi ve davranış başarısını ayrı say. [Deney](../examples/ai/code/README.md) tek tamsayı girdili sınırlı işlevleri kapsar.

## 6. Ajan maliyeti ve yayım kanıtı

- [ ] 86. Düzenleme için yalnız gerekli imzaları ve etkileri seçen bağlamı 100, 500 ve 1.500 token bütçelerinde dene. Sığmayan kritik bilgiyi bildir.
- [ ] 87. Kod tamamlama sırasında geçerli adları kapsam ve tip ile sınırla. Hatalı öneri ve yanlış elenen geçerli öneri sayılarını birlikte ölç.
- [ ] 88. Aynı 30 değişikliği iki ajanla tam dosya ve anlamsal düzenleme yollarında tekrarla. Başarısız turlar ve araç yanıtları dahil toplam tokenları say.
- [ ] 89. Doğruluk gerilemeden çiftler arasındaki maliyet farkı için belirsizlik aralığı hesapla. Kaybedilen görevleri de göster.
- [ ] 90. Bağımsız bir ortamda sabit sürüm ve veriyle kazanımı yeniden üret. Ölçütler sağlanırsa tüm platform sınamalarından sonra sürüm notuna kanıtı ekle ve yayıma geç.
