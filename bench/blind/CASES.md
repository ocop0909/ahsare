# All screened changes · Taranan tüm değişiklikler

[English](README.md) · [Türkçe](README_TR.md)

F and L are the ranks of the first row in the right file and the changed line. Tokens include every baseline model retry. The final nine tasks use new projects. The exception follow-up only covers the first 21.

F, doğru dosyadan gelen ilk satırın sırası. L, değişen satırın sırası. Token sayısı karşılaştırma modelinin tüm tekrarlarını içerir. Son dokuz görev farklı projelerdendir. İstisna deneyi yalnızca ilk 21 kaydı kapsar.

| Code / Kod | English | Türkçe |
|---|---|---|
| OK | Reproduced and verified control | Doğrulanan hata ve kontrol |
| REF | Unusable reference, costs retained | Özgün çözüm ortamda doğrulanamadı, maliyet dahil |
| CFG | Test configuration only | Yalnızca test ayarı |
| NO | No reproducible red test | Testle hata üretilemedi |
| TRACE | No usable production trace | Kullanılabilir kaynak izi yok |
| E | Same file bytes and suite counts as upstream | Özgün dosya ve test sayıları birebir |
| K | Exact after seeing fix | Çözüm görüldükten sonra birebir |
| D+ / D− | Same / different outcomes on additional inputs | Ek girdilerde aynı / farklı sonuç |
| S | Suite only | Yalnızca test takımı geçti |
| X / 0 / – | No accepted result / no proposal / outside scope | Kabul yok / öneri yok / kapsam dışı |

