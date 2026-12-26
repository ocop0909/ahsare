# Dört açık Humanize hatası

[English](README.md) · [Deney planı](PROTOCOL.md) · [Ham sayılar](results/summary.json) · [Ayrı yamalar](reviewed/)

26 Aralık 2026’da açık olan dört kaydı [Humanize ana dalında](https://github.com/python-humanize/humanize/tree/5455ef847853c62582bcb03092e85b042ab45ad8) sınadık. Projenin 909 testi geçti, ikisi atlandı. Dört şikâyetin dördünü de o sürümde yeniden ürettik. Kayıtları elle seçtik. Sınama tek bir Python kütüphanesinde, GitHub’ın Linux ortamında yapıldı. Kod üretim ortamına alınmadı.

## Model sınaması

Bu dört kayıtta kısa görünümle toplam **%22,1 daha az model tokenı** kullanıldı. Tam görünümde 14.468 girdi ve 546 çıktı, Ahsare ile 11.238 girdi ve 465 çıktı tokenı sayıldı. Bu sonuç başarılı bir düzeltmenin maliyetini veya farklı projelerdeki kazancı göstermiyor.

| Kayıt | Tam görünüm (token) | Deneme | Başarı | Ahsare (token) | Deneme | Başarı |
|---|---:|---:|---:|---:|---:|---:|
| [#602](https://github.com/python-humanize/humanize/issues/602) | 2.250 | 2 | 0 | 600 | 1 | 0 |
| [#578](https://github.com/python-humanize/humanize/issues/578) | 4.083 | 2 | 0 | 2.175 | 2 | 0 |
| [#566](https://github.com/python-humanize/humanize/issues/566) | 2.661 | 2 | 0 | 1.551 | 2 | 0 |
| [#524](https://github.com/python-humanize/humanize/issues/524) | 6.020 | 1 | 1 | 7.377 | 2 | 0 |
| **Toplam** | **15.014** | 7 | 1 | **11.703** | 7 | 0 |

Yedi denemenin beşinde kısa görünümle üretilen kod sözdizimi veya girinti denetiminde elendi. 566 ve 524 numaralı kayıtlarda ikinci deneme ilk yanıtı aynen tekrarladı.

Model, kaydın başlığını ve asıl şikâyeti okudu. Kullanıcının verdiği örnekler ve varsa kendi teşhisi metinde kaldı. Yorumlar, bağlantılardaki çözümler, geri bildirim için kullandığımız test kodu ve ek testler modele gösterilmedi. Girdinin nerede kesildiği ve özeti [kayıt listesinde](issues.json). Metin değişirse aynı deneyi sessizce başka bir istemle sürdürmek yerine program durur.

Aynı Qwen2.5-Coder-7B-Instruct Q4_K_M modeli iki koşulda da raporda adı geçen fonksiyonları aldı. Python kaynaktan fonksiyonları ve açıklama satırlarını belirledi. Tam görünümde fonksiyonlar olduğu gibi gösterildi. [Ahsare programı](../../examples/ai/issue_context.ahs) isimleri eşleştirdi, özgün satır numaralarını koruyarak açıklama metinlerini, boş satırları ve tam satır yorumlarını ayıkladı. Model her iki koşulda da aynı JSON biçiminde öneri verdi. Tam görünümde öneri doğrudan geçici kopyaya yazıldı. Ahsare koşulunda ilk saha ön sürümünün `edit --pack` ve `edit` komutları kullanıldı. O sürüm satır sayısını değiştiren yamaları reddeder. Dolayısıyla koşullar bağlam miktarı ve düzenleme aracı bakımından farklıdır.

İlk öneri elendiğinde yalnız hatanın genel türüyle bir kez daha denendi. Örneği geçen ilk öneri seçildi. Ayrı sınır kontrolleri ve 909 proje testi daha sonra çalıştı. Token sayıları model sunucusunun tüm isteklerde bildirdiği girdi ve çıktıyı içeriyor. Altyapı, geliştirme ve aşağıdaki ayrı Codex çalışması kapsam dışı.

[602 numaralı kayıtta](https://github.com/python-humanize/humanize/issues/602) kısa bağlamla üretilen `int(float(value))` düzeltmesi şikâyetteki örneği ve 909 proje testini geçti. Ancak `-12e-1` gibi bir değerin kesirli bölümünü kaybetti. Otomatik başarı saymadık.

[524 numaralı kayıtta](https://github.com/python-humanize/humanize/issues/524) tam görünümle üretilen yama örnekten, sınır kontrollerinden ve proje testlerinden geçti. Öneri tek satırı çok satırlı bir blokla değiştirdiği için [işlevin bir kısmını yineledi](results/524-plain.json). İncelemeden uygulamayın. Kısa görünümde iki deneme de sözdizimi veya girinti denetiminde elendi. Modelin iki yanıtının özeti aynıydı. Bu görevde kısa görünüm 7.377 token, tam görünüm 6.020 token kullandı. Başarı, testlerden geçmek anlamına geliyor.

Temiz kopyadaki tekrar yalnız ilk örneği geçen iki öneriyi sınadı. Ayrı hazırlanan birer yeni test de eklendi. [Tekrar kaydı](results/replay.jsonl) bu ek denetimi gösterir. İnsan eliyle seçilen dört rapordaki sonuçlar bağımsız kullanıcı kabulü anlamına gelmez.

## Ayrı Codex düzeltmeleri

Codex dört yamayı ve hata tekrarı testlerini ayrıca yazdı. İlk denemede aracın satır sayısı kısıtı ekleme işlemini engelledi. Ahsare’ye [sınırlı ekleme, silme ve değiştirme](../../docs/AGENT_EDITING.md) desteği ekledik. Kaynak değişikliklerini bu yeni sürümle tek tek ve birlikte uyguladık. Yeni testleri önce değişmemiş kaynağa ekleyince dördü de başarısız oldu. Dört düzeltmeyle 913 test geçti, ikisi atlandı. 16 örnek ve 36 ek kontrol de geçti. Bu yamalar model ölçümüne dahil edilmedi. Humanize deposuna gönderilmedi.

- [#602](https://github.com/python-humanize/humanize/issues/602) · [`intcomma`](reviewed/602.patch)
- [#578](https://github.com/python-humanize/humanize/issues/578) · [`metric`](reviewed/578.patch)
- [#566](https://github.com/python-humanize/humanize/issues/566) · [`naturalsize`](reviewed/566.patch)
- [#524](https://github.com/python-humanize/humanize/issues/524) · [`naturaltime` / `precisedelta`](reviewed/524.patch)

## Doğrulama

Arşivlenen kayıtları depo kökünde Python 3.12 ile denetleyin. Bu komutlar modeli yeniden çağırmaz.

```sh
python3 -B bench/live/test_live.py
python3 -B bench/live/report.py > /tmp/ahsare-live.json
diff -u bench/live/results/summary.json /tmp/ahsare-live.json
```

[GitHub Actions](../../.github/workflows/live.yml) · [Control / Başlangıç](https://github.com/ocop0909/ahsare/actions/runs/51960121686) · [Paired / Model](https://github.com/ocop0909/ahsare/actions/runs/51960339400) · [Initial failure / İlk hata](https://github.com/ocop0909/ahsare/actions/runs/51960550443) · [Review / Düzeltmeler](https://github.com/ocop0909/ahsare/actions/runs/51961065674) · [Replay / Tekrar](https://github.com/ocop0909/ahsare/actions/runs/51962125456)
