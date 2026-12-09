# Ahsare & Ahsare Studio

**Ahsare**, kaynak kodun düz metin yerine De Bruijn kanonikleştirilmiş BLAKE3 ikili AST (`.ahsr`) olarak **Ahsare Studio** içinde yazıldığı; ancak çıktıları tüm donanım ve işletim sistemlerinde yerel hızda çalışan yeni nesil, çerçevesiz (framework-less), yetenek-güvenli ve otonom programlama dili ekosistemidir.

## Crate Mimarisi (9 Modüler Crate)
- `crates/ahsare-ast`: İkili Merkle-DAG AST (`.ahsr`), De Bruijn alfa-eşdeğer BLAKE3 hashleme, fiziksel boyut vektörü (`DimVec`) ve yetenek maskesi (`CapabilityMask`).
- `crates/ahsare-store`: İçerik adreslemeli `.ahsr` depo (`AhsareVault`), TR/EN `NameIndex`, LWW `AstCrdtLog` ve `RevocationLedger`.
- `crates/ahsare-types`: Çift yönlü tip denetleyici (`DimVec` boyut analizi, geçişli `uses` yetenek denetimi, `secret<T>` IFC sabit-zamanlılık/sızıntı yasağı, lineer `qubit` kopyalanamazlık).
- `crates/ahsare-jit`: `<5 ms` hedefli Cranelift JIT derleyici ve atomik sıfır-kesintili `AtomicDispatchTable` canlı hot-patching.
- `crates/ahsare-projection`: Aynı ikili AST'yi anlık İngilizce/Türkçe Temiz Kod, Mermaid Düğüm Grafı ve salt-okunur Semantik Diff'e yansıtan projeksiyon motoru.
- `crates/ahsare-runtime`: CoW `TimeTravelLog`, otonom `ImmuneSupervisor`, epoch compaction & RLS destekli `DeltaCrdtMap` ve canlı `SchemaMigrator`.
- `crates/ahsare-contracts`: `100 ms` zaman bütçeli `ContractVerifier` (+ property fuzzing düşüşü), `@realtime` `WcetAnalyzer` ve `QuantumSimulator`.
- `crates/ahsare-codegen`: C89/POSIX, WebAssembly Text (`.wat`), OpenQASM 3.0 ve enerji maliyet (`pJ`) tahmincisi.
- `crates/ahsare-studio`: `eframe` + `wgpu` tabanlı tek çalıştırılabilir **120 FPS Ahsare Studio** masaüstü uygulaması (Projeksiyonlu AST Editörü + Stateful Live-Canvas + Time-Travel + Self-Healing + Kuantum/Enerji Telemetrisi).

Detaylı teknik spesifikasyon için: [docs/SPECIFICATION.md](docs/SPECIFICATION.md)

## Çalıştırma ve Test
```bash
# Tüm workspace testleri
cargo test --workspace

# Stüdyo uçtan uca headless doğrulama
cargo run -p ahsare-studio -- --headless-check

# 120 FPS wgpu Ahsare Studio masaüstü arayüzünü başlat
cargo run --release -p ahsare-studio
```
