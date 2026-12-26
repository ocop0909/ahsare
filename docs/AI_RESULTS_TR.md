# Ahsare ile model eğitimi ve 60 hedefin deney kayıtları

[Hedef listesi](AI_ROADMAP_TR.md) · [Kaynak kodu ve kullanım](../examples/ai/README.md)

Model, veri işleme, türev, eğitim ve tahmin kodları Ahsare dilinde. Ölçüm düzenekleri Bash, Python ve JavaScript de kullanıyor. Hazır yorumlayıcının kendisi Rust ile yazılmıştır. Bu çalışmada derlemeler GitHub Actions üzerinde yapıldı. Sonuçlar küçük, denetlenebilir deneyler içindir. Üretim ortamı, büyük dil modeli eğitimi veya genel Türkçe başarısı için bir sertifika değildir.

[Sonraki ölçek deneylerinde](AI_SCALE_TR.md) eğitim kaydı, GPU ile matris çarpımı ve farklı konulara aktarım ayrıca sınandı. Aşağıdaki ilk 60 deney kendi sürümleri ve verileriyle kayıtlıdır.

## Yeniden çalıştırma

Depo kökünden başlayın. `CLI` değişkenini geliştirme dalına ait hazır Ahsare yürütücüsünün mutlak yoluna ayarlayın.

```sh
FULL_AI=1 bash scripts/check_ai_examples.sh "$CLI"
bash scripts/check_ai_stream.sh "$CLI"
bash scripts/check_ai_delivery.sh "$CLI"
python3 -B bench/edit/local_replay.py "$CLI"
python3 -B bench/edit/ai_config_trial.py "$CLI"
```

İkinci ve üçüncü komut Linux üzerinde sırasıyla GNU time ve strace kullanır. Son iki komut sınama sürücüsüdür. Eğitim için gerekmez. Aşağıdaki tablolar ilk komutun çalıştırdığı dosyaları ve bağımsız sınamaları gösterir.

## 01–12 · Matrisler ve otomatik türev

| Hedef | Girdi ve gözlem |
|---|---|
| 01–03 | [Matris sınaması](../examples/ai/tensors_test.ahs) aynı uzunluklu yanlış eksenleri çarpmadan reddetti. 100 dikdörtgen ürün doğrudan döngülerle 10⁻⁷ içinde eşleşti. Yanlış iç boyut ve bias genişliği reddedildi. |
| 04 | [Satır görünümü](../examples/ai/execution.ahs) havuz kimliği, iki sınır ve erişim kipini taşıyor. İlk 6 satırı kullanan görünümde havuzun sayısal verisi 480 baytta kaldı. Çakışan yazma isteği reddedildi. Bu sayaç yorumlayıcının yardımcı nesnelerini izlemez. |
| 05 | Aynı iki matris çarpımında yazılımla tek duyarlığa yuvarlanan yol ile çift duyarlık arasında en çok 9,22 × 10⁻⁸ fark ölçüldü. 10³⁰ ile 10²⁰ çarpımı `E_F32_OVERFLOW` ile durdu. Donanımda F32 hız ölçümü yapılmadı. |
| 06 | [Kapasite sınaması](../examples/ai/execution_test.ahs) 12 × 5 girdiyi üç çıkışa bağlarken ağırlıklar için 144, kaydedilen aktivasyonlar için 864, Adam momentleri için 288 bayt hesapladı. Oluşan sayısal dizilerin boyutları eşleşti. |
| 07–09 | [Ters yönde türev](../lib/ai/autodiff.ahs) işlem listesinden hesaplanır. Üstel, logaritma, tanh, toplama, çarpma, matris, bias ve toplam için merkezî fark eşiği 10⁻⁶. Ortak parametrenin gradyanı −5 ile 5 arasında 11 noktada 4x çıktı. |
| 10–11 | Dondurulan ağırlık 100 adımda değişmedi. 64 tanh adımını sekizerli yeniden hesaplayınca aynı gradyanla saklanan ileri değerlerin tepesi 64'ten 15'e indi. Girdi, taşınan gradyan ve yorumlayıcı belleği bu sayaca dahil değil. |
| 12 | Önceki XOR ağının 22 elle yazılmış türevi ile otomatik hesap arasında en büyük fark 1,11 × 10⁻¹⁶ oldu. 0,1 eklenen hatalı parametre sıfırdan başlayan [0, 1, 2] konumunda bulundu. |

## 13–24 · Eğitim ve veri

