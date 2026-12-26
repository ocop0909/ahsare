# Ahsare kodu üreten model için 36 hedef

[61–90 arasındaki hedefler](AI_NEXT_TR.md) ve açık işler korunuyor. Bu aşamanın somut sorusu, sınırlı Türkçe işlem tarifinden üretilen bir işlevin hangi girdilerde yanlış davrandığını modelden bağımsız bulabilmek. Çalışmalar geliştirme dalında. [Deney raporu ve kullanım](../examples/ai/code/README.md) işaretlenen kapsamın sınırlarını gösterir.

İlk 24 hedefin ardından [genişletilmiş deney](AI_ORDER_TR.md) 115–126 arasındaki 12 hedefi kapsadı. Böylece 36 hedefin tamamı tanımlı deney kapsamında kontrol edildi. Kör ölçüm iki dış projeden altı yapılandırılmış görevi kapsıyor. Serbest cümlelerden oluşan ek denemede altı isteğin tamamı reddedildi. İlk 100 görevde üç başlangıçta denetimli önerilerden 88–89 tanesi doğru çıktı. Kalanlar için ek örnek istendi. Ayrı hazırlanan 24 görevde her koşuda 22 doğru ve iki ek soru görüldü.

[Sıradaki 50 hedef](AI_INTENT_TR.md) Türkçe ve İngilizce isteklerin doğrulanmış değişikliklere dönüşmesini ve toplam ajan maliyetini ele alır.

## Eğitim ve model dosyası

- [x] 91. On işlem için 50 özgün Türkçe ifade hazırla. Her sınıfta beş farklı ifade bulunsun.
- [x] 92. Sözlüğü eğitim verisinden çıkar. Sınıfı eksik veya ifadeleri tekrarlı eğitim kümesini reddet.
- [x] 93. İşlem sınıflandırıcısını Ahsare ile sıfırdan eğit. Üç ayrı başlangıçta eğitim kaybını kaydet.
- [x] 94. Aynı başlangıçla iki eğitimden bayt bayt aynı model dosyasını al.
- [x] 95. İşlem adlarını ve ağırlıkları sakla. Yanlış sınıf sırasını ve matris boyutunu yüklemeden reddet.
- [x] 96. Toplama ve çıkarma etiketlerini yer değiştirip tekrar eğit. Aynı girdinin önerisi etiketlerle birlikte değişsin.

## Kod yazma

- [x] 97. Bir parametreli ve saf `apply` işlevi üret. İmzadaki türü ve boş etki listesini denetle.
- [x] 98. Tek istek içinde bir, iki ve üç işlem üret. Dördüncü işlemi açık hatayla reddet.
- [x] 99. İlk görevlerde her adımda tek bir 1–9 sabiti kabul et. Genişletilmiş aralık 115. hedeftedir. Çift sabit ve bilinmeyen sözcükleri reddet.
- [x] 100. Tamsayı ve mantıksal sonuç isteyen görevleri ayır. Ara adımda mantıksal dönüşümü reddet.
- [x] 101. Olasılığı yüksek üç ayrı ifadeyi sırala. Aynı girdide aynı sırayı yeniden üret.
- [x] 102. Tek istekte tekrarlanan aynı işlem sözlerini farklı sayılarla da aynı biçimde yorumla.

## Çalıştırmadan önce ve çalışırken

- [x] 103. İzinli ifade biçimlerini üreticiden bağımsız denetle. İkinci komutu ve beklenmeyen türü çalıştırma.
- [x] 104. Sözdizimi hatalı örneği ayrıştırma aşamasında yakala ve statik denetimden ayrı say.
- [x] 105. Bildirilen imzaya ek olarak yorumlayıcının döndürdüğü gerçek değer türlerini karşılaştır.
- [x] 106. Aynı girdiye çelişkili iki sonuç veren örnek kümesini reddet.
- [x] 107. İlk önerinin yanlış, ikincinin doğru olduğu örnekte ikinciyi seç. Hiçbiri geçmezse kaynak döndürme.
- [x] 108. Aynı örnekleri geçen adaylar farklı davranıyorsa −32 ile 32 arasında mutlak değeri en küçük ayırıcı girdiyi ve seçenekleri göster.

## Başarıyı ölçme

- [x] 109. 100 farklı bileşik görev oluştur. 65 girdide eşdeğer olanları çıkar, veri sürümünü sabitle.
- [x] 110. Eğitimde görülen sözcük dizileri ile yeni birleşimleri 50'şer görevde ayrı ölç.
- [x] 111. Öğrenen modeli sözcük sayımına dayalı yöntemle aynı üretim ve seçim koşullarında karşılaştır.
- [x] 112. Her görevde beş açık örnekle aday seç. Diğer 60 beklenen sonucu seçimden ayrı tut.
- [x] 113. İlk aday, örnekleri geçen ilk aday ve belirsizlikte duran yöntem için doğruları, yanlış kabulleri ve boş sonuçları ayrı ver.
- [x] 114. Tek soruya doğru yanıt geldiğini varsayan deneyi ayır. Açılan girdiyi geri kalan 59 girdinin puanına katma.

## Daha geniş programlar

- [x] 115. Tek parametreli işlevde −999 ile 999 arasındaki sabitleri ayrıştır. Sınırların iki tarafında da doğru davranışı sına.
- [x] 116. İki isimli girdi ve ters operand sırasını destekle. 40 çıkarma ve karşılaştırma görevinde değişken karışmasını say.
- [x] 117. Koşullu dönüşleri öğren. 30 eşik görevinde sınır altı, eşitlik ve sınır üstü davranışını denetle.
- [x] 118. Liste dönüşümleri için boş, tek elemanlı ve tekrarlı listelerden oluşan en az 30 bağımsız sınama yaz.
- [x] 119. Hatayı saklamadan, geriye doğru uyumlu bir işlev gövdesi öner. Eski çağıranların en az 20 sözleşmesini karşılaştır.
- [x] 120. İki ayrı modülde aynı ada sahip işlevleri çözümle. Yanlış modüle uygulanan düzenleme sayısı sıfır olsun.

## Ürüne geçiş

- [x] 121. Sözcük sırasını öğrenen ikinci modeli aynı veri ve bütçeyle karşılaştır. Ters sırada anlamı değişen 30 örnek ekle.
- [x] 122. Eğitimde hiç kullanılmayan iki bağımsız proje ve insan yazımı görevlerle ayrı bir kör sınama düzenle.
- [x] 123. Kalıcı kimlikle seçilen gerçek bir işlev için yalnız dönüş ifadesini değiştir. Önizleme ve geri alma sonrasında başlangıç dosyasını doğrula.
- [x] 124. Dosya değiştikten sonra eski öneriyi reddet. Eş zamanlı iki öneride veri kaybı olmadığını göster.
- [x] 125. Her doğru değişiklik başına giriş, çıktı, araç kullanımı, ek soru ve başarısız denemelerin token maliyetini karşılaştır.
- [x] 126. Ayrı bir çalıştırıcıda aynı test sürümüyle başarıyı yeniden ölç. Kalan yanlış kabulleri ve hata örneklerini kullanıcıya gösteren raporu yayıma hazırla.
