# Ahsare ile eğitim, ölçek ve farklı konulara aktarım

Bu sayfa ilk ölçek ölçümünü kaydeder. [Yeni deneyde](AI_ADAPT_TR.md) eğitim genişliği sınırı 384'ten 792'ye çıkarıldı.

**Özet.** İki bloklu karakter modeli 2.383.104 parametreyle eğitildi. Aynı 48 cümlede bir tur sonunda üç model de önceki karaktere göre tahmin yapan basit yöntemin gerisinde kaldı. 69.504 parametreli model 12 turdan sonra tanıdık cümle kalıplarında öne geçti. Farklı konularda üç başlangıcın hepsinde kaybetti.

## Bir modeli eğitip kayıttan sürdürmek

Depo kökünden başlayın. Geliştirme dalının GitHub Actions üzerinde derlenmiş yürütücüsünün mutlak yolunu `CLI` değişkenine verin. [Yerel paket](../lib/ai/README.md) tüm model işlemlerini Ahsare ile yapar. [Örnek komut](../examples/ai/session.ahs) bu paketin dosya giriş ve çıkışını yönetir.

```sh
cd examples/ai
export AHSARE_PYTHON=0
work=$(mktemp -d)
model() {
    "$CLI" run --interp --no-return-value session.ahs "$@"
}
model plan lm_train.txt 256 16 789
model start lm_train.txt 256 16 789 8 >"$work/step8"
model resume lm_train.txt 8 <"$work/step8" >"$work/step16"
model export <"$work/step16" >"$work/weights"
model score lm_train.txt lm_test.txt <"$work/weights"
model generate 'ışıl ' 20 <"$work/weights"
```

`start` sırasıyla eğitim verisini, genişliği, toplam adım sayısını, tohumu ve bu çalıştırmada yapılacak adım sayısını alır. Her adımda bir cümle işlenir. Bir sonraki turda sıra tekrar karıştırılır. Plan 1–100.000 adımı, 4'ün katı genişlikleri (4–384), 1–1.000.000 aralığında tohumları ve sınır belirteciyle birlikte 2–128 simgeyi kabul eder. Girdi sınırları ve kaynak bildirimi [örneklerde](../examples/ai/README.md) açıklanmıştır.

- [Eğitim kaydı](../lib/ai/session.ahs) 68 JSON satırında başlığı, 22 ağırlık matrisini, AdamW için 44 moment matrisini ve kapanışı saklar. Çıkarım kaydı 24 satırdır. İki kayıt da puanlama ve üretim için geçerlidir. Sadece tam kayıt eğitime devam edebilir.
- Önceki dosyayı girdi olarak açarken çıktıyı **ayrı bir dosyaya** yönlendirin. Başlangıçta kararlaştırılan toplam adım, öğrenme hızı takvimini belirler. Bu sınırı aşan devam isteği reddedilir. Yanlış veri özeti, matris sırası, boyutlar, eksik veya fazladan kayıtlar da denetlenir.
- Güvenilir dosyalar kullanın. Özet yanlış veri seçimini fark etmeye yarar. Satır boyutu okunduktan sonra denetlenir. Çıktı tamponlanabilir. `plan` yalnızca ham f64 dizi boyutlarını hesaplar. Genişlik 256 için 8.474.624 baytlık ağırlıkların JSON çıktısı 22.196.993 bayt, tam kayıt 69.615.281 bayt tuttu.

## Aynı veriyle genişlik karşılaştırması

[Veri](../examples/ai/corpus/) özgün, sentetik Türkçe cümlelerden oluşur. Eğitimde 48, doğrulamada 12, ilk testte 12 cümle var. [Veri denetimi](../examples/ai/data_check.ahs) sözlüğü eğitimden çıkarır, sözlük dışı karakterleri ve aynı ya da tek düzenleme uzaklığındaki satırları reddeder. Bir turda sınır belirteçleri dahil 1.253 hedef işlenir.