| Hedef | Girdi ve gözlem |
|---|---|
| 13–16 | [İyileştirici sınaması](../examples/ai/optim_test.ahs) beş örneği 2 + 2 + 1 böldü ve ağırlıklı ortalamayı doğruladı. AdamW'nin ilk üç ağırlığı 0,89, 0,7811 ve 0,673289 çıktı. Momentler ayrı denetlendi. [3, 4] vektörü [0,6, 0,8] oldu. Isınma ve kosinüs takvimi 0, 3, 6, 9. adımlarda sınandı. |
| 17–18 | Doğrusal regresyonda ağırlık, iki moment, tohum, sıra ve imleç JSON üzerinden geri yüklendi. 40 + 60 ve 100 adım sonunda kayıtlar birebir aynıydı. Ayrı doğrulama kayıpları üç tur kötüleşince en iyi duruma dönüldü. Test dosyası kullanılmadı. |
| 19–21 | [Kodlayıcı sınaması](../examples/ai/codec_test.ahs) 1.000 Unicode metni aynen geri açtı. 14 BPE birleşimi iki çalıştırmada aynı sıradaydı. Örnek 38 bayttan 22 kimliğe indi. Satır sonu, boşluk ve tek karakter farklarını içeren dört yakın kopya bulundu. Üç ayrı örnekte yanlış eşleşme olmadı. Bu yöntem genel anlam benzerliğini ölçmez. |
| 22 | [Akış sınaması](../scripts/check_ai_stream.sh) 16.384 sıralı ASCII satırında 1.073.741.824 bayt okudu. Linux'ta tüm sürecin gözlenen tepe belleği 15.744 KiB oldu. Bu sınama standart girdiyi kullanır. Küçük dil modeli eğitim dosyasını bütün olarak okur. |
| 23–24 | Tohum 91 ile 10.003 kimlik iki kez aynı permütasyonda geldi. Eksik veya yinelenen kimlik bulunmadı. Sonuna iki farklı dolgu eklenen dizilerde dil modeli kaybı aynı kaldı. 22 parametre matrisinin gradyanları 10⁻⁶ içinde eşleşti. |

## 25–30 · İki bloklu dil modeli

[Model](../lib/ai/transformer.ahs) her blokta iki dikkat başı, döner konum kodlaması, RMSNorm, artık bağlantı ve tanh kullanıyor. [Sınama](../examples/ai/lm_test.ahs) yinelenen gömme satırına iki katkı ve kullanılmayan satıra sıfır katkı geldiğini denetler. Gelecek değişince geçmiş puanları sabit kaldı. Dört başın her biri yalnızca izin verilen ön eki kullanan bağımsız satır hesabıyla karşılaştırıldı. Konum döndürme normu korudu. Sıfır ve 10¹⁸⁰ büyüklüğündeki girdilerde normalleştirme sonlu kaldı. Tek sayılı baş genişliği reddedildi.

Genişliği 4 olan sınama ağında her parametre matrisinden bir noktada toplam 22 sayısal türev denetlendi. En büyük hata 1,83 × 10⁻¹¹ altında kaldı. Eğitim örneğinde genişlik 8, sözlük 21, parametre sayısı 1.360. Her yeni satır ayrı bir belge. Veri depoda bu örnek için oluşturulan sekiz eğitim ve dört sınama cümlesinden oluşuyor. Bunlar aynı dar kalıpların farklı birleşimleri.

Model kendi karakter sözlüğünü eğitimden öğreniyor. 20. hedefteki BPE ayrı bir deney. Kayıp, satır başlangıcından itibaren gerçek karakterlerin doğal logaritma ile negatif log olasılıkları toplamının UTF-8 bayt sayısına bölümü. Satır sonu ve bitiş belirteci puana katılmıyor. Tekli karakter sıklığı karşılaştırması aynı eğitim metniyle hesaplandı.

| Tohum | 6 turda kayıp | 6 turda çıktı | 24 turda kayıp | 24 turda çıktı |
|---:|---:|---|---:|---|
| 123 | 1,978089 | ışıl e ge e gi | 0,915470 | ışıl eve geldi |
| 456 | 1,692539 | ışıl gi | 0,479300 | ışıl eve geldi |
| 789 | 1,626382 | ışıl gi | 0,356642 | ışıl eve gitti |
| Ortalama | 1,765670 | | 0,583804 | |

Tekli sıklık kaybı 2,545385. İstem her durumda `ışıl ` idi. Altı turun sonuçları görüldükten sonra 24 tur da denendi. Aynı dört cümle iki kez değerlendirildi. Bağımsız bir son sınav için yeni belgeler gerekir.

