# Guarded Python edits · Denetimli Python düzenlemeleri

[English](#english) · [Türkçe](#türkçe) · [Trial / Sınama](../bench/transfer/README.md)

## English

Use Python 3.12+ and the Ahsare CLI built from this checkout. Run from the repository root with a relative target path. `AHSARE_CLI` may point to the executable if it is outside PATH. No API key is needed. The helper does not contact a model, run the target program or write to the target.

1. Choose a small relevant range of a UTF-8 Python file. Prepare the messages and JSON schema. The original source indentation and line numbers stay in the context. The first request accepts one to five replacements on distinct visible lines.
2. Keep the SHA-256 locally. Send only `messages` and `response_format` to a compatible model through your own client. Review the content first. The context includes your source.
3. Save the model’s JSON response content as `answer.json`. Validate it and inspect the resulting Ahsare edit. The SHA-256 check detects a changed base before packing.
4. On failure, ask for a different edit with the shorter fragment schema. The retry changes one unique substring. Passing the first reply with `--previous` blocks a normalized duplicate.

## Türkçe

Bu kaynaktan derlenmiş Ahsare ve Python 3.12+ kullanın. Depo kökünden, göreli bir dosya yoluyla çalıştırın. Gerekirse `AHSARE_CLI` ile program yolunu belirtin. Araç API anahtarı istemez. Modele bağlanmaz, hedef programı çalıştırmaz ve hedefi değiştirmez.

1. UTF-8 Python dosyasının ilgili satır aralığını seçin. İstemi ve JSON şemasını hazırlayın. Satır numaraları ve kaynak girintisi korunur. İlk yanıt, görünür ve birbirinden farklı en fazla beş satırı değiştirebilir.
2. SHA-256 değerini yerel olarak saklayın. Yalnız `messages` ve `response_format` alanlarını kendi istemcinizle uyumlu bir modele gönderin. İçerikte kaynak kod bulunduğundan önceden inceleyin.
3. Yanıtın JSON içeriğini `answer.json` dosyasına kaydedin. Doğrulamadan sonra Ahsare komutunu inceleyin. SHA-256 kontrolü kaynak değişince işlemi durdurur.
4. Başarısız öneriden sonra tek metin değişikliğine izin veren şemayı kullanın. Aranan parça satırda tam bir kez geçmelidir. `--previous` ile ilk yanıtı verirseniz girinti düzeltildikten sonra aynı olan öneri elenir.

## Example · Örnek

```sh
python3 scripts/guarded_edit.py example.py --lines 2:8 --request < report.txt > request.json
sha=$(python3 -c 'import json; print(json.load(open("request.json"))["sha256"])')
python3 scripts/guarded_edit.py example.py --lines 2:8 --sha256 "$sha" < answer.json > change.txt
```

```json
{"edits":[{"line":3,"replacement":"return quantity * price"}]}
```

### Retry · Yeniden deneme

```sh
python3 scripts/guarded_edit.py example.py --lines 2:8 --sha256 "$sha" --request --retry 'syntax@3' < report.txt > retry.json
python3 scripts/guarded_edit.py example.py --lines 2:8 --sha256 "$sha" --retry 'syntax@3' --previous answer.json < alternative.json > alternative.txt
```

```json
{"line":3,"find":"quantity + price","new":"quantity * price"}
```

## Local proposals · Yerel öneriler

```sh
python3 scripts/guarded_edit.py example.py --lines 2:8 --variants > candidates.jsonl
```

This optional command uses the same Ahsare rules as the trial, with no model call. It emits up to 32 syntactically valid changes, one per line. Each record has the original digest, candidate digest and an `answer` object compatible with the validation step above. A range may produce no proposals. Check candidates against a failing example in isolation and keep separate regression tests before accepting any change.

Bu seçenek sınamadaki Ahsare kurallarıyla model çağırmadan en fazla 32 öneri üretir. Her satırda özgün dosya ve önerinin özet değerleri ile doğrulama adımında kullanabileceğiniz `answer` nesnesi bulunur. Bazı aralıklarda hiç öneri çıkmaz. Önerileri yalıtılmış bir ortamda hatayı gösteren örnekle sınayın. Kabul etmeden önce ayrı regresyon testleri uygulayın.

## Limits · Sınırlar

Ahsare restores the outer indentation and keeps relative block indentation. Python parses the complete file and checks compilation without executing it. The CLI then checks the exact target bytes in memory. Keep the file unchanged until applying a reviewed payload with `ahsare edit < change.txt`. Run independent tests before using the result. A syntactically valid edit can still change behavior. A model should never receive secrets or be allowed to run arbitrary commands.

Ahsare dış girintiyi kaynaktan alır ve blok içindeki göreli girintiyi korur. Python tüm dosyayı çalıştırmadan ayrıştırıp derlenebilirliğini denetler. Ahsare çıktı baytlarını bellekte doğrular. Dosyayı değiştirmeden incelemesi tamamlanan komutu `ahsare edit < change.txt` ile uygulayın. Sonucu kullanmadan önce bağımsız testleri çalıştırın. Sözdizimi doğru bir yama davranışı bozabilir. Modele gizli veri veya sınırsız komut çalıştırma izni vermeyin.

## Structural suggestions · Yapısal öneriler

```sh
python3 scripts/guarded_edit.py example.py --lines 2:8 --patterns > patterns.jsonl
```

This separate experimental mode was developed after the six-report trial. Python identifies call sites and expressions. Ahsare proposes the replacement text. The command uses no model and emits up to 24 candidate groups in the same format as `--variants`. Each group is an alternative against the original. Never stack them without recomputing the original digest and proposals. Only the supplied range can be edited. The analysis can inspect definitions elsewhere in the file.

Bu ayrı deneysel seçenek altı kayıtlı sınamadan sonra geliştirildi. Python çağrıları ve ifadeleri bulur. Ahsare değişikliği önerir. Komut model çağırmadan `--variants` ile aynı biçimde en fazla 24 öneri grubu üretir. Her grup özgün dosya için bir seçenektir. Birini uyguladıktan sonra özet değerini ve önerileri yenileyin. Araç dosyanın diğer bölümlerindeki tanımları okuyabilir. Yalnızca seçilen aralığı düzenleyebilir.

| Rule / Kural | Review before applying | Uygulamadan önce kontrol |
|---|---|---|
| `forward` | Pass a matching optional keyword to a local function. Check name binding and intended defaults. | Aynı adlı isteğe bağlı argümanı iletir. Bağlanan işlevi ve varsayılan değerleri doğrulayın. |
| `signed` | Consider a leading minus before decimal checks followed by integer conversion. Verify negative indices are allowed. | Tam sayıya dönüşüm öncesinde eksi işaretine izin verir. Negatif indislerin geçerli olduğunu doğrulayın. |
| `prefix` | Remove complete repeated delimiters before splitting. Check empty separators and variable scope. | Ayırmadan önce yalnızca tam ayraçları kaldırır. Boş ayracı ve değişken kapsamını kontrol edin. |
| `membership` | Try tuple membership for unhashable inputs. Lookup becomes linear. Check duplicate and ordering behavior. | Karma değeri üretilemeyen girdiler için demet içinde arama önerir. Arama doğrusal olur. Sıra ve yinelenen elemanları denetleyin. |

## Find the file · Dosyayı bulma

From the repository root, set `AHSARE_CLI` to an absolute executable path. The locator reads a failing pytest module and its execution trace. It emits the first matching module, its digest, scored line numbers and compact context. It writes no files in the checkout and does not call a model. Review the output locally before sharing source text.

Depo kökünden çalıştırırken `AHSARE_CLI` değişkenine çalıştırılabilir dosyanın tam yolunu verin. Araç başarısız pytest dosyasını ve yürütme izini okur. İlk sıradaki modülü, özet değerini, sıralanmış satır numaralarını ve kısa bağlamı döndürür. Hedef dosyaları değiştirmez ve model çağırmaz. Kaynak kod içeren çıktıyı paylaşmadan önce inceleyin.

```sh
python3 scripts/locate_fault.py /path/to/checkout tests/test_calc.py --trace trace.json
```

For a new trace, the following mode uses Docker to execute project code offline. Use a disposable checkout containing only the code and tests. The container can read the entire supplied directory. The image must contain the project's dependencies. Use the importable package name after `--package`. This mode supports the Python layout and pytest runner used in [the trial](../bench/wild/README.md).

Yeni bir iz için alttaki kip Docker içinde proje kodunu ağ erişimi olmadan çalıştırır. Yalnızca kod ve test içeren geçici bir kopya kullanın. Kapsayıcı verilen dizinin tamamını okuyabilir. Bağımlılıklar Docker kalıbında bulunmalıdır. `--package` sonrasına Python'da içe aktarılan paket adını yazın. Bu kip [deneydeki](../bench/wild/README.md) Python dizin yapısını ve pytest çalıştırıcısını destekler.

```sh
docker build -t wild bench/wild
python3 scripts/locate_fault.py /path/to/checkout tests/test_calc.py --package calc
```