Ölçüt, gerçek karakterlere verilen olasılıkların negatif doğal logaritmaları toplamının UTF-8 bayt sayısına bölümüdür. Küçük değer iyidir. Sonlandırma belirteci puana katılmaz. Tekli sıklık yöntemi eğitimdeki karakter oranlarını kullanır. İkili yöntemde her olası sonraki karaktere 0,5 sayım eklenir. Bu iki yöntem yalnızca karakterlere olasılık verir. Transformer sonlandırmaya da olasılık ayırır.

| Yöntem | Parametre | Adım | Doğrulama | Test |
|---|---:|---:|---:|---:|
| Tekli sıklık | | | 2,7729 | 2,7322 |
| İkili sıklık | | | 2,1118 | 2,1300 |
| Genişlik 8 | 1.520 | 48 | 2,6820 | 2,6563 |
| Genişlik 64 | 69.504 | 48 | 2,4708 | 2,4808 |
| Genişlik 384 | 2.383.104 | 48 | 2,5109 | 2,4648 |
| Genişlik 64, ek deney | 69.504 | 576 | 1,5605 | 1,6460 |

Tohum 789. Sözlük boyutu v = 31, genişlik w ve parametre sayısı 16w² + 2vw. En yüksek öğrenme hızı 0,2/w. Plan üç adımdan uzunsa ilk üç adımda hız artar, ardından kosinüs takvimi uygulanır. Genişlik karşılaştırmasında hesap yükü ve öğrenme hızı değişir. 576 adımlık çalıştırma ilk test görüldükten sonra seçildi. Bu satır keşif amaçlıdır. Üretim hâlâ bozuk. Örneğin `deniz ` ile başlayan metin genişlik 384'te `deniz ka ka ka ka ka k k ya ya y`, 576 adımlık çalıştırmada `deniz sule ktür kaçtı` oldu.

## Tanıdık kalıp ile yeni konu arasındaki fark

İlk testte bazı cümleler eğitimdeki kişi adlarını ve eylemleri farklı biçimde birleştiriyor. Sonraki [24 cümle](../examples/ai/corpus/transfer.txt) tren, yangın, telefon ve spor gibi farklı konulara geçiyor. Üç tohumda genişlik 64, eğitim 576 adım ve aynı eğitim verisi sabit tutuldu.

| Tohum | İlk test, model | İlk test, karışım | Yeni konu, model | Yeni konu, karışım | Modelin ikili yöntemi geçtiği yeni cümle |
|---:|---:|---:|---:|---:|---:|
| 123 | 1,5444 | 1,5699 | 2,9467 | 2,4072 | 0/24 |
| 456 | 1,8223 | 1,8467 | 2,8214 | 2,4048 | 1/24 |
| 789 | 1,6460 | 1,6715 | 2,8832 | 2,4028 | 1/24 |

İkili yöntemin kaybı ilk testte 2,1300, yeni konularda 2,3870. Model ilk testte 36 karşılaştırmanın tamamında, yeni konularda 72 karşılaştırmanın sadece ikisinde bu yöntemi geçti. Aynı 24 cümle üç kez kullanıldı. Karışım her iki kümede de daha güçlü olan yöntemin biraz gerisinde kaldı. Yeni konularda tek başına model kullanmanın kaybını sınırladı.

[Karışım](../lib/ai/baselines.ahs) bu başarısızlık görüldükten sonra eklendi. Her cümle başında iki tahminci eşit ağırlık alır. Sonraki karakteri tahmin ederken ağırlıklar yalnızca geçmiş karakterlerdeki birikimli kayıpların negatiflerine softmax uygulanarak hesaplanır. Gerçek karakter daha sonra puanlanır. [Denetim](../examples/ai/transfer.ahs) çevrimiçi hesabı her cümlede iki olasılığın aritmetik ortalamasından gelen toplam kayıpla karşılaştırır. Bu koşullarda karışımın cümle başına ek kaybı daha iyi tahminciye göre en fazla ln(2) nat olur. İki yöntemi birlikte çalıştırmanın işlem süresi ayrıca ölçülmedi.

