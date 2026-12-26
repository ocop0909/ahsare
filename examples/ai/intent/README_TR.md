# Türkçe veya İngilizce değişikliği önizleme

[English](README.md) · [Sonuçlar ve sınırlar](../../../bench/intent/README_TR.md) · [50 hedef](../../../docs/AI_INTENT_TR.md)

Bu deneysel araç, yan etkisiz ve mantıksal değer döndüren desteklenen işlevlerde mevcut tam sayı eşiklerini değiştirir. Metin çözümleme, hesap, örnekler, soru seçimi, eğitim ve tahmin Ahsare ile çalışır. Node.js proje bilgilerini, yerel kayıtları ve iletişimi yönetir. Ahsare komut satırı öneriyi `change --strict` ile denetler. Ağ üzerinden model çağrılmaz.

## Bir kopyada dene

Bash, Node.js 20 veya üstü ve bu dalın GitHub Actions üzerinde derlenen geliştirme sürümünü kullan. Deponun kökünde `CLI` değişkenini çalıştırılabilir dosyanın tam yoluna ayarla. Boş Git klasörü örneğin proje kökünü belirler.

```bash
demo=$(mktemp -d)
cp -R examples/ai/intent/shop "$demo/shop"
mkdir "$demo/shop/.git"
export AHSARE_INTENT_DIR="$demo/state" AHSARE_MEMORY_DIR="$demo/memory" AHSARE_UNDO_DIR="$demo/undo"
node scripts/intent.mjs "$CLI" "$demo/shop" <<'JSON'
{"op":"plan","lang":"tr","text":"Altın üyeler için ücretsiz kargoyu 500 liradan 300 liraya çek. Diğer üyeler aynı kalsın."}
{"op":"plan","lang":"en","text":"Reduce free shipping for gold members by 40%. Leave other members unchanged."}
JSON
```

İki istek aynı sürüm kodunu ve ayrı önizleme numaralarını verir. Model çağrısı sıfırdır. `gold=true` koşulu korunur. Her sınama `[girdi, önce, sonra]` biçimindedir. Sınır örnekleri koşulu sağlayan gruba aittir.

| Tutar (TL) | Altın üye önce | Altın üye sonra | Diğer üyeler önce ve sonra |
|---:|:---:|:---:|:---:|
| 299 | ücretli | ücretli | ücretli |
| 300 | ücretli | ücretsiz | ücretli |
| 499 | ücretli | ücretsiz | ücretli |
| 500 | ücretsiz | ücretsiz | ücretli |

## Soruyu yanıtla, incele ve onayla

`node scripts/intent.mjs "$CLI" "$demo/shop" cli` komutunu çalıştır. Her satırda bir JSON nesnesi gönder. Açılı ayraçların içindeki alanları bir önceki yanıttan al. Kaynağın değişmemesi için önizlemede durabilirsin.

```jsonl
{"op":"plan","lang":"tr","text":"Ücretsiz kargoyu %40 azalt."}
{"op":"answer","lang":"tr","ref":"<soru>","answer":"sadece altın üyeler"}
{"op":"authorize","lang":"tr","ref":"<önizleme>","revision":"<sürüm>"}
{"op":"apply","lang":"tr","grant":"<onay>"}
```

Eksik kapsamda `ask` döner. Vazgeçmek için soru numarasıyla `cancel` gönder. Onaydan önce hedefi, koşulu, eski ve yeni değerleri, testleri ve kanıt sayısını incele. Yalnızca yerel komut satırı onay üretebilir. Yazma başarısız olsa bile onay tüketilir. Denetlenen proje değişirse önceki onay geçersiz olur. Soru ve önizleme numaraları 15 dakika geçerlidir. Onay süresi önizlemeyle birlikte dolar.

Aynı işlem aynı projede başka dilde de yinelense `already_applied` dönebilir. Açıkça belirtilen eski değer artık geçerli olmayabilir. Bilinçli tekrar için yeni bir `task` değeri ver. Yeniden denerken değeri koru. Koruma aynı işlem grubuna uygulanır. Grup içeriği, görev, işlem veya özel kayıtlar değişirse işlem kimliği de değişir.

## Proje veya model ekle

