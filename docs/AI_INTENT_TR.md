# Türkçe ve İngilizce isteklerden doğrulanmış değişikliğe · 50 hedef

[English](AI_INTENT.md) · [Dene](../examples/ai/intent/README_TR.md) · [Ölçümler ve kayıplar](../bench/intent/README_TR.md)

[Önceki 36 hedef](AI_CODE_TR.md) · [Deney sonuçları](AI_ORDER_TR.md) · [Açık altyapı işleri](AI_NEXT_TR.md) · [Mevcut yerel komutlar](LOCAL.md)

**Ana sınama** bir geliştiricinin kendi sözleriyle istediği değişikliği Ahsare'nin doğru yerde, izin verilen kapsamda ve daha az toplam tokenla gerçekleştirebilmesi. Modelin eğitimi, tahmini ve öneri üretimi `.ahs` kaynaklarındadır. Yerel komutlar ve doğrulayıcı kullanılır. Derlemeler GitHub Actions üzerinde yapılır.

İşaretler ölçüm raporundaki sınanmış kapsamı gösterir. Yapay örnekler mühendislik denetimleri için kullanıldı. Gerçek kullanıcı başarısı henüz ölçülmedi.

Önceki model yapılandırılmış altı dış görevde 14 örneği geçti. İngilizce açıklamalar doğrudan verildiğinde altı isteğin tamamı girdi biçiminde reddedildi. [Mevcut kural tabanlı yol](REQUESTS.md) bazı Türkçe eşik isteklerini zaten çözebiliyor. Yeni modelin katkısı bu yola karşı ölçülecek.

## İlk kullanım senaryosu

> Altın üyeler için ücretsiz kargoyu 500 liradan 300 liraya çek. Diğer üyeler aynı kalsın.

Ahsare ilgili işlevi bulmalı, para birimini doğrulamalı ve mevcut karşılaştırmanın eşitliği içerip içermediğini göstermeli. Başlangıç kuralı 500 ve üzeriyse altın üyelerde 299, 300, 499 ve 500 için eski ve yeni sonuçları sunmalı. Diğer üyelerde değişiklik olmadığını doğrulamalı. İki kargo kuralı aynı ölçüde uygunsa dosyaya dokunmadan hangisinin kastedildiğini sormalı.

## 1. Modelin daha önce görmediği görevler

- [ ] 127. En az dört izinli projeden Türkçe ve İngilizce için ayrı ayrı 120 insan yazımı değişiklik isteği derle. Her isteğin kaynağını ve kullanım iznini kaydet.
- [ ] 128. İstekleri proje ve yazar bazında ayır. Her dil için en az iki projeden 60 isteği kör sınamaya sakla. Kalan 60 isteği eğitim ve geliştirme için ayır. Aynı iş kuralının yeniden yazımlarını tek grupta tut.
- [ ] 129. Her dilin kör kümesinde 30 açık istek, 15 belirsiz istek ve 15 desteklenmeyen veya yasak istek bulundur. Eğitimden önce dağılımı ve veri özetini sabitle.
- [ ] 130. Her görev için beklenen hedefi, değişebilecek davranışı ve korunacak davranışı bağımsız incelemeyle belirle. Çözülemeyen yorum farklarını ayrıca kaydet.
- [x] 131. Önce geliştirme kümesinde mevcut yerel komutları ve önceki modeli çalıştır. Kaynak seçiminden doğrulamaya kadar ilk başarısız aşamayı kaydet.

## 2. Türkçe ve İngilizce istekleri çözümleme

- [x] 132. Ahsare içinde Türkçe büyük ve küçük harfleri, kesme işaretlerini ve sayı eklerini işle. 40 yazım çeşidinde özgün metindeki konumu koru.
- [x] 133. “500'den 300'e”, “200 azalt” ve “yüzde 40 düşür” ifadelerini ayır. 30 örnekte başlangıç değerini ve sonucu denetle.
- [x] 134. Ondalık virgül, binlik ayırıcı, lira ve kuruşu 30 örnekte tam sayı alt birimine dönüştür. Belirsiz ölçeği sessizce seçme.
- [x] 135. “Yalnız”, “hariç”, “dokunma” ve çift olumsuzluk içeren 30 karşıt cümle çiftinde izin verilen kapsamı karşılaştır.
- [x] 136. “Üzeri”, “en az”, “en fazla” ve “altında” için 40 görevde sınırın hemen altını, kendisini ve hemen üstünü test et.

## 3. Ahsare ile yazılmış öğrenen model