## GPU ile matris çarpımları ve kesintiden dönüş

`--gpu-matmul` bayrağını `--interp` yanına ekleyin. [Yorumlayıcı](../crates/ahsare-lang/src/dense.rs) normalde f64 kullanır. Bayrakla matris çarpımı [WGSL çekirdeğine](../crates/ahsare-gpu/src/runner/dense.wgsl) f32 olarak gider. Her çarpımın sonucu geri okunur. Model tanımı, türev kuralları, normalleştirme ve AdamW Ahsare kaynaklarında kalır. Ara değerler GPU belleğinde kalıcı tutulmuyor.

[macOS 15 çalışmasında](https://github.com/ocop0909/ahsare/actions/runs/51895495656/job/160446576668) sürücü `Apple Paravirtual device IntegratedGpu Metal` bildirdi. Bu sanallaştırılmış ortam fiziksel aygıta doğrudan erişildiğini göstermez. Sürücünün tümleşik veya ayrık GPU bildirmediği makinelerde açık GPU isteği reddedilir. Tanı çıktısı aygıtı ve başarılı çarpım sayısını stderr'e yazar. `AHSARE_GPU_TRACE=1` boyutları da gösterir.

[Beş konumluk sınamada](../examples/ai/scale_probe.ahs) 21 simge kullanıldı. Her matrisin iki köşesinden toplam 44 gradyan örneği alındı. Üç modelde en büyük mutlak gradyan örneği farkı 2,85 × 10⁻⁷ altında, güncelleme sonrası en büyük kayıp farkı 7,46 × 10⁻⁷ altındaydı. Bütün gradyan değerleri ayrıca karşılaştırılmadı.

| Parametre | CPU süre (ms) | GPU süre (ms) | GPU güncelleme öncesi → sonrası kayıp |
|---:|---:|---:|---:|
| 1.360 | 62 | 1.592 | 3,0685 → 3,0649 |
| 1.059.328 | 363 | 1.412 | 3,2962 → 2,2571 |
| 2.375.424 | 617 | 1.751 | 3,3235 → 1,6934 |

Süreler tek çalıştırmada süreç açılışı ve aygıt hazırlığı dahil duvar saatidir. GPU bu işlerde daha yavaştı. İlk denemede 121 beklenen çarpım sayısı bir kez 122 çıktı. Tekrarda her üçünde de 121 görüldü. Fazladan çağrının nedeni henüz kesinleşmedi. [Güncel sınama](../scripts/check_dense.mjs) ileri geçiş ve iki girdi türevi için gerekli her matris boyutunun yeterli sayıda çalıştığını da denetler.

Ayrı bir deneyde sekiz cümleli `lm_train.txt` ile 1.059.328 parametre, 16 adım ve 264 hedef kullanıldı. 8 + 8 adımın tam kaydı kesintisiz 16 adımla hem CPU hem Metal denemesinde kendi ortamı içinde bayt bayt aynıydı. Dört eski test cümlesinde 16. adım kaybı CPU için 1,49823253, Metal için 1,49823261 oldu. Bu kayıtların farklı aygıtlar arasında özdeş olması beklenmez.

## Tekrar çalıştırma

Aşağıdaki komutlar depo kökünde hazır yürütücüyü kullanır. GPU komutları uygun aygıt gerektirir. Derlemeler ve GPU sınamaları [GitHub Actions](../.github/workflows/ai-portability.yml) üzerinde yürütülür.

```sh
bash scripts/check_training.sh "$CLI" 256 cpu
bash scripts/scale_trials.sh "$CLI"
bash scripts/check_transfer.sh "$CLI"
node scripts/check_dense.mjs "$CLI"
bash scripts/check_training.sh "$CLI" 256 gpu
```
