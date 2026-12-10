# Ahsare & Ahsare Studio (v1.3.0 — Living World Edition)

**Ahsare**, metin editörü paradigmasını geride bırakan **Living World (Doğrudan Manipülasyon + X-Ray Kartlar + Örnekten Öğrenen Sistem + Çoklu Gelecek Şeridi)** ortamına sahip; aynı zamanda altında Türkçe/İngilizce serbest dil, ikili `.ahsr` BLAKE3 AST, `<1 ms` Cranelift JIT, SMT kanıtlayıcı, LLVM/Wasm derleyici ve şifreli P2P ağı çalıştıran **23 crate'lik** bütünleşik yazılım geliştirme ekosistemidir.

## v1.3.0 Yenilikleri: Metinsiz "Canlı Dünya" Ortamı
- **Sürüklenebilir Canlı Nesne Kartları & Akan Kablolar (`living_world.rs`):** Düğmelere basıldığında Bezier veri akışı kablolarından canlı enerji darbeleri akar ve **Canlı Kasa** anında güncellenir; sol/sağ kod editörü zorunlu değildir.
- **Ters Çevrilebilir (X-Ray) Örnekten Öğrenme Kartı (`crates/ahsare-pbe`):** `if`/`for` yazmak yerine karta yalnızca 2 somut örnek verirsin (`100 -> 90`, `200 -> 180` veya `40 -> 40`, `100 -> 90`); sistem kuralı anında türetir, BLAKE3 AST hash'ine indirger ve canlı uygular.
- **Fiziksel Değişmez Kalkanı (Invariant Shield):** `Kasa >= 0 USD` kuralı geçersiz işlemleri çalışma anında fiziksel olarak reddeder.
- **Çoklu Zaman & Gelecek Şeridi (Multi-Timeline):** Üstte geçmiş anlara tek tıkla geri dön, altta 3 paralel geleceğin hedefe ulaşıp ulaşmadığını canlı gör; istersen **`🦴 Kod Röntgeni`** veya **`✍️ Kod Editörü`** ile arkasındaki koda bak.

## Çalıştırma ve Test
```bash
# Tüm 23-crate workspace testleri
cargo test --workspace

# Stüdyo uçtan uca headless doğrulama (23 crate)
cargo run --release -p ahsare-studio -- --headless-check

# Canlı Dünya Ahsare Studio v1.3.0'ı başlat
cargo run --release -p ahsare-studio

# Veya örnek Türkçe uygulamayı tarayıcıda canlı aç
cargo run --release -p ahsare-cli -- serve examples/kafe_siparis.ahs --port 8080
```