| Project | Fix | Control | F | L | Qwen | Tokens | Rules | Context | Exception |
|---|---|---|---:|---:|---|---:|---|---|---|
| networkx | [7e8665b](https://github.com/networkx/networkx/commit/7e8665b75fca2cfa4450d6231da67d49244d8003) | NO | – | – | – | – | – | – | – |
| networkx | [7c8d9f6](https://github.com/networkx/networkx/commit/7c8d9f6cc1ca28f56f0d48f84e092ae34d2e28f3) | NO | – | – | – | – | – | – | – |
| networkx | [50d0e03](https://github.com/networkx/networkx/commit/50d0e03e1252cdb8da491c820286f228bff265f3) | CFG | – | – | – | – | – | – | – |
| networkx | [d9e78f8](https://github.com/networkx/networkx/commit/d9e78f835a8182760835c059925c9acfded75eec) | NO | – | – | – | – | – | – | – |
| networkx | [ff4b3c3](https://github.com/networkx/networkx/commit/ff4b3c3948e6b616ce67916f6dc2b5de6583d0d2) | NO | – | – | – | – | – | – | – |
| networkx | [0989e06](https://github.com/networkx/networkx/commit/0989e064614d01b16ff8e14e1b0e9079d6960aca) | OK | 1 | 8 | X | 2786 | D− | K | 0 |
| networkx | [fbd96ec](https://github.com/networkx/networkx/commit/fbd96ecfb58b39d0265c6011504a00f1534eb727) | OK | 1 | – | X | 2554 | X | X | E |
| networkx | [9ec62ab](https://github.com/networkx/networkx/commit/9ec62ab39e6f6a0eccda291b7eadaf3934eae727) | NO | – | – | – | – | – | – | – |
| networkx | [489a9d5](https://github.com/networkx/networkx/commit/489a9d5427406a0892e3693fd949b4eb654f9d61) | OK | 2 | 13 | X | 2925 | X | X | 0 |
| networkx | [b7816af](https://github.com/networkx/networkx/commit/b7816afaf560542cb0892bbabfab1c343b6f9936) | OK | 10 | 120 | X | 2859 | X | X | 0 |
| packaging | [6da1c50](https://github.com/pypa/packaging/commit/6da1c50d1354284da3b1cfe3ba6cf495162421ee) | OK | 2 | 2 | X | 2523 | X | X | 0 |
| packaging | [258202e](https://github.com/pypa/packaging/commit/258202ed7f796bdb8a65252a66c3fbd3e69e97f6) | OK | 1 | – | X | 453 | X | D+ | 0 |
| packaging | [cf2cbe2](https://github.com/pypa/packaging/commit/cf2cbe2aec28f87c6228a6fb136c27931c9af407) | OK | 1 | 7 | X | 2797 | X | X | 0 |
| packaging | [57a6a7f](https://github.com/pypa/packaging/commit/57a6a7ff661930a8b0dde55663947b80cf3c196a) | NO | – | – | – | – | – | – | – |
| packaging | [a2b3e34](https://github.com/pypa/packaging/commit/a2b3e346b03c0446df2ab8e7f9c997d65495dc6d) | OK | 1 | 1 | X | 1825 | X | X | 0 |
| packaging | [7013a60](https://github.com/pypa/packaging/commit/7013a6048fe13f5c937de33179763100a57d7658) | REF | 1 | 19 | X | 2843 | X | X | 0 |
| packaging | [e7ce051](https://github.com/pypa/packaging/commit/e7ce051e9191c461e0a536a84c4d66a87518de66) | REF | 1 | – | X | 2948 | X | X | 0 |
| packaging | [c5f1db9](https://github.com/pypa/packaging/commit/c5f1db976c89074e5f18f15b04cfa21132161a73) | REF | 1 | 14 | X | 2409 | X | X | 0 |
| more-itertools | [7de169f](https://github.com/more-itertools/more-itertools/commit/7de169f7ad39eb1f95f8358225476e6f1a59d3d7) | OK | 1 | 4 | X | 995 | X | D− | 0 |
| more-itertools | [5049304](https://github.com/more-itertools/more-itertools/commit/5049304bdc8fe0049dcd520d163d107367cf5329) | NO | – | – | – | – | – | – | – |
| more-itertools | [76f51e4](https://github.com/more-itertools/more-itertools/commit/76f51e4f11c9ff99ed080ca536fbd4735bbfae3f) | OK | 1 | 1 | X | 731 | X | 0 | 0 |
| click | [0be2bd3](https://github.com/pallets/click/commit/0be2bd385064053bb75f92db317de128db729d52) | OK | 45 | 62 | X | 2919 | X | X | – |
| click | [b0538df](https://github.com/pallets/click/commit/b0538dffe889ff5d03934927c31a9b71e5129848) | NO | – | – | – | – | – | – | – |
| click | [4262661](https://github.com/pallets/click/commit/4262661a0fffabe3803f1bd876b19244f587dafa) | REF | 1 | 117 | X | 2633 | X | X | – |
| attrs | [3b0378d](https://github.com/python-attrs/attrs/commit/3b0378dd66d33ebddb52be85b8c4aac6a914b1a2) | OK | 1 | 171 | X | 2917 | X | X | – |
| attrs | [1c962d1](https://github.com/python-attrs/attrs/commit/1c962d15a743a3c18401f0c788f0fd0cb3d9acf8) | OK | 1 | 1 | X | 2521 | X | X | – |
| attrs | [13105a6](https://github.com/python-attrs/attrs/commit/13105a64f2de2e257a537ad20c06ffdd1c9d7f94) | OK | 1 | 111 | X | 2516 | X | X | – |
| attrs | [a08bfb9](https://github.com/python-attrs/attrs/commit/a08bfb90ef5104675d96b427858063a638774484) | TRACE | – | – | – | – | – | – | – |
| jinja | [139c3ee](https://github.com/pallets/jinja/commit/139c3eee816ce24fdf94fc7f26a05a6623fb9831) | REF | 34 | – | X | 3065 | X | X | – |
| jinja | [8ab9db2](https://github.com/pallets/jinja/commit/8ab9db26f36a976212debd02a7a46265fa6dd1c1) | NO | – | – | – | – | – | – | – |