## 31–42 · Üretim ve farklı girdiler

| Hedef | Girdi ve gözlem |
|---|---|
| 31–32 | [Örnekleme](../examples/ai/sampling_test.ahs) sıcaklık sıfırken en yüksek puanı verdi. İlk k ve birikimli olasılık kesimleri için 10.000'er seçimde izin dışına çıkılmadı. 128 adımda önbellekli puanlar tam hesapla aynı çıktı. Anahtar ve değerlerin sayısal yükü 16.384 bayt. |
| 33 | Rastgele başlangıçlı küçük ağ 36 belirteç önerdi. Geniş ağ 3 öneriyi kabul etti. 13 doğrulama çağrısında 16 adımlık açgözlü üretim aynen korundu. Örnek Linux süresi 0,056 saniye. Hızlanma sonucu çıkarılamaz. |
| 34–35 | İki eylem ve üç tamsayıyla sınırlı şemada 1.000 JSON önerisi ayrıştırıldı. Boş seçim kümesi hata verdi. İşlem, puan tamponu ve çıktı bütçeleri ayrı sınandı. Bu bütçeler yalnızca öneri oluşturucuyu kapsar. Hiçbir araç çalıştırılmaz. |
| 36 | Beş doğrulama gözleminden 0,7 eşiği seçildi. Ayrı beş gözlemde iki çekimser karar ve bir hata vardı. Güven ortalaması ve doğruluk çiftleri (0,51, 0), (0,715, 1), (0,90, 0,5). Bunlar sabit örnek puanlarıdır. |
| 37–38 | [Sentetik deneyler](../examples/ai/signals_test.ahs) 32 × 32 görüntüleri geometrik özelliklere indirger. Farklı konum ve yarıçaplarda 300/300 doğru. Ses örnekleri güç ve ortalama genlikle sınıflandı. Sinüs, kare ve testere dalgalarının karışıklık matrisi köşegeninde 12, 12, 12 ve diğer hücrelerde sıfır bulundu. |
| 39–40 | 500 adımlı sensör akışında beş sıçrama aynı adımda bulundu. Kaçırma ve yanlış alarm yoktu. Üç şekil ve üç yatay konumun sabit Türkçe açıklamalarıyla on seçenekli eşleştirmede 30/30 doğru, rastgele seçim beklentisi 3. Metin tarafı elle tanımlıdır. |
| 41–42 | Birinci dereceden LoRA eklentisi eğitilirken ana matris değişmedi. Birleşik ve ayrı sonuç farkı sıfırdı. 20 girdide dört uzmanın çağrı sayıları 11, 11, 9, 9. Her girdide yalnızca iki farklı ağ yürütüldü. |

## 43–48 · Kural ve model kararları

[Karar kodu](../examples/ai/decisions.ahs) ile [150 istek sınaması](../bench/edit/local_replay.py) birlikte çalışır. Yerel aracın gerçek önizlemeleri bağlı sinir ağı bulunan Ahsare yönlendiricisine verildi. 120 hazır işlem ve 30 soru değişmeden döndü. İleri hesap sayısı sıfırdı. Pozitif kontrol sınıflandırma isteğinde bir kez çalıştı. Yerel dil köprüsü kendi Python standart kitaplığı bağımlılığını koruyor.

500 ve 300 üst sınırlarını ayıran ilk tamsayı 301 bulundu. Bekleyen örnek onaydan önce eğitim dizisine alınmadı. Kural sonucu, sürümlü model kararı ve kullanıcı yanıtı yeniden oynatıldı. Korunan ilk örneği değiştiren ağ reddedildi. Geçersiz eylem, hedef, tip ve değer içeren 100 öneri reddedildi. Linux süreç izinde [karar testi](../examples/ai/decisions_test.ahs) dosya yazmadı ve dış bağlantı açmadı. Bunlar örnek düzeyinde denetimlerdir. İşletim sisteminin yetki modelini değiştirmezler.

## 49–54 · Yürütme ve taşınabilirlik

