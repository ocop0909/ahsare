# Ahsare · Verified edits preview 1

**English** · [Türkçe](#türkçe) · [Downloads and measurements](https://github.com/ocop0909/ahsare/releases/tag/edits-preview-1)

Change six shop rules, including a shipping threshold for gold members. Compare each resulting file byte for byte with the expected version. Now request a forbidden change as the last of six edits and check that all original files survive. This is a local experiment on generated fixtures. It needs no AI service, account or network access.

## Try it

Extract the ZIP for your operating system. Open a terminal in the folder containing this README and `demo.mjs`. Use Node.js 20 or newer. The kit includes a development build of Ahsare and the Ahsare modules. No package install is required. On Linux and macOS, if your extractor omitted execute permissions, run `chmod +x ahsare`.

```sh
node demo.mjs en
node demo.mjs tr
node demo.mjs --verify
```

The first two commands run one scenario. The last runs all five variants in both languages and prints JSON. From a repository checkout, set `AHSARE_CLI` to an absolute path to the matching development binary. The demo creates and removes private test directories. It never accepts a project path. It simulates approval on its own copies. In the actual interface, review and approve every plan locally.

| Method | Six edits | Approvals | Preview |
|---|---|---:|---|
| single | one at a time | 6 | JSON objects |
| batch | one transaction | 1 | JSON objects |
| table | one transaction | 1 | shared column names and ordered test points |

The table includes IDs, guards, units, old and new expressions, preservation scope and all boundary inputs. Each position in the before and after strings is the Boolean result for that input. The demo expands the table and requires the same facts, order and tests as both other methods. Each method must yield the expected bytes for every rule, including the untouched seventh rule, glossary and policy.

The results count JSON lines for requests and replies, including preview, approval and write. Each direction is tokenized as a stream with o200k_base and cl100k_base. Random one-use grants and revision IDs cause small variations. The separate refusal test is excluded equally. Grouping trades six review decisions for one. The table-only comparison holds the number of approvals fixed. These totals exclude model prompts, reasoning, chat wrappers, CPU costs and human time. The five variants reuse six patterns and translations. They cannot establish general savings on free-form engineering tasks.

## Use the interface

Choose `format:"table"` on a plan to request the compact response. Omit it for normal JSON. A response budget is checked after formatting. Changes still need the same native verifier and local approval. A question retains the original format. See the [English guide](https://github.com/ocop0909/ahsare/blob/edits-preview-1/examples/ai/intent/README.md) and [earlier model failures](https://github.com/ocop0909/ahsare/blob/edits-preview-1/bench/intent/README.md).

## Türkçe

**Ahsare · Doğrulanmış düzenlemeler, ilk ön sürüm** · [İndirmeler ve ölçümler](https://github.com/ocop0909/ahsare/releases/tag/edits-preview-1)

Altın üyelerin kargo eşiği dahil altı mağaza kuralını değiştir. Dosyaları beklenen sonuçlarla bayt düzeyinde karşılaştır. Ardından altıncı işlemi yasaklı bir değişiklik yap ve bütün dosyaların korunduğunu denetle. Yerel deneme yapay örnekler kullanır. Yapay zekâ hizmeti, hesap veya internet bağlantısı gerekmez.

İşletim sistemine uygun ZIP dosyasını çıkar. Bu kılavuzun ve `demo.mjs` dosyasının bulunduğu klasörde terminal aç. Node.js 20 veya üstünü kullan. Ahsare geliştirme sürümü ve Ahsare modülleri pakette gelir. Ek paket kurulumu gerekmez. Linux veya macOS’ta çalıştırma izni kaybolduysa `chmod +x ahsare` komutunu çalıştır.

```sh
node demo.mjs tr
node demo.mjs en
node demo.mjs --verify
```

İlk iki komut tek senaryoyu, sonuncusu beş çeşidin tamamını iki dilde çalıştırır ve JSON üretir. Kaynak deposundan çalışırken `AHSARE_CLI` değişkenine uyumlu geliştirme sürümünün tam yolunu ver. Demo geçici test klasörleri açıp siler. Proje yolu kabul etmez. Yalnız kendi örneklerinde onayı canlandırır. Gerçek arayüzde her planı yerel olarak inceleyip onayla.

| Yöntem | Altı düzenleme | Onay | Önizleme |
|---|---|---:|---|
| single | tek tek | 6 | JSON nesneleri |
| batch | tek işlemde | 1 | JSON nesneleri |
| table | tek işlemde | 1 | ortak sütunlar ve sıralı sınır noktaları |

Tablo kimlikleri, koşulları, birimleri, eski ve yeni ifadeleri, korunacak kapsamı ve tüm sınır girdilerini içerir. Önce ve sonra dizilerinde her rakam aynı sıradaki girdinin mantıksal sonucudur. Demo tabloyu açar ve üç yöntemde de bilgilerin, sıralamanın ve sınamaların aynı olmasını şart koşar. Her yöntem yedinci kural, sözlük ve yasaklar dahil bütün dosyaları beklenen içerikle bayt düzeyinde karşılaştırır.

Ölçüme önizleme, onay ve yazmanın JSON istek ve yanıtları girer. Her yön ayrı bir metin olarak o200k_base ve cl100k_base ile sayılır. Rastgele tek kullanımlık onaylar ve sürüm kodları küçük farklara yol açabilir. Ayrı ret sınaması üç yöntemin de hesabı dışında kalır. Toplu kullanım altı onay kararını bire indirir. Yalnız tablo etkisi karşılaştırılırken onay sayısı aynıdır. Model istemleri, düşünme, sohbet protokolü, işlemci ve insan zamanı sayılmaz. Beş çeşitte aynı altı kalıp ve çevirileri kullanılır. Bu ölçüm, her yazılım görevinde genel tasarruf kanıtlamaz.

Plan isteğinde `format:"table"` kısa yanıtı açar. Varsayılan yanıt normal JSON biçimindedir. Bütçe biçimlendirmeden sonra denetlenir. Yerel doğrulayıcı ve yazma onayı aynen korunur. Ek soru ilk isteğin biçimini korur. [Türkçe kılavuz](https://github.com/ocop0909/ahsare/blob/edits-preview-1/examples/ai/intent/README_TR.md) ve [önceki model kayıpları](https://github.com/ocop0909/ahsare/blob/edits-preview-1/bench/intent/README_TR.md).
