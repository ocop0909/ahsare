# Ahsare & Ahsare Studio

**Ahsare**, kaynak kodun düz metin yerine De Bruijn kanonikleştirilmiş BLAKE3 ikili AST (`.ahsr`) olarak **Ahsare Studio** içinde yazıldığı; ancak çıktıları tüm donanım ve işletim sistemlerinde yerel hızda çalışan yeni nesil, çerçevesiz (framework-less), yetenek-güvenli ve otonom programlama dili ekosistemidir.

## Crate Mimarisi (Faz 0 + Faz 1a)
- `crates/ahsare-ast`: İkili Merkle-DAG AST (`.ahsr`), De Bruijn alfa-eşdeğer BLAKE3 hashleme, fiziksel boyut vektörü (`DimVec`) ve yetenek maskesi (`CapabilityMask`).
- `crates/ahsare-store`: İçerik adreslemeli `.ahsr` depo (`AhsareVault`), TR/EN `NameIndex`, LWW `AstCrdtLog` ve `RevocationLedger`.
- `crates/ahsare-types`: Çift yönlü tip denetleyici (`DimVec` boyut analizi, geçişli `uses` yetenek denetimi, `secret<T>` IFC sabit-zamanlılık/sızıntı yasağı, lineer `qubit` kopyalanamazlık).
- `crates/ahsare-jit`: `<5 ms` hedefli Cranelift JIT derleyici ve atomik sıfır-kesintili `AtomicDispatchTable` canlı hot-patching.
- `crates/ahsare-projection`: Aynı ikili AST'yi anlık İngilizce/Türkçe Temiz Kod, Mermaid Düğüm Grafı ve salt-okunur Semantik Diff'e yansıtan projeksiyon motoru.

Detaylı teknik spesifikasyon için: [docs/SPECIFICATION.md](docs/SPECIFICATION.md)

## Geliştirme ve Test
```bash
cargo test --workspace
```