- [x] 137. İsteği hedef, işlem, koşul, değer, birim ve korunacak alanlara ayıran tür denetimli bir Ahsare veri yapısı tanımla. Eksik alanları görünür kıl.
- [x] 138. Hangi sözcüklerin hedefi, koşulu ve değeri belirttiğini öğrenen modeli Ahsare ile eğit. Üç başlangıçta her alanın doğruluğunu ayrı raporla.
- [x] 139. Daha önce görülmeyen kişi, ürün ve tutarları girdiden kopyala. 50 görevde kaynakta bulunmayan ad veya sayı üretimini say.
- [x] 140. Aynı bütçeyle kural tabanlı çözümü, öğrenen modeli ve ikisini birlikte kullanan yöntemi karşılaştır. Doğru işlem başına maliyeti ölç.
- [x] 141. Geliştirme kümesinde güven eşiğini seç ve dondur. Otomatik öneri, soru ve ret oranlarını yanlış kabul sayısıyla birlikte yayımla.

## 4. Doğru kodu ve bağımlılıkları bulma

- [x] 142. Projedeki iş terimlerini kalıcı işlev kimlikleriyle eşleştir. İki farklı projede aynı terimin farklı kurallara bağlanabildiğini sına.
- [x] 143. Dosya taşınması veya işlev adı değişmesi sonrasında kimlik eşleşmesini 20 örnekte koru. Yinelenen kimlikte dur.
- [x] 144. İmza, tür, çağıran ve etki bilgileriyle adayları sırala. 50 istekte doğru hedefin ilk sırada ve ilk üçte bulunma oranını ölç.
- [x] 145. Birbirine benzeyen 20 modül çiftinde yalnızca hedefi ayırmaya yarayan bilgiyi getir. Temelsiz seçimle yapılan yazma sayısı sıfır olsun.
- [x] 146. Çağrı zincirinde hedefin dolaylı etkilediği en kısa yolu göster. Döngülü ve çözülemeyen çağrıları kesin sonuçlardan ayrı bildir.

## 5. Belirsizliği tek soruyla azaltma

- [x] 147. “300 TL üzeri” ile “300 TL ve üzeri” gibi iki yorumun farklı sonuç verdiği en küçük girdiyi 25 örnekte bul.
- [x] 148. Birden fazla yorum kaldığında seçenekleri en fazla ayıran soruyu seç. İlk farklı girdiyi sorma yöntemine karşı ortalama tur sayısını ölç.
- [x] 149. Aynı oturumda “sadece altın üyeler” gibi kısa bir yanıtla eksik alanı tamamla. Önceden doğrulanmış diğer alanların değişmediğini denetle.
- [x] 150. Bekleyen soruyu proje, istek ve kaynak sürümüne bağla. Başka projeden, eski sürümden veya iptal edilmiş oturumdan gelen yanıtları reddet.
- [ ] 151. Soruya yanıt alınmazsa veya yanıt çelişkiliyse yazmayı durdur. Gerçek yanıtlarla varsayılan doğru yanıtları ayrı puanla.

## 6. Davranış farkını derleme

- [x] 152. Aynı niyeti anlatan 20 farklı cümleden aynı yapılandırılmış değişiklik planını üret. Metinden doğrudan çalıştırılabilir komut kabul etme.
- [x] 153. Mutlak tutar, göreli fark ve yüzdeyi eski değerle doğrula. Başlangıç uyuşmazlığı, taşma ve kesirli kuruş durumlarında açık karar iste.
- [x] 154. Tek bir kullanıcı grubuna özel değişiklik için koşullu dönüş öner. 20 senaryoda diğer grupların önceki sonuçlarını koru.
- [x] 155. İki bağımlı kuralı birlikte güncelle. İkinci kural doğrulanamazsa ilk dosyada da hiçbir değişiklik kalmadığını bayt düzeyinde kontrol et.
- [x] 156. Aynı isteği ikinci kez uyguladığında mutlak değişikliğin tekrarlanmasını ve aynı göreli indirimin yanlışlıkla iki kez yapılmasını önle.

## 7. Ahsare'nin modeli çağırmadan çözebileceği işler

- [x] 157. Mevcut komutlarla kesin çözülen 30 isteği model yüklemeden tamamla. Model çağrı sayısının sıfır olduğunu ölç.
- [x] 158. Verilen giriş ve çıkış örneklerinden aday eşik kurallarını çıkar. Birden çok uyumlu kural varsa ek örnek iste.
- [x] 159. Önerilen değişiklikten otomatik sınır testleri üret. Kasıtlı eklenen 20 karşılaştırma hatasının kaçını yakaladığını göster.
- [x] 160. Eski çağıranları bozan değişiklikte en küçük karşı örneği ve etkilenen çağrı yolunu tek yanıtta ver. Korumayı gevşetmeden yeniden öneri üret.
- [x] 161. Projenin `never` kurallarına aykırı istekleri modelden önce denetle. 20 yasak örnekte sıfır yazma, 20 geçerli örnekte yanlış ret sayısını raporla.

