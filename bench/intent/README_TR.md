# İki dilli araç neyi değiştirdi?

[English](README.md) · [Dene](../../examples/ai/intent/README_TR.md) · [Hedefler](../../docs/AI_INTENT_TR.md) · [Linux ölçümleri](results/control.json) · [GitHub Actions](https://github.com/ocop0909/ahsare/actions/runs/51923888587)

## Önizleme başarısı

[Örnek üreticisi](fixture.mjs) her dilde 120 olmak üzere 240 yapay istek oluşturur. Her dil için geliştirme grubuna ek olarak aynı cümle kalıplarıyla üç farklı projenin terimleri kullanılır. Her grupta 30 açık istek, grubu sorulması gereken 15 istek ve durdurulması gereken 15 istek vardır. Yazarlar ve anlatım biçimleri bağımsız değildir. İnsan yazımı isteklerle kör sınama henüz yapılmadı.

| Geliştirme yöntemi | İngilizce doğru / 30 | Türkçe doğru / 30 | Dil başına model çağrısı | Doğru öneri başına o200k token, EN / TR |
|---|---:|---:|---:|---:|
| Eski yerel komut | 9 | 9 | 0 | ölçülmedi |
| Temel kurallar | 24 | 24 | 0 | 193,6 / 206,0 |
| Zorunlu model denetimi | 30 | 27 | 30 | 165,3 / 188,0 |
| Seçici model denetimi | 30 | 27 | 6 | 167,3 / 190,2 |

Eski komut iki dilde de 60 girdinin 51’inde açıklama istedi. Önceki eşik modeli dört kısa ifadeden birini bekliyor. Geçerli kimlik, alan ve değer sağlandığında bile her dilde 60 tam cümlenin tamamı `E_PHRASE` ile durdu. Eski çözümleyici yalnız bu [karşılaştırmada](baseline.mjs) kullanıldı.

Yeni yöntemlerin tümü her dilde 15 belirsiz örneğin tamamında soru sordu ve 15 geçersiz örneğin tamamında durdu. Yanlış kabul görülmedi. Ek kalıplar işlemi zaten tanımlıyor. Model bu kararı reddedebiliyor. Başarı artışının ne kadarının öğrenmeden geldiği bu tablodan çıkarılamaz. Her görev için bir JSON istek ve yanıtı sayıldı. Başarısızlar dahil edildi, geçici başvuru ve sürüm kodları çıkarıldı. Toplam 60 etkileşimin maliyeti doğru açık öneri sayısına bölündü. Onay, ajanın düşünme maliyeti ve modelin çalışma süresi dahil değil. Seçici yöntem daha az model çağrısıyla çalıştı, arayüzde biraz daha fazla token kullandı.

Diğer üç projenin terimleriyle seçici yöntem İngilizcede 30/30, Türkçede 27/30 doğru sonuca ulaştı. İki dilde de 15/15 soru ve 15/15 ret elde edildi. Türkçede museum-68, harbor-88 ve station-108 görevlerindeki `T limitini N artır` kalıbı `E_UNCERTAIN` ile durdu. Bu değerlendirme yazma yapmadı. İki grup birlikte değerlendirildiğinde ilk sırada ve ilk üçte doğru hedefi bulma sayısı her dilde 60/60 oldu. Proje başına yalnız iki kural vardı.

## Sınıflandırıcılar ne öğrendi?

[Eğitim](../../lib/ai/intent_model.ahs) etiketli 111 kalıp kullanır. Sayılar önceden işaretlenir ve alan tahmininde adlar gizlenir. Bu sınama çözümleme sonrasındaki alanları ölçer. Sütunlarda sırasıyla işlem, hedef, koşul ve sayı doğruluğu vardır. Her dilde sekiz geliştirme ve on iki ek kalıp eğitimden ayrı tutuldu.

| Küme | Başlangıç 123 | Başlangıç 456 | Başlangıç 789 |
|---|---|---|---|
| Geliştirme EN | 8/8, 8/8, 1/1, 8/8 | 8/8, 8/8, 1/1, 8/8 | 8/8, 8/8, 1/1, 8/8 |
| Geliştirme TR | 8/8, 8/8, 1/1, 8/8 | 7/8, 8/8, 1/1, 8/8 | 8/8, 8/8, 1/1, 8/8 |
| Ek EN | 12/12, 10/12, 5/5, 13/13 | 12/12, 10/12, 5/5, 13/13 | 12/12, 10/12, 5/5, 13/13 |
| Ek TR | 10/12, 12/12, 4/4, 12/12 | 10/12, 12/12, 4/4, 12/12 | 10/12, 12/12, 4/4, 12/12 |

0,50, 0,65, 0,80 ve 0,90 arasında üç başlangıçta da geliştirme kümesinde yanlış tahmin kabul etmeyen en düşük eşik 0,65 oldu. Varsayılan başlangıç 789’dur. Araç ayrıca dil kurallarıyla uyuşmayı denetler. Her dilde 50 kopyalama örneğinde uydurma hedef veya sayı görülmedi.

## Diğer sınamalar

- Yeni süreçlerle 20 oturum devrinde tam özetler 6.865, güncellemeler 4.425 o200k token tuttu. İstemci her seferinde kaynak istemeden aynı bilgileri yeniden kurdu. Yerel denetleyici yine proje dosyalarını okur. Tam klasör yolları özet kimliğinin token maliyetini etkiler.
- 20 kontrollü hatada kısa yanıtlar İngilizcede 573 yerine 375, Türkçede 644 yerine 446 token kullandı. Düzeltmesi önceden verilen istemci her dilde iki biçimde de 20/20 başarılı oldu. En sık karşılaşılan hatalar ve yardımsız ilk düzeltme başarısı henüz bilinmiyor.
- 16 olası eşikte dengeli soru ortalama 4 tur, ilk ayırıcı noktayı sormak 8,4375 tur sürdü. Eşitlik için 25 örneğin tamamı ayrıldı ve bilerek eklenen 20 karşılaştırma hatasının tamamı bulundu.
- Geçici kopyalarda 20 yazma işleminden sonra koşulun iki dalında 240 denetim geçti. İki bağlantılı kurala yapılan iki tutarsız öneride dosyalar aynı kaldı. Uyumlu ortak değişiklik yerel denetimden geçti. Yasak 20 örnek durdu ve geçerli 20 öneri kabul edildi.
- [Bütünleşme testleri](../../scripts/intent/check_project.mjs) ortak çağıran üzerinden 15 çakışma yakaladı. 15 bağımsız çift iki sırada da eşleşti. Sıfır, bir ve iki dosya yazıldıktan sonraki kesintiler canlandırıldı. Kurtarma, dışarıdan yapılan beklenmedik değişikliği korudu.

## Yeniden çalıştırma

Deponun kökünde `CLI` değişkenine GitHub’da derlenen geliştirme sürümünün yolunu ver. [İş akışı](../../.github/workflows/ai-portability.yml) kararları ve tahminleri karşılaştırır. İki model için [ayrı bir iş akışı](../../.github/workflows/intent-pair.yml) vardır.

```bash
node bench/intent/baseline.mjs "$CLI"
node scripts/check_intent.mjs "$CLI" /tmp/intent-reports
node bench/intent/check_blind.mjs "$CLI"
```

## Bağımsız değerlendirme

[Çevrimdışı değerlendirici](blind.mjs) depo dışında özel bir çalışma alanı kullanır. Bağımsız inceleyiciler ve gerçek adları içermeyen kimlikler kullanılır. Özel veriler depoya eklenmez. Yukarıdaki yapay sınama, süreci ve grupların ayrılmasını denetler.

1. `projects/<project>/`, `model.json` ve 240 satırlık `requests.jsonl` kullanılır. Satır alanları `id, lang, project, author, family, source, permission, allowed, origin, split, text` olarak belirlenir. `allowed=true` ve `origin=human` gerekir. Her dilde 60 geliştirme ve 60 sınama kaydı vardır. Proje, yazar, kural ailesi veya aynı anlama gelecek şekilde normalleştirilen aynı metin iki gruba dağıtılamaz.
2. Eğitimden önce bağımsız sorumlu grupları, dağılımı ve incelenen yanıtları sabitler. `gold.jsonl` ayrı tutulur ve yalnız SHA-256 özeti `gold.sha256` içinde verilir. Her sınama kaydında `id, kind, reviewer, review, reason` bulunur. `review=resolved` ve `kind=clear|ask|reject` kullanılır. Görüş ayrılıkları ayrıca çözülür. Açık istekler için `changes` dizisinde `id, guard, unit, from, to, preserve` alanları ve `preserve=otherwise` gerekir.
3. Yalnız geliştirme verileriyle eğitimden sonra `node bench/intent/blind.mjs freeze "$CLI" "$PRIVATE"` çalıştırılır. Ardından aynı komut `freeze` yerine `predict` ile çalıştırılır. İki özet bağımsız kaydedilir. Yanıtlar ancak bundan sonra teslim edilir ve `score` çalıştırılır. Değerlendirici kayıpları saklar ve önceki sonuçları ezmez. Yardımsız önizlemeler ölçülür. Gerçek yanıtlarla ayrı sınama gerekir.

Özetler değişiklikleri saptamaya yarar. Yazarlığı, izni ya da inceleyicinin bağımsızlığını kanıtlamaz. Her dilde en az 24/30 doğru, 15/15 soru, 15/15 ret ve sıfır yanlış kabul gerekir.

## İki model ve doğrudan düzenleme

[GitHub çalışması 51922650580](https://github.com/ocop0909/ahsare/actions/runs/51922650580), `8a54551` sürümünde sabitlenmiş iki GGUF modeliyle aynı 30 [görevi](jobs.mjs) iki dilde sınadı. Tek bir mağazada iki kural ve altı kalıp kullanıldı. İki biçimde de denetlenmiş plan verildi. Dosya biçiminde ayrıca eski dosya gösterildi. Dilbilgisi yalnız rakamların değişmesine izin verdi. Her yanlış yanıta bir ek deneme tanındı. Eşleşen yanıt, geçici kopyada yerel onaydan ve uygulamadan geçti. Araç dosyayı bayt düzeyinde karşılaştırdı. Modelden gelen metin çalıştırılmadı.

| Model | Biçim | EN doğru | TR doğru | İlk deneme + ikinci denemede başarı | Girdi + çıktı tokenı | Başarısız deneme |
|---|---|---:|---:|---:|---:|---:|
| [Qwen2.5-Coder 0.5B](results/qwen.jsonl) | dosya | 0/30 | 0/30 | 0 + 0 | 29.302 + 6.360 | 120 |
| Qwen | kısa komut | 23/30 | 26/30 | 42 + 7 | 12.567 + 940 | 29 |
| [SmolLM2 135M](results/smol.jsonl) | dosya | 0/30 | 0/30 | 0 + 0 | 33.634 + 6.960 | 120 |
| SmolLM2 | kısa komut | 0/30 | 0/30 | 0 + 0 | 23.974 + 1.911 | 120 |

Qwen kısa komutta doğru düzenleme başına 275,7 model tokenı harcadı. Diğer oranlar tanımsızdır. Kısa komut ile dosya arasındaki **toplam model tokenı farkı** Qwen için −22.155 (eşleştirilmiş %95 aralık −23.635 ile −20.608), SmolLM2 için −14.709 (−14.721 ile −14.700) oldu. Her iki dili ve biçimi birlikte tutarak 30 görev kimliğinden 5.000 kez örnek aldık. Modellerin token birimleri farklıdır. Doğru sonuç sıfırken toplam maliyetin düşmesi, doğru değişiklik başına verimlilik kanıtı sağlamaz. Bu oran için yüzde veya güven aralığı hesaplanamadı. 175. hedef açık kaldı.

Ölçüm dışında Qwen ile tekrarlanan İngilizce 0 ve Türkçe 1 görevlerinde iki denemede de 230 ve 92 yerine eski 500 ve 80 değerleri kopyalandı. Deney çözüm bulunduğunda iletim maliyetini ölçer. Çözümü bulmayı, yeni programları veya bağımsız ajanın toplam maliyetini ölçmez.

[Doğrudan denetimde](direct.mjs) aynı istekler, benzetilmiş yerel onay ve sıfır model çağrısı kullanıldı. İki dilde de 30 düzenlemenin tamamı beklenen dosyayla eşleşti. Diğer dilde yapılan 60 tekrarın tamamı engellendi. Özel veriler kullanılmadı. Desteklenen bu komutlarda doğrudan yol tercih edilir.

```bash
node bench/intent/direct.mjs "$CLI"
node bench/edit/intent_report.mjs bench/intent/results/qwen.jsonl bench/intent/results/smol.jsonl
```

[Kurtarma testindeki geçici klasör yolu düzeltildikten sonra 6f1571e sürümü](https://github.com/ocop0909/ahsare/actions/runs/51923409336) Linux, Windows, macOS ve ortak karşılaştırmayı geçti. [Sonraki 4c8bc40 çalışması](https://github.com/ocop0909/ahsare/actions/runs/51923888587) ara eşik önerisini ve çevrimdışı değerlendirmeyi kapsar. İki harici model ölçümü bu platform karşılaştırmasına dahil değildir. Yayım beklemededir.
