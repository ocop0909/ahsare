# Ahsare v2.0.0 — AI-First, Token-Minimal, Bare-Metal Radical Matrix Language

**Ahsare v2.0**, yapay zekâların kendi kendini ve yüksek performanslı yapay zekâ çekirdeklerini yazması için tasarlanmış; **%92.91 token tasarrufu** sağlayan, **16.00x daha az RAM** kullanan 1.58-bit çarpmasız (`t158`), 2:4 sıfır atlayan (`sp24`), düşük dereceli (`lr`) ve L1-tiled sıfır-heap kaynaştırılmış (`@bare @noalloc @tile(64)`) matris motorunu doğrudan **`-O3 -march=native`** donanım makine koduna derleyen **26 crate'lik** bütünleşik dil ve stüdyo ekosistemidir.

## 3 Satırda Sıfır-Katmanlı Transformer FFN Çekirdeği
```ahsare
@bare @noalloc @tile(64)
fn ffn[B,D,H](x:f16[B,D], w1:t158[D,H], w2:t158[H,D]) -> f16[B,D]:
    rms(x) |> (w1 ⊕ silu) |> w2
```
- **Sembolik Şekil Kanıtı (`ahsare-ai-dsl`):** `[B,D] -> rms -> [B,D] -> w1[D,H] -> [B,H] -> silu -> [B,H] -> w2[H,D] -> [B,D]` zinciri derleme anında kanıtlanır; boyut uyuşmazlığı anında reddedilir.
- **Radikal Matris Motoru (`crates/ahsare-matrix`):**
  - `BitMat158` (`t158`): 4 ağırlık = 1 bayt, **16x RAM düşüşü**, iç döngüde sıfır kayan nokta çarpımı (yalnızca `ADD`/`SUB`).
  - `SparseZeroSkipMat` (`sp24`): 2:4 yapısal seyreklikle sıfır ağırlıkları ve sıfır aktivasyonları atlar.
  - `LowRankMat` (`lr`): $U \cdot V$ faktörleşmesiyle bellek ve işlem yükünü kökten düşürür.
  - `FusedFfnKernel`: Ara `[B, H]` tensörünü RAM'e yazmadan L1 önbellek dilimleri içinde kaynaştırır.

## Gerçek Donanım Ölçümleri (`./target/release/ahsare bench` — `batch=8, dim=256, hidden=512, rank=32`)
| Metrik / Yöntem | Ölçülen Gerçek Sonuç |
| :--- | :--- |
| **LLM Token Tasarrufu (vs PyTorch/CUDA)** | `945` token -> `67` token (**%92.91 tasarruf**) |
| **Dense `f32` Baseline Bellek** | `1,048,576` bayt |
| **1.58-bit `BitMat158` Bellek** | `65,544` bayt (**16.00x RAM düşüşü**) |
| **Low-Rank (`rank=32`) Bellek** | `196,608` bayt (**5.33x RAM düşüşü**) |
| **Dense Matmul (100 iter)** | `16,483 µs` |
| **Low-Rank Matmul (`U·V`, 100 iter)** | **`3,737 µs`** (**4.41x daha hızlı**) |
| **Bare-Metal C99 (`clang -O3 -march=native`)** | **`947 µs`** (İkili boyut: `28,784` bayt) |

## Çalıştırma ve Test
```bash
# Tüm 26-crate workspace testleri
cargo test --workspace

# Gerçek CPU Token / RAM / Hız kıyaslaması
cargo run --release -p ahsare-cli -- bench

# AI-DSL çekirdeğini şekil kanıtıyla doğrula
cargo run --release -p ahsare-cli -- ai-check ...

# Ahsare Studio v2.0'ı başlat (⚡ AI Bare-Metal + ✨ Canlı Dünya + ✍️ Kod + 🔧 Lab)
cargo run --release -p ahsare-studio
```