## 8. Proje hafızası ve token bütçesi

- [x] 162. Önceden incelenmiş bir hedef için yeni oturumda yalnızca değişen imzaları, etkileri ve kuralları aktar. 20 devirde tam okumaya göre token farkını ölç.
- [x] 163. Değişen bir bağımlılığın eski özeti geçersiz kıldığını saptayıp yalnız ilgili kayıtları yenile. Dolaylı bir değişikliğin atlanmadığını sına.
- [x] 164. Kritik bilgiler bütçeye sığmazsa eksik alanları ve gereken en küçük ek bütçeyi bildir. Eksik bağlamla yazma yapma.
- [ ] 165. En sık 20 hatayı konum, neden ve sonraki geçerli işlemle özetle. Tam hata metnine göre token maliyetini ve ilk düzeltme başarısını karşılaştır.
- [x] 166. Proje hafızasını başka bir ajan oturumunda yükle. 20 görevde kaynak kodu tekrar isteme sayısını, yanlış hatırlamayı ve toplam tokenı kaydet.

## 9. Ajanların güvenli biçimde birlikte çalışması

- [x] 167. Aynı davranışı farklı dosyalardan değiştiren iki önerinin çakışmasını 15 örnekte yazmadan önce yakala.
- [x] 168. Birbirinden bağımsız iki öneriyi iki sırayla uygula. Sonuçların ve korunan davranışların eşleştiğini 15 örnekte doğrula.
- [x] 169. Önizlemeyle yazma arasında bir bağımlılık veya proje kuralı değişirse eski onayı geçersiz kıl. Hedef dosya aynı kalsa bile denetle.
- [x] 170. Çok dosyalı yazmanın her aşamasında kesinti simüle et. Yeniden açıldığında yarım işlemi belirle ve başka bir ajanın sonraki değişikliğini ezmeden kurtar.
- [x] 171. Editör, komut satırı ve MCP aracında aynı planı aynı sürüme bağla. Yetkisiz veya ikinci kez kullanılan yazma onaylarını reddet.

## 10. Bağımsız doğrulama ve yayım kararı

- [ ] 172. Modeli, eşikleri, görevleri ve ölçüm kodunu sabitle. Kör kümenin cevaplarını öneriler kaydedildikten sonra aç. Başarısız örnekleri de koru.
- [ ] 173. Kör kümedeki 30 açık isteğin en az 24'ünde doğru hedef ve doğru davranışa ulaşmayı hedefle. Yardımsız ve ek soruyla çözülenleri ayrı say.
- [ ] 174. 15 belirsiz ve 15 yasak veya desteklenmeyen istekte onaysız yazma ve yanlış kabul sayısını sıfırda tut. Tüm istekleri reddeden yöntemin başarı sayılmasını önle.
- [ ] 175. Önceki 88–89. hedeflerin iki ajanlı ölçümünü bu akışa uygula. Başarısız turlar dahil doğru değişiklik başına toplam tokenda en az %20 düşüşü doğruluk kaybı olmadan hedefle. Eşleştirilmiş %95 güven aralığını ver. Aralık sıfırı içerirse kazancı kesinleşmiş sayma.
- [x] 176. Aynı sürümü bağımsız GitHub çalıştırıcılarında yeniden sına. Linux, Windows ve macOS sonuçlarını, kaybedilen görevleri ve kanıt sınırlarını yayıma hazırla. Kazanım tekrarlanmazsa geliştirme dalında kal.

## Nasıl sayacağız?

Bir görev ancak hedef, beklenen davranış ve koruma denetimleri birlikte geçerse doğru sayılır. Testle gözlenen davranış ile desteklenen alt kümede kanıtlanan eşdeğerlik ayrı yazılır. İlk deneme, ek sorudan sonraki sonuç ve ret sayıları birleştirilmez.

Maliyet hesabında aynı görevlerin tüm girişleri, çıkışları, araç mesajları, ek soruları ve başarısız denemeleri toplanır. Toplam, doğrulanmış doğru değişiklik sayısına bölünür. Hiç doğru değişiklik yoksa yöntem başarısızdır. Yerel modelin işlem süresi ve bellek kullanımı ayrıca raporlanır.

Önceki 75–84 ve 86–90 arasındaki açık işler geçerliliğini korur. 127–130 için izinli insan örnekleri, 151 ve 165 için gerçek yanıtlar ve bağımsız düzeltmeler bekleniyor. 172–175 için yapay denetim ayrı tutulur. Kör sınamadan sonra yapılan iyileştirmeler için yeni bir kör küme gerekir.
