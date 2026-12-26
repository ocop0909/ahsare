# Ahsare field preview 1

[Results, failures and reproducible measurements](https://github.com/ocop0909/ahsare/tree/field-preview-1/bench/field) · [Türkçe rapor](https://github.com/ocop0909/ahsare/blob/field-preview-1/bench/field/README_TR.md)

## English

Extract the ZIP. On Linux and macOS use `chmod +x ahsare` if needed. Run `node demo.mjs en` with Node.js 20+ for an offline check in a temporary directory. The CLI itself runs without Node. On Windows the binary is `ahsare.exe`.

Both functions in the demo contain the same line. We supply the approved result. Ahsare emits a short edit including just enough preceding context to locate the second copy. The demo checks the original file, applies the change, compares every byte, undoes it and checks again.

In a disposable copy of your own project, use these Bash commands. Keep the approved replacement in a separate file. Review the printed payload before applying it to the unchanged original. The first two commands only read the source.

```sh
./ahsare look --bytes 4000 --issue src/cart.py < issue.txt
./ahsare edit --pack src/cart.py < approved.py > change.txt
cat change.txt
# After review
./ahsare edit < change.txt
./ahsare undo
```

This preview supports small equal-line-count replacements in UTF-8 files. The changed span and the preceding context are each limited to 32 lines. Keep files under 4 MiB and 200,000 lines. A successful pack checks the resulting bytes in memory. It does not lock the source or validate intent. A payload includes original text and can contain secrets. Never share it without review. The published token counts cover patch contents only.

## Türkçe

ZIP dosyasını açın. Linux veya macOS’ta gerekirse `chmod +x ahsare` çalıştırın. Node.js 20+ ile `node demo.mjs tr` komutu denemeyi geçici bir klasörde çevrimdışı çalıştırır. Ahsare komutları tek başına çalışır. Windows dosyasının adı `ahsare.exe`.

Örnekte aynı satır iki fonksiyonda geçer. Onaylı sonuç baştan verilir. Ahsare ikinci kopyayı ayırt etmek için gereken önceki satırları kısa komuta ekler. Deneme ilk dosyayı kontrol eder, değişikliği uygular, her baytı karşılaştırır, işlemi geri alır ve yeniden kontrol eder.

Yukarıdaki Bash komutlarını kendi projenizin deneme kopyasında kullanabilirsiniz. Onaylanan sürümü ayrı bir dosyada tutun. İlk iki komut kaynak dosyayı yalnızca okur. Uygulamadan önce change.txt içeriğini inceleyin ve asıl dosyanın bu arada değişmediğini doğrulayın.

Bu ön sürüm UTF-8 dosyalarda satır sayısını koruyan küçük değişiklikleri destekler. Değişen bölüm ve önceki bağlam ayrı ayrı en fazla 32 satırdır. Dosyalar 4 MiB ve 200.000 satırı aşmamalı. Komut oluşturulurken sonuç bellekte bayt bayt denetlenir. Dosya kilitlenmez ve değişikliğin amaca uygunluğu sınanmaz. Komut özgün kod ve gizli bilgi içerebilir. İncelemeden paylaşmayın. Yayımlanan token ölçümü yalnızca yama içeriğini kapsar.
