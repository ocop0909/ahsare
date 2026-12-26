# Ahsare Rescue · Yerel onarım

[English](#english) · [Türkçe](#türkçe)

## English

Find a candidate Python patch from a failing test. The tool works in a temporary copy. It never writes to the original project and never calls a model. Review the diff before applying it.

Use Linux x86-64, Python 3.12, Git and Docker. Run the following in the extracted kit. The first command builds the test image from public dependencies and needs network access. The demo has a function that mistakenly accepts a boolean as an integer.

```sh
docker build -t ahsare-rescue:1 -f bench/hundred/Dockerfile bench
python3 scripts/rescue.py --demo
python3 scripts/rescue.py /path/to/project tests/test_orders.py > proposed.diff
python3 scripts/rescue.py /path/to/project tests/test_orders.py --json
```

With a source checkout set AHSARE_CLI to the path of a compatible Ahsare executable. For multiple packages add `--package orders`. Projects need an importable module under the root or src, and a pytest suite under tests. The container uses its bundled dependencies. The snapshot copies regular Python, config, text and common data files up to 64 MiB total. It omits hidden files, symbolic links, build trees and virtual environments. Projects requiring other resources may fail or run fewer tests. Use only trusted projects. A container limits execution and does not guarantee isolation from hostile code.

* Exit 0 offers a unified diff on stdout after the reported failures, module, observation check and tests directory pass. Exit 1 offers no patch. Exit 2 indicates setup or input trouble. Diagnostics go to stderr.
* Ahsare ranks executed lines and produces candidate edits. Python collects traces, inspects syntax and runs tests. There are up to 16 local attempts across two files. The first module-passing candidate that survives observation gets one project test run.
* Observation compares common calls on simple inputs in previously passing tests, using two original runs. A changed result blocks the patch. Zero shared calls gives no behavioral evidence. Untested inputs, side effects, skipped calls and misleading tests can hide wrong fixes.
* JSON includes ranked files, attempts, source digest when available and a compact prompt with allowed lines when search fails. The prompt may contain private source and test text. Keep it local unless reviewed. The demo is synthetic and excluded from research scores.

The kit also tries five local edits written after the first 100-case comparison. They cover missing keys versus false values, calling a method on a class instead of its instance, lost keyword-only arguments, repeated positional arguments and unnecessary empty fallbacks. Treat them as hypotheses. They may change intentional behavior even when tests pass.

### Check an agent answer

If JSON returns a handoff, share its messages and schema with a trusted agent. Save its edits alongside the exact base value in a local file like `{"base":"…","edits":[{"line":2,"replacement":"return value[::-1]"}]}`. Run the original command with `--answer answer.json`. Rescue recomputes the target and allowed lines. It refuses to use a reply if the selected source, test or allowed lines changed. It checks the answer once without repeating local search. Inspect the patch before use. This check covers the selected source and test only.

## Türkçe

Hata veren testin yolunu gösterin. Araç kaynak dosyasını arar ve geçici kopyada değişiklik dener. Asıl projeye yazmaz ve model çağırmaz. Öneriyi uygulamadan önce inceleyin.

Linux x86-64, Python 3.12, Git ve Docker gerekir. Komutları açılan paket dizininde çalıştırın. İlk komut bağımlılıkları internetten alıp test imajını oluşturur. Örnekte bir işlev, mantıksal değeri yanlışlıkla tam sayı kabul ediyor.

```sh
docker build -t ahsare-rescue:1 -f bench/hundred/Dockerfile bench
python3 scripts/rescue.py --demo --lang tr
python3 scripts/rescue.py /proje/yolu tests/test_orders.py --lang tr > oneri.diff
python3 scripts/rescue.py /proje/yolu tests/test_orders.py --json
```

Kaynak depodan kullanırken AHSARE_CLI değişkenine uyumlu Ahsare çalıştırılabilir dosyasının yolunu verin. Birden fazla paket varsa `--package orders` ekleyin. Proje kökünde veya src içinde içe aktarılabilen bir modül ve tests altında pytest testleri gerekir. İmaj kendi bağımlılıklarını kullanır. Kopya Python, ayar, metin ve yaygın veri dosyalarını toplam 64 MiB'a kadar alır. Gizli dosyalar, sembolik bağlantılar, derleme dizinleri ve sanal ortamlar dışarıda kalır. Ek kaynak gerektiren projeler hata verebilir veya eksik sınanabilir. Yalnızca güvendiğiniz projeleri kullanın. Kapsayıcı, kötü niyetli koda karşı kesin güvence vermez.

* Çıkış kodu 0 ise hatalı örnekler, test dosyası, çağrı denetimi ve tests dizini geçmiştir. Standart çıktıda yama vardır. Kod 1 öneri olmadığını, 2 ortam veya girdi sorunu olduğunu bildirir. Açıklamalar hata kanalına gider.
* Ahsare çalışan satırları sıralar ve değişiklikler üretir. Python izleri toplar, söz dizimini inceler ve testleri çalıştırır. İki dosyada toplam en çok 16 yerel deneme yapılır. Dosya testleri ile çağrı denetimini geçen ilk öneri için proje testleri bir kez çalışır.
* Önceden geçen testlerdeki basit girdiler iki eski çalıştırmada tutarlıysa yeni sonuçla karşılaştırılır. Sonuç değişirse öneri elenir. Ortak çağrı yoksa davranış hakkında ek kanıt yoktur. Sınanmayan girdiler, yan etkiler, atlanan çağrılar ve yanıltıcı testler yanlış düzeltmeleri gizleyebilir.
* JSON çıktısı sıralamayı, denemeleri, varsa kaynak özetini ve sonuç alınamazsa izin verilen satırlarla kısa bir model isteğini gösterir. İstek özel kod ve test içerebilir. İncelemeden paylaşmayın. Örnek yapaydır ve saha puanına katılmaz.

Paket ilk 100 görevlik karşılaştırmadan sonra yazılan beş yerel düzenlemeyi de dener. Eksik anahtar ile yanlış sayılan değerlerin ayrımı, örnek yerine sınıf üzerinden çağrılan metotlar, kaybolan adlandırılmış parametreler, tekrarlanan konumsal argümanlar ve gereksiz boş varsayılan değerler ele alınır. Testler geçse bile bu öneriler istenen davranışı değiştirebilir.

### Ajan yanıtını sına

JSON çıktısında handoff varsa iletileri ve şemayı güvendiğiniz ajana iletebilirsiniz. Düzenlemeleri aynı base değeriyle `{"base":"…","edits":[{"line":2,"replacement":"return value[::-1]"}]}` biçiminde yerel dosyaya kaydedin. İlk komuta `--answer answer.json` ekleyin. Rescue hedefi ve izin verilen satırları tekrar bulur. Seçilen dosya, test veya izin verilen satırlar değiştiyse yanıtı reddeder. Yerel yama aramasını tekrarlamadan yanıtı bir kez sınar. Uygulamadan önce yamayı inceleyin. Güncellik denetimi yalnızca seçilen kaynak ve test ile sınırlıdır.
## Learn a correction · Düzeltme öğret

After the Docker setup, try two disposable Python projects with different names.

Docker kurulumundan sonra farklı adlar kullanan iki geçici Python projesiyle deneyin.

```sh
python3 scripts/learn_demo.py --lang en
python3 scripts/learn_demo.py --lang tr
python3 scripts/rescue.py --rules
```

Teach from a trusted correction. The project still contains the original bug and its reproducing test. The last argument points to a separate corrected copy of the entire Python file. Keep the JSON bank outside the project. This command checks the proposed correction in a temporary directory, including the project tests, before saving a pattern.

Güvendiğiniz bir düzeltmeyi öğretin. Projede eski hata ve hatayı gösteren test durur. Son argüman düzeltilen Python dosyasının tam kopyasıdır. JSON kural dosyasını proje dışında tutun. Komut öneriyi geçici dizinde proje testleri dahil sınar, ardından kalıbı kaydeder.

```sh
python3 scripts/rescue.py ./shop tests/test_count.py --bank ./rules.json --teach shipping/units.py ./correct.py
python3 scripts/rescue.py ./books tests/test_count.py --bank ./rules.json --json
python3 scripts/rescue.py --bank ./rules.json --rules
python3 scripts/rescue.py --bank ./rules.json --forget RULE_ID
```

* No flags uses the bundled rules. `--bank` selects a private bank. Use `--no-memory` for the older local policy. Add `--remember --bank ./rules.json` to an `--answer` command to learn from a verified agent response. Only explicit teaching and forgetting update the bank. The source checkout stays untouched.
* Ahsare replaces user identifiers with slots, preserving repeated names. Rules retain approved tokens and provenance digests. A single keyword-only parameter can supply a missing argument. The learner currently requires one changed line, no indentation change, no string literals or comments, approved tokens and exact reconstruction. It rejects conflicting examples in one bank. No general correctness guarantee follows from passing tests.
* Use trusted files. A digest checks consistency and provides no authentication. The Linux writer serializes changes with a directory lock and atomically replaces the bank. The limits are 128 rules and 256 KiB. New proposals use at most four of the original sixteen attempts. JSON exposes the bank digest, attempted rule count, and selected rule ID when a learned proposal passes.

* Seçenek verilmezse paketle gelen kurallar kullanılır. `--bank` özel kitaplığı seçer. `--no-memory` önceki yerel yöntemi çalıştırır. Doğrulanan bir ajan yanıtından öğrenmek için `--answer` komutuna `--remember --bank ./rules.json` ekleyin. Yalnızca açık öğrenme ve silme istekleri kitaplığı günceller. Proje dosyaları değişmez.
* Ahsare proje adlarını değişkenlerle temsil eder. Aynı adın tekrarlarını korur. Kurallarda izinli sözcükler ve kaynak özetleri bulunur. İşlevde tek bir yalnızca adıyla verilebilen parametre varsa eksik argümanı buradan alabilir. İlk sürüm girintisi değişmemiş, yorum ve metin sabiti içermeyen tek satırlık düzeltmeleri öğrenir. Özgün düzeltmeyi birebir üretemeyen veya kayıtlı örnekle çelişen kalıbı reddeder. Testlerden geçmek genel doğruluk garantisi vermez.
* Güvendiğiniz dosyaları kullanın. Özet, tutarlılığı denetler. Dosyayı kimin oluşturduğunu doğrulamaz. Linux sürümü yazma işlemlerini dizin kilidiyle sıraya alır ve kitaplığı tek işlemde değiştirir. Sınır 128 kural ve 256 KiB. Öğrenilmiş kurallar 16 deneme hakkının en çok dördünü kullanır. JSON çıktısında kitaplık özeti, öğrenilmiş deneme sayısı ve varsa başarılı kuralın kimliği bulunur.

### Learn from Git history · Git geçmişinden öğren

```sh
python3 scripts/learn_history.py ./shop --limit 10 --bank ./rules.json --lang tr
```

Run on a trusted local repository. Rescue checks the most recent first-parent commits (maximum 100). A candidate must change exactly one source line and one test file under tests. The tool reconstructs both versions in a temporary directory, runs the same teaching checks and reports verified examples and skips as JSON. It never switches branches, changes the index, commits files or sends a request to a model. Each accepted example updates the bank independently. The project size and file limits still apply. Commits containing symlinks or submodules are skipped.

Güvendiğiniz yerel bir Git deposunda çalıştırın. Araç son kayıtları ilk ebeveyn üzerinden izler (en çok 100 kayıt). Bir kaynak satırı ve tests altındaki bir test dosyası değişmiş olmalıdır. Araç iki sürümü geçici dizinde oluşturur, öğretme denetimlerini çalıştırır ve doğrulanan örneklerle atlanan kayıtları JSON olarak döndürür. Dal değiştirmez, Git dizinini düzenlemez, kayıt oluşturmaz ve modele istek göndermez. Her başarılı örnek kitaplığı ayrı günceller. Proje boyutu ve dosya sınırları geçerlidir. Sembolik bağlantı veya alt modül içeren kayıtlar atlanır.

### Conditional edits · Koşul değişiklikleri

For a bare `if x:`, Rescue can observe whether replacing it with `if x is not None:` could change the decision in the failing tests. It skips that rule if every observed value was None or a truthy built-in value. Zero and empty strings can change the decision. Unknown types remain eligible. Only the line and a decision flag leave the container for this check.

Rescue, yalın bir `if x:` koşulunu `if x is not None:` yapmanın hatayı gösteren testlerde kararı değiştirip değiştiremeyeceğini izler. Görülen değerlerin tümü None veya doğru sayılan yerleşik değerlerse bu kuralı atlar. Sıfır ve boş metin sonucu değiştirebilir. Bilinmeyen türlerde öneri korunur. Bu denetim için kapsayıcıdan yalnızca satır kimliği ve karar işareti çıkar.