Her kalıcı `# @id` için [intent.json](shop/intent.json) içine iki dilde terim gir. [Koşul ve imza](shop/rules.ahs) kaynakla uyuşmalı. Birimler `count` (adet), `TRY` (tam lira) veya `kurus` olabilir. Üst sınırlar 32 kural, istekte 1–16 farklı değişiklik ve cümlede 512 NFC karakteridir. Eşik 0 ile 999999999 arasındadır. Tanınmayan ifadeler, belirsiz birimler ve kayıt biriminde kesirli sonuçlar planı durdurur. Mevcut tam sayı karşılaştırması korunur. Araç yeni grup veya genel amaçlı işlev oluşturmaz.

```bash
node scripts/intent.mjs "$CLI" train >"$demo/model.json"
node scripts/intent.mjs "$CLI" "$demo/shop" cli "$demo/model.json" <<'JSON'
{"op":"plan","lang":"tr","mode":"hybrid","text":"Kapasite sınırını 90 olarak belirle."}
{"op":"plan","lang":"en","mode":"hybrid","text":"Set the capacity at 90."}
JSON
```

`rule` [temel kalıpları](grammar.txt) kullanır. `hybrid` yalnızca [ek kalıplarda](alternate.txt) model denetimi ister. `model` desteklenen her değişikliği modele de denetletir. İki sınıflandırıcının işlem, hedef, koşul ve sayı alanlarında çözümleyiciyle uyuşması ve güvenin en az 0,65 olması gerekir. Eğitimde özel proje metni kullanılmaz.

| İstek | Amaç |
|---|---|
| `{"op":"rank","lang":"tr","text":"ücretsiz kargo"}` | En çok üç aday gösterir. Sıralama yazma izni vermez. |
| `{"op":"infer","candidates":[[">",300],[">=",300]],"examples":[]}` | 300 için sonucu sorar. Örneklere `[300,true]` ekleyerek çözebilirsin. |
| `{"op":"context"}` | Bilgileri ve bir özet kimliğini döndürür. Sonraki istekte `baseline` verirsen değişen ve silinen kayıtları alırsın. |
| `{"op":"impact","from":"PARENT","to":"SHIP"}` | İki kimlik de varsa en kısa çağrı yolunu verir. Döngüler ve belirsiz çağrılar ayrı gösterilir. |
| `{"op":"compare","left":"<ref>","right":"<ref>"}` | Planları karşılaştırır. Ortak çağıran olası çakışma sayılır. |
| `{"op":"recover"}` | Yalnız yerel komut satırında çalışır. Yeniden denemeden önce kesilen işlemi incele. |

Her istekte `lang` alanı `en` (varsayılan) veya `tr` olabilir. Alan adları ve hata kodları sabittir. Önizleme veya bağlam için `budget` ile o200k yanıt bütçesi verilebilir. Tam yanıt sığmazsa `E_BUDGET` eksik alanları, gereken toplam ve ek token sayısını verir. Hata iletisi çok küçük bir bütçeyi aşabilir. MCP dışında `compact:true` yakalanan hataları kısaltır.

Tek değişiklik çağıranı etkiliyorsa `suggest:true` ile denetimden geçen bir ara eşik isteyebilirsin. Yanıt yine `E_PRESERVE` ve karşı örnekle durur. Öneri bulunamayabilir. Önerinin onay numarası yoktur. İlerlemek için öneriyi inceleyip yeni istek gönder.

Satır başına JSON için `cli` yerine `editor`, standart girdi ve çıktıdaki `ahsare_intent` aracı için `mcp` kullan. İkisi de yazmak için onay ister. Onayları ve özel kayıtları sürüm denetimi dışında tut. Varsayılan `~/.ahsare/intent` klasöründe bekleyen metin, plan ve kesinti sonrası dosya kopyaları kalabilir. Sürenin dolması dosyaları silmez. Aracı yalnız güvenilen yerel istemcilerle kullan. Kilit, bu kurala uyan yazıcıları koordine eder. Kurtarma yalnız beklenen içeriği geri alır ve tanımadığı değişiklikte durur. Elektrik kesintisine veya dışarıdan eşzamanlı yazmaya karşı tam güvence yoktur.

Plan isteğine `"format":"table"` ekleyerek düzenlemelerin sütun adlarını ortak kullanabilirsiniz. Girdi dizisi ve iki bit dizisi bütün sınır sonuçlarını saklar. Bütçe biçimlendirilmiş yanıta uygulanır. [Çevrimdışı demo](../../../docs/EDITS_PREVIEW.md).
