# Ahsare ile sözcük sırası, kod üretimi ve güvenli düzenleme

[İş listesi](AI_CODE_TR.md) · [İlk 124 görev](../examples/ai/code/README.md) · [Model](../lib/ai/structured.ahs) · [Deney sürümü](https://github.com/ocop0909/ahsare/tree/4bdbd6b0a40c7caca5ee8ccc6c61862687fc49f3)

**En belirgin kazanım** iki girdi arasındaki yönü ayırt etmek oldu. Eşit bütçeli karşılaştırmada sözcük sırasını koruyan model 60 görevin 60'ını, sıralamayı kaldıran model 30'unu çözdü. İki dış projedeki altı özgün İngilizce işlev açıklamasının tamamı girdi biçiminden dolayı reddedildi. Bu nedenle serbest dilde görev alma konusu hâlâ açık.

## Kullanmaya başlayın

Depo kökünden çalışın. `CLI` GitHub Actions üzerinde derlenmiş geliştirme yürütücüsünün mutlak yoludur. Ahsare, eğitimden ifadelerin üretilmesine kadar tüm model işlemlerini yapar. Node.js süreçleri yönetir, çıktı biçimini ve sonuçları denetler. Bir model hizmetine istek gönderilmez.

```sh
export AHSARE_PYTHON=0 AHSARE_JIT=0
work=$(mktemp -d)
src=examples/ai/code
ahs() {
    "$CLI" run --interp --no-return-value "$@"
}
ahs "$src/train.ahs" "$src/train.txt" 789 >"$work/base"
ahs "$src/order_train.ahs" "$src/order.txt" 789 order >"$work/order"
printf '%s\n' \
  '["pair","tax","price","price eksi tax"]' \
  '["if","en az",300,1,0]' \
  '["map","-5 ekle"]' |
  ahs "$src/structured.ahs" "$work/order" "$work/base"
```

Her satırda bir JSON dizesi gelir. İlk yanıtın içeriği şöyledir.

```ahs
fn apply(tax: Int, price: Int) -> Int:
    return price - tax
```

- `pair` önce imzadaki iki adı, sonra üç sözcüklü görevi alır. Yirmi izinli ad ve dokuz işlem sözcüğü [kaynakta](../lib/ai/structured.ahs) tanımlıdır. Girdiler farklı olmalı ve her biri bir kez geçmelidir.
- `if` eşik sözü, sınır, doğru değer ve yanlış değer alır. Örnekte eşitlik kapsanır. Üç tamsayı da −999 ile 999 arasında olmalıdır.
- `map` önceki modelin en yüksek puanlı tamsayı ifadesini listeye uygular. Bir ile üç adım alır. Sabitler artık sıfır ve negatif değerleri de kabul eder. Başında artı veya gereksiz sıfır bulunan yazımlar, `-0`, çift sabit ve sınır dışı değerler reddedilir.
- Bunlar ilk önerilerdir. Eğitim ifadelerinin dışındaki sözcük birleşimleri yanlış yorumlanabilir. Bir çağrıda en çok 100 satır verin. Üretilen metni çalıştırmadan önce kontrol edin.

## Aynı bütçede ne değişti?

İki doğrusal sınıflandırıcı da [aynı 30 satır](../examples/ai/code/order.txt), 23 sözcük, 10 sınıf, 690 ağırlık, 789 başlangıcı ve 48 AdamW adımı kullanır. Biri üç konumu ayrı tutar. Diğeri sözcüğü üç konuma eşit dağıtır. İki ad imzadaki sıralarına göre yer tutuculara dönüştürülür. Dönüş işlemi modelin sınıf tahmininden seçilir.

| Sınama | Sırayı kaldıran | Sırayı koruyan |
|---|---:|---:|
| 10 ad çifti × 3 işlem × 2 yön, doğru işlev | 30/60 | 60/60 |
| Bu işlevlerin tek tek girdileri | 150/240 | 240/240 |
| İki dış projedeki doğru işlev | 3/6 | 6/6 |
| Dış projelerin belgelenmiş tamsayı örnekleri | 9/14 | 14/14 |

Eğitim kalıpları yeniden kullanıldı. Ters yönde 30 karşı örnek var. Eşit girdilerde yön hatası gizlenebildiği için bir işlevin dört girdiyi de geçmesi gerekir. Ayrı 30 koşul görevinde sınırın hemen altında, eşitlikte ve hemen üstünde **90/90** sonuç doğru çıktı. 30 liste görevinde boş, tek elemanlı ve tekrar içeren listelerle **90/90** sonuç doğru çıktı. Liste deneyinde ilk işlem modeli kullanıldı.

### Dış sınama ve başarısızlıklar

[Önceden sabitlenen protokol](../examples/ai/code/blind.md) Ramda 0.30.1 ve Lodash 4.17.21 içindeki üçer işlemi kapsar. İki proje eğitimde kullanılmadı. İşlem adları eğitim sözlüğündeydi. Her iki modelin altı tahmini, [beklenen sonuçlar](../examples/ai/code/external.json) alınmadan önce kaydedildi. Denetleyici tahmin özetlerini doğrulamadan cevapları okumaz. Sırayı kaldıran model Ramda çıkarmasında 2 yerine −2 döndürdü. Lodash'ın iki karşılaştırmasında eşit olmayan dört girdiyi de ters yorumladı.

Sonradan eklenen [özgün açıklama denemesinde](../examples/ai/code/descriptions.jsonl) aynı iki projenin insan yazımı görev cümleleri işlem adına çevrilmeden verildi. **0 doğru, 0 yanlış kabul, 6 ret** görüldü. Altı isteğin tamamında `E_PAIR` çıktı. Bu ikinci deneme önceden kaydedilmiş kör puana katılmadı. İki projenin tamamı üzerinde değişiklik yapmak ve yeni katılımcıların serbest isteklerini sınamak ayrıca gerekiyor.

İlk 100 görevde üç eğitim başlangıcında da ilk eşleşmeyi koşulsuz alan yöntem 2 yanlış kabul verdi. Belirsizlikte duran yöntem 88–89 doğru, 11–12 soru ve 0 yanlış kabul verdi. Öğrenmeyen sözcük sayımı yöntemi aynı denetimle 2 yanlış kabul verdi. Örnek numaraları sıfırdan başlar.

| Görev | Ayırıcı girdi | Hatalı ilk eşleşme | Beklenen |
|---|---:|---:|---:|
| İlk küme 63 | 14 | 9 | 8 |
| İlk küme 87 | 14 | true | false |
| Takip kümesi 23 | 19 | true | false |

Takip kümesinde ilk eşleşme 24 görevde 1 yanlış kabul verdi. Denetimli model o görevde −15 girdisini sorarak durdu. Örneğin −15'te doğru yanıt `true` olsa da adayların tüm girdilerde eşdeğer olduğu sonucu çıkmaz. Aranan ayırıcı girdiler yalnızca −32 ile 32 arasındadır.

## Bir soruluk oturum

```sh
printf '%s\n' '["3 ekle","Int",[[0,3]]]' '[-1,2]' |
  node scripts/code_session.mjs "$CLI" "$work/base" --dialog
```

İlk satır `{"ask":[-1,[2,4]]}` döndürür. Model iki aday arasında karar vermek için −1 girdisindeki sonucu sorar. İkinci satırda yalnızca girdi ve yanıt verilir. Bu örnekte sonuç `x + 3` olur. Bekleyen soruyu `null` ile iptal edebilirsiniz. Oturum kapanınca adaylar unutulur. Seçeneksiz kip her satırda yeni görev alır. `--trace` üç adayı ve kontrol sonuçlarını da döndürür.

### Doğru işlev başına token

İlk 100 görev, başlangıç 789. Denetimli yollarda beş açık örnek bulunur. 89 görev doğrudan çözüldü. 11 ek soruya doğru yanıt verildiği varsayıldı ve o girdi son puandan çıkarıldı. Üç yolda da 333 aday kontrolünden 205'i örnekleri geçemedi. Ayrıntılı kipte bunların metni araç çıktısına dahildir. Diğer kiplerde yerel kontrollerin metni dışarı çıkmaz.

| Yöntem | Doğru | o200k toplam | o200k / doğru | cl100k / doğru |
|---|---:|---:|---:|---:|
| Ham ilk öneri, örneksiz | 87 | 4.734 | 54,41 | 59,11 |
| Ayrıntılı kontrol dökümü | 100 | 22.087 | 220,87 | 223,51 |
| Kısa yanıt, isteği yeniden gönder | 100 | 7.433 | 74,33 | 77,88 |
| Kısa yanıt, oturumu koru | 100 | 7.002 | 70,02 | 73,10 |

Oturumla birlikte ek sorulara ayrılan o200k maliyeti 577'den 146'ya indi. Toplam **%5,8** düştü. Ham ilk önerinin 13 yanlış çıkışı 399 token tuttu. Hatalar dahil ham yol doğru işlev başına hâlâ daha ucuzdur. Denetim ile ek örnekler doğruluğu artırırken ayrı maliyet getirir.

## Mevcut kodu değiştirirken

```sh
mkdir "$work/project"
cp lib/ai/code_limits.ahs "$work/project/"
export AHSARE_MEMORY_DIR="$work/memory" AHSARE_UNDO_DIR="$work/undo"
ahs "$src/suggest.ahs" "$work/order" CODE_HIGH n 'en çok' 899 >"$work/goal"
change_copy() {
    node scripts/guarded_change.mjs "$CLI" "$work/project" "$@"
}
change_copy preview <"$work/goal" >"$work/preview"
cat "$work/preview"
```

Önizlemede hedefi, önceki ve sonraki dönüşü, kanıt sayısını inceleyin. Bu örnekte çıktı `goal @id:CODE_HIGH n<=899` olmalıdır. Uygulamak ve geri almak için aynı geçici kopyada devam edin.

```sh
rev=$(node -pe 'JSON.parse(require("fs").readFileSync(0,"utf8")).revision' <"$work/preview")
change_copy apply "$rev" <"$work/goal"
change_copy undo
cmp lib/ai/code_limits.ahs "$work/project/code_limits.ahs"
```

Öneri üretici yalnızca dört eşik sözü ve 0–999 arası kesimler alır. [Denetleyici](CHANGE.md) alan, karşılaştırma yönü, sürüm ve çağıranları denetler. [Düzenleme deneyi](../scripts/check_guarded_change.mjs) gerçek sınır işlevinin kopyasını, aynı adlı ikinci bir modülü ve sentetik 20 çağıranı kullanır. İki geçerli önizlemede hedefle birlikte 21 dönüş denetlenir. 799 önerisi `n=800` girdisinde eski çağıranı bozduğu için reddedilir. Yanlış yöndeki karşılaştırma ve dosya değiştikten sonra eski öneri de reddedilir.

İki eş zamanlı yazardan biri uygulanır. Diğeri `E_BUSY` veya `E_STALE` alır. Yanlış modülde değişiklik sayısı sıfırdır. Geri alma sonrasında üç dosyanın baytları karşılaştırılır. Kilit yalnız aynı gerçek proje kökünde bu yardımcıyı kullanan süreçleri kapsar. Harici editörlerin eş zamanlı yazmasını engellemez. Ani kapanıştan sonra başka bir yazarın çalışmadığı doğrulanmadan `.ahsare-change.lock` dizinini kaldırmayın. Kanıtlar desteklenen saf dönüş ifadeleriyle sınırlıdır.

### Gerçek dosya yazımında maliyet

[30 eşleştirilmiş düzenlemede](../bench/edit/learned.mjs) 890–919 arasındaki sınırlar tek tek önerildi. Her iki biçimde aynı sürümler onaylandı, diske yazıldı ve geri alındı. Her altıncı görevde önce 799 isteğiyle bir ret ve ardından bir düzeltme sorusu oluşturuldu. Bu beş yanıt senaryoda belirlenmiştir.

| Yanıt | Girdi | Komut ve öneri | Araç yanıtı | Ek soru ve yanıt | Başarısız tur | Toplam | Doğru başına |
|---|---:|---:|---:|---:|---:|---:|---:|
| o200k JSON | 240 | 1.556 | 2.866 | 65 | 340 | 5.067 | 168,90 |
| o200k metin | 240 | 1.436 | 2.164 | 65 | 280 | 4.185 | 139,50 |
| cl100k JSON | 240 | 1.614 | 2.862 | 75 | 360 | 5.151 | 171,70 |
| cl100k metin | 240 | 1.494 | 2.190 | 75 | 300 | 4.299 | 143,30 |

Bu denemede kısa metin o200k ile %17,4, cl100k ile %16,5 daha az token gerektirdi. İki biçim de yerleşik komutta mevcuttu. Deney bu biçimlerin aynı görevlerdeki maliyetini karşılaştırır.

Her iki maliyet deneyi de [yerleşik sayaç](INTENT.md) ile kategori başına birleştirilmiş iletileri ölçer. Eğitim, yerel hesaplama süresi, deney hazırlığı, puanlama, deney kopyasını sıfırlama, sistem yönergeleri ve taşıma giderleri hariçtir. Bir ajan hizmetinin toplam faturası veya gerçek projelerde genel tasarruf bu sayılardan hesaplanamaz.

## Tekrar çalıştırma

```sh
node scripts/check_codegen.mjs "$CLI" reports
node scripts/check_extended.mjs "$CLI" reports
node scripts/check_guarded_change.mjs "$CLI"
node bench/edit/learned.mjs "$CLI"
```

[4ffd1fd sürümünün Linux çalıştırıcısında](https://github.com/ocop0909/ahsare/actions/runs/51912655219/job/160501280062) kaydedilen iki dosya ayrı ortamda aynı testlerle üretilen dosyalarla bayt bayt eşleşti. Bu sürümde özgün İngilizce cümleler ve 30 düzenlemenin maliyeti henüz eklenmemişti.

| 4ffd1fd için dosya | SHA-256 |
|---|---|
| `code-linux.json` | `5f1e12dd55f7a596667ad83268f24ce1979553cf77c2b185f9c6c0034d602978` |
| `extended-linux.json` | `f2467b519a64482a8b26d0167bdbdb52830cfc8ce10b011fca9c6fa2332478db` |

[Sonraki macOS denemesinde](https://github.com/ocop0909/ahsare/actions/runs/51913030209/job/160502469993) kod üretimi ve düzenleme kontrolleri geçti. Ayrı GPU sınaması 155 çarpım kaydı ve 154 sayaç değeriyle durdu. Tek kez yapılması gereken 13×17×11 çarpımı iki kez kaydedilmişti. Yorumlayıcı, kanıt arama sırasında ikinci bir kopyayı yarıştırabiliyordu. Süreç genelinde matris hızlandırıcısı kurulduğunda artık tek kopya çalışır. [GPU denetimi](../scripts/check_dense.mjs) bu sınamada 121 çarpımın tamamını boyutlarıyla sayar.

[GitHub karşılaştırması](https://github.com/ocop0909/ahsare/actions/workflows/ai-portability.yml) Linux, Windows ve macOS üzerinde kararları ve hata örneklerini karşılaştırır. Üç işletim sisteminin JSON dosyaları aynı dizindeyse `node scripts/check_codegen.mjs compare reports` ve `node scripts/check_extended.mjs compare reports` ile tekrar denetlenebilir. 30 düzenlemenin token sayımı GitHub'da Linux adımında yapılır. Geliştirme dalındaki bu çalışmalar genel kullanıma hazır bir sürüm kararı oluşturmaz.
