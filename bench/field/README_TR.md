# Ahsare gerçek hataları düzeltmeye yardım ediyor mu?

[English](README.md) · [Türkçe](README_TR.md) · [Deney planı](PROTOCOL.md) · [Sonuçlar](results/summary.json)

[SWE-bench Verified](https://huggingface.co/datasets/princeton-nlp/SWE-bench_Verified/tree/c104f840cc67f8b6eec6f759ebc8b2693d585d4a) içindeki geçmiş Python hatalarını kullandık. **Hangi dosyanın değişeceğini iki yönteme de söyledik.** Depoda dosyayı bulma becerisi ölçülmedi. Bu özel deney resmî SWE-bench puanı vermez. Raporlar İngilizce. Model eğitim sırasında bu açık kayıtları görmüş olabilir.

## Satırı bulmak

İlk deneyde dokuz projeden bir satır silinip bir satır eklenen 71 değişiklik seçtik. Her iki yöntem de hata başlığıyla arama yaptı. Çıktı sınırı 4.000 bayttı. Yayımlanmış ön sürüm 44.129 o200k_base token kullanarak ilgili satırı 36 kez gösterdi. Karşılaştırma için kullandığımız BM25 metin araması 63.268 tokenla 40 kez gösterdi. Aynı satırın tekrarlandığı dört görevi dışarıda bıraktığımızda sonuç **67 görevde 33’e karşı 38** oldu. Kısalan çıktıda bazı hedefler kayboldu.

Bu kaybın ardından raporun tamamını standart girdiden okuyan bir arama seçeneği ekledik. Başlıktaki kelimeler, seyrek geçen kod adları, alıntılanan satırlar ve hata izinde geçen konumlar çevredeki satırların sırasını belirliyor. Ahsare raporda adı geçen dosyaları açmıyor. Geliştirme dalında kaynak dosyayı kendiniz belirtiyorsunuz.

```sh
ahsare look --bytes 4000 --issue src/cart.py < issue.txt
```

Varsayılan 4.000 baytlık sınıra başlıklar ve tam satırlar dahil. UTF-8 rapor en çok 64 KiB olabilir. Kaynak için sınırlar 4 MiB ve 200.000 satır. Eşleşme yoksa E_NO_MATCH, eşleşen bir satıra bile yer yoksa E_BUDGET döner.

İkinci deneyin [ölçütlerini önceden kaydettik](https://github.com/ocop0909/ahsare/blob/3c4ec085f53607821c763cc501e17b6e3072fdfe/bench/field/PROTOCOL.md). İlk gruptan farklı, tek dosyada tek değişiklik bloğu bulunan 209 Python görevini taradık. 77 görevde boş olmayan bir satır silinmemişti. Altısında silinen satırların tamamı dosyada tekrarlanıyordu. Kalan 126 görev on projeden geldi. Bunların 67’si Django’ya ait. Ana ölçüt, kenar boşlukları çıkarıldığında kaynakta bir kez geçen ilk silinmiş satırın çıktıda görünmesi. Diğer ölçüt bu koşullara uyan tüm satırları sayıyor.

| 4.000 bayt sınırında arama | İlk hedef / 126 | Tüm hedefler / 372 | Çıktı tokenı |
|---|---:|---:|---:|
| BM25, başlık | 79 | 203 | 112.254 |
| Ahsare, başlık | 63 | 173 | 87.244 |
| BM25, tam rapor | 66 | 184 | 114.502 |
| Ahsare, tam rapor | 82 | 220 | 115.199 |

Tam raporda 56 hedefi ikisi de buldu. 26 hedefi yalnızca Ahsare, on hedefi yalnızca BM25 buldu. Ahsare **%0,6 fazla tokenla 16 ek hedef** gösterdi. Eşleştirilmiş yeniden örneklemede %95 aralık +4 ile +27 arasında. Daha güçlü olan başlıkla BM25 aramasına göre fark +3, aralık −9 ile +15 ve token artışı %2,6. Bu karşılaştırmada üstünlük belirsiz. Aynı projedeki görevler birbirine benziyorsa görevlere göre hesaplanan aralık fazla dar olabilir.

## Hatayı düzeltmek

İlk gruptaki 17 SymPy hatasının tamamını eski sürümlerinde [yeniden ürettik](https://github.com/ocop0909/ahsare/actions/runs/51942250716). Özgün düzeltmelerden sonra 17 hata testi de geçti. Görev başına seçilen üç ek test değişiklik öncesinde ve sonrasında geçti. Modelin her önerisini ağ erişimi kapalı yeni bir ortamda aynı dört testle değerlendirdik. pytest yalnızca seçilen testleri çalıştırdı ve conftest yüklemedi. Başarı, bu dört denetimle sınırlı.

Her iki yöntemde de model raporun tamamını, dosya yolunu, seçilen kod parçalarını ve aynı iki satırlık yanıt biçimini aldı. Deney programı doğru yamayı, hedef satır numarasını veya test yamasını modele vermedi. Başarısız olan modele önceki yanıtı ve kısa bir hata iletisiyle bir hak daha verdik. BM25 kolunda değişikliği doğrudan uyguladık. Diğer kolda Ahsare edit çıktısının önerilen değişiklikle bayt bayt aynı olmasını şart koştuk. [İlk deneyde](https://github.com/ocop0909/ahsare/actions/runs/51942471410) arama için başlık kullanıldı. [İkinci denemede](https://github.com/ocop0909/ahsare/actions/runs/51943176148) aynı görevlerde her iki arama da tam raporu kullandı. Aynı görevler tekrarlandığı için sonuçları ayrı tuttuk.

[Görev sonuçları](CASES.md) her iki denemeyi ve maliyetini gösteriyor. Son deneyde Ahsare'nin tam raporla seçtiği kodu aynen kullandık. [Dilbilgisi kısıtı](https://github.com/ocop0909/ahsare/actions/runs/51943858695) modelin eski satır olarak yalnızca görünen ve dosyada bir kez geçen satırları seçmesine izin verdi. Yeni satırın içeriğini model belirledi.

| Arama | Yöntem | İlk deneme / 17 | Sonuç / 17 | Teste ulaşan öneri | Girdi | Çıktı | Toplam token |
|---|---|---:|---:|---:|---:|---:|---:|
| Başlık | BM25 | 0 | 0 | 0 | 49013 | 1226 | 50239 |
| Başlık | Ahsare | 0 | 0 | 0 | 34864 | 1555 | 36419 |
| Tam rapor | BM25 | 0 | 0 | 0 | 50640 | 1118 | 51758 |
| Tam rapor | Ahsare | 0 | 0 | 0 | 50920 | 1385 | 52305 |
| Tam rapor | Ahsare + GBNF | 0 | 0 | 23 | 51339 | 2357 | 53696 |

Bu tabloda Qwen2.5-Coder-3B-Instruct Q4_K_M modelinin kendi token sayıları kullanıldı. Başarısız yanıtlar ve tekrarlar dahil. Arama tablosundaki o200k_base sayılarıyla toplanamaz. İlk deneyde 68 denemenin 51’inde eski satır tek bir konumla eşleşmedi. Kalan 17 öneri geçersizdi. Dilbilgisi kısıtı 34 denemede eşleşme hatasını 26’dan sıfıra düşürdü. İki yanıt geçersizdi ve dokuzu düzenleme denetiminde elendi. Teste ulaşan 23 denemenin hiçbiri dört denetimi birden geçemedi. Başarı başına token maliyeti hesaplanamıyor. Sonraki deneyde hatanın nedenini anlamaya yetecek test geri bildirimi ve yeni projeler gerekiyor.

## Bilinen düzeltmeyi iletmek

Bu deneyde **doğru çözüm baştan verildi**. Özgün yamayı uygulayıp eski ve istenen içerikleri hazırladık. Sonucu ve geri almayı bayt bayt karşılaştırdık. [İlk çalışma](https://github.com/ocop0909/ahsare/actions/runs/51943604051) bir satırın yerini değiştiren Django kaydında durdu. Bu kaydı koruduk ve üç satırlık bölümün tamamını iki biçimde de kullandık. Diğer 70 yama tek konumda değişiklik yaptı.

| Biçim | Birebir sonuç / 71 | Geri alınan | Yama tokenı |
|---|---:|---:|---:|
| Ek bağlamsız Git yaması | 71 | ölçülmedi | 4.308 |
| [Ahsare, bağlamsız](https://github.com/ocop0909/ahsare/actions/runs/51943920668) | 68 | 68/68 | 2.865 |
| [Ahsare, ayırt eden en kısa önceki bağlam](https://github.com/ocop0909/ahsare/actions/runs/51944826258) | 71 | 71/71 | 2.945 |

İlk tam denemede üç belirsiz dosyada değişiklik yapılmadı. Başarısızlıkları gördükten sonra geliştirdiğimiz yöntem dört dosyaya toplam 80 token ekledi. Bu kümede yeni komutlar ek bağlamsız Git yamalarından **%31,6 daha az token** tuttu. İki biçimde de dosya yolu sayıldı. Git yamaları dizin özetleri olmadan `git apply --unidiff-zero` ile denetlendi. Ölçüm o200k_base ile yapıldı. Dosya okuma, çözümü hazırlama, araç çağrıları ve doğrulama bu sayıya dahil değil. Onaylı yeni sürüm zaten yerel diskteyken kullanılmalı. Dosyayı yeniden modele ürettirmek ek maliyet getirir.

[Doğrudan Ahsare ile tekrar](https://github.com/ocop0909/ahsare/actions/runs/51945238115) üretilen her komutu yardımcı programın çıktısıyla karşılaştırır, uygular ve geri alır. [Ön sürüm kılavuzu](preview/README.md) ile deneyebilirsiniz. Bu denetim bağımsız hata çözme becerisini ölçmez.

## Sayıları yeniden hesaplama

Depo kökünde Python 3.12 ile aşağıdaki komutları çalıştırın. Özet için standart kütüphane yeterli. Program görev kimliklerini, kaynak ve çıktı özetlerini, özgün testleri, tekrarları ve token sayılarını denetler. Başarı sayısı sıfırsa başarılı onarım başına maliyet tanımsızdır. %95 aralıklar için aynı görevler iki yöntemden birlikte 10.000 kez örneklendi. Rastgelelik tohumu 117.

```sh
python3 bench/field/report.py > /tmp/field-summary.json
diff -u bench/field/results/summary.json /tmp/field-summary.json
```

[Görev seçimi](cases.py) veri kümesinin sürümünü ve SHA-256 değerini sabitler. [GitHub aramayı temiz bir ortamda tekrarladı](https://github.com/ocop0909/ahsare/actions/runs/51943451303). [İş akışı](../../.github/workflows/field-retrieval.yml) her çıktıyı yayımlanmış ölçümlerle karşılaştırır. GitHub Actions açık bir depo kopyasında deneyi yinelemek için ölçülen sürümü sırasıyla `field/controls`, `field/retrieval`, `field/repair`, `field/issue-repair`, `field/constraint`, `field/replay`, `field/anchor` ve `field/pack` adlı yeni dallara gönderin. Her model deneyi ağırlıkları indirir ve işlemci üzerinde beş ayrı iş çalıştırır. Sıcaklık sıfırken bile farklı işlemciler farklı yanıtlar üretebilir.

Her model deneyi için field-0 ile field-4 arasındaki beş çıktıyı aynı adlı klasörlere indirin. Bash içinde `python3 bench/field/collect.py field-{0..4}/paired.jsonl` komutunu çalıştırın. Üç deneyin çıktılarını sırasıyla paired.jsonl, full.jsonl ve constrained.jsonl adlarıyla sonuç klasörünün bir kopyasına kaydedin. İlk iki düzenleme deneyinin dosyalarını sırasıyla replay.jsonl ve anchored.jsonl olarak kaydedin. Son deney anchored.jsonl ile aynı sonucu vermeli. Arama ve denetim sonuçlarını da ilgili işlerin dosyalarıyla değiştirin ve klasör yolunu report.py’ye verin. Kayıtlarda sonuç sınıfları ve dosya özetleri bulunur. Üçüncü taraf kaynaklar, hata metinleri ve model yamaları saklanmadığı için çözümün anlamını incelemek yeniden çalıştırma gerektirir.
