# Ahsare 0.4: machine code from Cranelift 0.139

> **Türkçe özet:** Ahsare'nin makine kodunu üreten kütüphane (Cranelift) bir yıllık geriden en yeni sürümüne (0.116 → 0.139) taşındı.
> - **Yapılan.** Beş Cranelift parçası birlikte yükseltildi (tek tek gelen otomatik yükseltme önerileri bu yüzden hep kırmızıydı) ve değişen arayüzlere uyuldu. Programların davranışı değişmedi.
> - **Ölçülen.** Sayılarla dönen döngülerde yeni kod üreticisi daha iyi kod çıkarıyor: collatz 54 ms'den 36 ms'ye, grid 33'ten 25'e, sumloop 18'den 15'e; bubble, sieve ve fill/table %15-18 hızlı. İşlemci talimatı collatz'da 675 milyondan 450 milyona, sumloop'ta 211'den 132'ye. Diğer programlar aynı.
> - **Sınır.** Kaynaktan derlemek için artık Rust 1.98 veya yenisi gerekiyor; Linux'ta çalıştırılabilir dosya yaklaşık 3,7 MB büyüdü.

Not released yet: in `main` after 0.4.0-alpha.13.

## Why

The JIT (`jit.rs`, `vmjit_cg.rs`, `stack.rs`) was pinned to Cranelift 0.116.1, a year old. Dependabot opened one pull request per Cranelift crate (#158, #159, #161, #165, #166); the five crates must move together, so every one of them failed to build.

## How

The five crates are pinned to `=0.139.0` together. The API changes followed:

- `MemFlags` is now an index into the function's set of flags; loads and stores take `MemFlagsData` (`trusted()` in both files gives `MemFlagsData::trusted()`, which the builder interns).
- `FunctionBuilder::declare_var(ty)` makes the variable and returns it (variables were numbered by hand in the same order).
- `jump`/`brif` take `BlockArg`s: each value passed is `value.into()`.
- `FunctionBuilder::finalize` takes the target's `TargetFrontendConfig`.
- `Module::define_function_bytes` takes `ModuleReloc`s and an alignment, worked out as `cranelift-jit` does for its own functions (`stack.rs`).
- `*_imm` became `*_imm_s`: the signed immediate, as before (only 64-bit and smaller values are used, where both extensions agree).

Cranelift 0.139 needs Rust 1.98 (CI builds with stable).

## Measured

Two builds of main 47eda7e with Rust 1.101, before and after:

| program | instructions before | after | wall ms before | after |
|---|---|---|---|---|
| loops/collatz | 674.6M | 450.3M | 54.2 | 35.7 |
| loops/sumloop | 210.9M | 131.6M | 17.8 | 14.7 |
| loops/mandel | 80.2M | 73.7M | 15.3 | 15.3 |
| loops/matmul | 285.2M | 267.6M | 31.0 | 31.0 |
| pyspeed/keys | 523.8M | 525.8M | | |

Survey of 305 bench programs (median of 3, two builds interleaved): the same output everywhere; parallel/grid 33.4 → 24.5 ms, loops/bubble 22.5 → 19.2, loops/sieve 36.5 → 31.7, fill/table 48.2 → 40.7. Wall times on the cloud machine swing by ±10–40% between runs; the few programs that came out slower in one run (objects, try_loop) had the same or fewer instructions and changed places on a second run.

## Checked

With and without machine code, by the new build: 3,708 edge programs, 1,000 generated programs, 1,500 comprehension and 600 method programs (old against new), 4,000 generated try/raise programs with machine code from the first pass: no difference. Library tests 798 passed; clippy and the web build clean with `-D warnings`.