- **49 ve 52** için [referans döngüleri](../lib/ai/tensor.ahs) ile yerleşik matris çarpımı karşılaştırıldı. Bu model örneğinde hızlandırma adayı olan matris çarpımının ileri hesabı ve her iki girdi türevi doğrudan Ahsare döngüleriyle de sınandı. [Birleştirilmiş katman](../examples/ai/execution.ahs) 864 yerine 288 baytlık aktivasyon tuttu. Çıktı ve geri yöndeki en büyük sapmalar yaklaşık 2,22 × 10⁻¹⁶.
- **50** için [WebGPU sınaması](../scripts/check_gpu_device.sh) aynı iki üç değerli ağırlık matrisini ve girdiyi CPU ve seçilen WebGPU aygıtında karşılaştırdı. `--require-gpu` sadece sürücünün `IntegratedGpu` veya `DiscreteGpu` olarak bildirdiği aygıtı kabul ediyor. Bu sınıflandırma fiziksel makineye doğrudan erişildiğini kanıtlamaz. [macOS 15 işinde](https://github.com/ocop0909/ahsare/actions/runs/51884092234/job/160410107054) Metal üzerinden `Apple Paravirtual device` seçildi. Sürücü türü `IntegratedGpu`. B=2, D=64, H=96 ile 128 çıktıda en büyük mutlak fark 0,000008, ortalama mutlak fark 0,000002 oldu. NaN ve sonsuz değer yoktu. [Windows işinde](https://github.com/ocop0909/ahsare/actions/runs/51884092234/job/160410106781) DirectX 12 yazılım sürücüsü `Cpu` olarak raporlandı. Standart kipte en büyük fark 0,000006 oldu. Donanım zorunlu kılındığında çalışma reddedildi. [Linux işinde](https://github.com/ocop0909/ahsare/actions/runs/51884092234/job/160410107049) aygıt bulunmadı ve zorunlu kip hata verdi. Bu karşılaştırma Ahsare'nin iki izdüşümlü FFN çekirdeği içindir. Bu ilk deneyde `device_mm` ve Transformer eğitimi CPU üzerinde çalıştı.
- **51** için 789 tohumlu kayıttaki ağırlıklar satır başına bir ölçekle üç değere indirildi. 10.880 baytlık sayısal yük, 346 bayt katsayı ve 1.512 bayt ölçek gerektirdi. Yalnızca ağırlık dizilerinin JSON gösterimi 27.700 bayttan 5.950 bayta indi. Kayıp 0,356642'den 1,378970'e yükseldi. Değerlendirmede katsayılar önce açıldı. Bir Linux çalıştırmasında tam ve açılmış diziler sırasıyla 13,8 ve 14,1 ms sürdü. Bu deney doğrudan paketli hesap yapmaz.
- **53 ve 54** için [platform sınaması](../scripts/ai_portability.mjs) küçük sözcük ağını her işletim sisteminde baştan eğitir. Aynı kayıtla üretilen 100 sınıfı, ayrıca en büyük ağırlık sapmasını karşılaştırır. Ubuntu işinde ağ erişimi beklemeyen WebAssembly yorumlayıcısına aynı ağırlıklar gönderilir. [İşletim sistemleri karşılaştırması](https://github.com/ocop0909/ahsare/actions/runs/51884092234/job/160415834998) ve [tarayıcı deneyi](https://github.com/ocop0909/ahsare/actions/runs/51884092234/job/160410107049) bu sınamanın kayıtlarıdır.
  Linux, macOS ve Windows üzerinde küçük sözcük ağının 100 sınıfından 100'ü eşleşti. En yüksek ağırlık farkı sıfırdı. WebAssembly yorumlayıcısında hem Node hem ağ erişimi içerik politikasıyla engellenen Chrome aynı 100 sonucu üretti. Bu koşuda Transformer ağırlıkları karşılaştırılmadı.

## 55–58 · Veri, model dosyası ve maliyet

- [Veri kaydı](../examples/ai/lm_train.txt.meta.json) kaynak, sürüm, izin, bölme ve normalleştirilmiş satırların sağlama değerini içerir. Eğitimde boş kayıt veya uyuşmayan veri kabul edilmez. Kayıt sahibinin izin beyanının doğru olması gerekir. Sağlama değeri kazara karışmayı bulmaya yarar.
- [Yükleyici](../lib/ai/model_io.ahs) kesik kaydı, sayı yerine metni, yinelenen sözcüğü ve aşırı uzun kaydı `E_TRUNCATED`, `E_NUMBER`, `E_DUPLICATE` ve `E_SIZE` hatalarıyla reddetti. [Sınırlı dosya okuma](../scripts/lm_generate.sh) en fazla 262.145 bayt okur, 262.144 baytın üstünü yorumlayıcıya göndermeden durur. Doğrudan Ahsare örneği dosyayı okuduktan sonra büyüklük denetimi yapar. Güvenilir, küçük dosyalar kullanın.
- [Beş tohumlu kontrol](../examples/ai/controls.ahs) 123, 456, 789, 831 ve 991 ile aynı sözcük ağını iki kez eğitti. Üç ayrı örnekte gerçek etiketlerle ortalama doğruluk 1,00 ve standart sapma 0 oldu. Karıştırılmış etiketlerde sonuçlar 0, 0, 1/3, 1/3, 1/3, ortalama 0,20 ve standart sapma 0,1633. Çoğunluk sınıfı 1/3 bildi.
- [Maliyet sınaması](../examples/ai/benchmark.ahs) 14 karakterlik girdide tahmin başına 25.312 matris çarpma ve toplama çifti hesapladı. Üstel ve diğer skaler işlemler buna dahil değil. 50 tekrarlı örnek Linux koşusunda p50 1,88 ms, p95 4,28 ms, kayıt yükleme 1,08 ms, ısınma 2,71 ms, gradyan ve ilk AdamW adımı 6,35 ms. GNU time ile ayrıca ölçülen tam sınama sürecinin tepe belleği 25.984 KiB. Süreler makine yüküne bağlıdır.

## 59 · Geliştirme sırasında token tüketimi

[Deney programı](../bench/edit/ai_config_trial.py) aynı 30 sayısal ayar talebini iki bağlamla denedi. İkisi de dört seçenek, aynı soru, aynı sınırlı çıktı dilbilgisi ve en fazla bir düzeltme hakkı aldı. Tam bağlamda on ayar, kısa bağlamda düzenlenen alanın adı ve değeri vardı. İlgili alanı deney programı zaten biliyor. Arama ve araç maliyeti ölçülmedi.

| Bağlam | Girdi | Çıktı | Toplam | Hatalı denemelerdeki token | İlk seferde doğru | Düzeltme | Son doğru |
|---|---:|---:|---:|---:|---:|---:|---:|
| On ayar | 6.798 | 146 | 6.944 | 6.482 | 4/30 | 26 | 4/30 |
| Tek ayar | 3.198 | 140 | 3.338 | 2.934 | 7/30 | 23 | 7/30 |

Kısa bağlamda toplam %51,9 düştü. İki koşulda da düzeltme turları ek başarı getirmedi. Sonuçlar bu küçük modelin sayısal ayar görevlerinde yetersiz kaldığını gösteriyor. Genel ajan maliyetinde tasarruf sonucu çıkarılamaz. [Ahsare hesaplayıcısı](../examples/ai/adjust.ahs) başlangıç değeri ve desteklenen işlem ayrı verildiğinde 30/30 doğru sonuç üretti. Bu koşul serbest metni anlamayı gerektirmiyor. Bir modelin mimari olarak her yeni ayarı desteklediğini de garanti etmiyor.

Tekrar için hazır llama.cpp b6500, yerel Qwen2.5-Coder-0.5B-Instruct Q4_K_M, model deposu sürümü `ebb2015119c907b064c512bf053e945850b5875f`, CPU, 2 iş parçacığı, 2.048 bağlam, tek sıra, sıcaklık 0, tohum 117. Bu haricî model sadece geliştirme maliyeti deneyine katıldı.

```sh
llama-server --host 127.0.0.1 --port 19537 -m "$GGUF" -c 2048 -np 1 -t 2 -tb 2 -ngl 0
# İkinci terminalde, yeni bir sonuç dosyasıyla çalıştırın.
python3 -B bench/edit/ai_config_trial.py 19537 "$(mktemp -d)/paired.jsonl"
```

## 60 · Bağımsız çalıştırma

[Linux teslim sınaması](../scripts/check_ai_delivery.sh) geçici dizine yalnızca gereken Ahsare kaynaklarını, iki küçük veri dosyasını ve veri kaydını kopyalar. Hazır yürütücüyü boş ortamda, geçersiz PATH ve kapalı Python uyumluluğuyla çalıştırır. Aşağıdaki dört süreçte `strace -f -e trace=%network,execve` her seferinde yalnızca yorumlayıcının kendi başlangıcını kaydetti.

| Adım | Program başlatma | Ek program | Ağ çağrısı | Sonuç |
|---|---:|---:|---:|---|
| Sözlük, eğitim, kayıt | 1 | 0 | 0 | 789 tohumu, 24 tur |
| Yeniden eğitim ve karşılaştırma | 1 | 0 | 0 | 3 tohum, 6 tur |
| Kayıttan puanlama | 1 | 0 | 0 | 0,356642 |
| Kayıttan üretim | 1 | 0 | 0 | ışıl eve gitti |

Bu ölçümün kapsamı modelin çalıştığı süreçlerdir. Dış sınama betiği geçici dosyaları ve ölçüm araçlarını yönetir.
