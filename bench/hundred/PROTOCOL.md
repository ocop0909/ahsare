# Transfer to 100 new historical bugs · 100 yeni tarihsel hata

Before measuring repairs, keep the Field Preview 4 policy at commit 5030eb7. Its test module, first-file ranking, up to 16 local attempts and one optional Qwen call stay fixed. Select historical non-security fixes from projects absent from the previous scored trials. No previous test IDs. One Python source change, up to 18 changed lines in total, one changed regression module. Freeze the manifest before controls. Append more candidates only if needed to reach 100. Use the first 100 eligible records in order. Never replace a failed repair.

Require a failing module in the original checkout and passing module plus project test directory after the upstream fix. Provide only the old checkout with the regression module overlaid. Never supply the source path, patch, message or gold line. Count missing traces and wrong paths as misses. Require the correct file and the same passing test counts. Compare upstream bytes and syntax separately. Publish failures, model inputs and outputs in tokens, and local attempts. Keep new policies separate and disclose any reuse of results.

İlk ölçüm 5030eb7 sürümünün aynı kurallarıyla yapılır. Önceden puanlanmamış projelerde, kaydedilen sıradaki ilk 100 uygun hata alınır. Eski kod testi geçememeli, özgün düzeltme hem test dosyasını hem proje testlerini geçmelidir. Çözücüye eski sürüm ile hatayı gösteren test verilir. Doğru kaynak dosyası, ileti ve yama gizlenir. Eksik iz, yanlış dosya ve başarısız öneriler sayılır. Yeni yöntemler ayrı ölçülür.

Use runtime tests. The initial environment ran the separate PyDash mypy examples as normal tests. They call reveal_type, which is not a Python runtime builtin. Repeat all controls with the same exclusion used by PyDash for runtime-only runs. Retain all other test failures.

Çalışma zamanı sınaması yapılır. İlk ortam PyDash'in mypy örneklerini normal Python testi gibi çalıştırdı. Projenin çalışma zamanı testlerinde kullandığı ayrımı uygulayıp tüm kontrolleri yeniden çalıştırıyoruz. Diğer test hatalarını koruyoruz.
