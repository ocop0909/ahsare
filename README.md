# Ahsare & Ahsare Studio (v0.2)

**Ahsare**, kaynak kodun düz metin yerine De Bruijn kanonikleştirilmiş BLAKE3 ikili AST (`.ahsr`) olarak **Ahsare Studio** içinde yazıldığı; aynı zamanda Türkçe (`işlev`, `eğer`, `eşzamanlı`, `ekran`, `rota`, `yetki`, `gizli`) ve İngilizce (`fn`, `if`, `sync var`, `view`, `route`, `uses`, `secret`) sözdizimini doğrudan yazıp canlı çalıştırabilen, çerçevesiz (framework-less), yetenek-güvenli ve otonom programlama dili ekosistemidir.

## Crate Mimarisi (16 Modüler Crate)
- `crates/ahsare-ast`: İkili Merkle-DAG AST (`.ahsr`), De Bruijn alfa-eşdeğer BLAKE3 hashleme, fiziksel boyut vektörü (`DimVec`) ve yetenek maskesi (`CapabilityMask`).
- `crates/ahsare-store`: İçerik adreslemeli `.ahsr` depo (`AhsareVault`), TR/EN `NameIndex`, LWW `AstCrdtLog` ve `RevocationLedger`.
- `crates/ahsare-types`: Çift yönlü tip denetleyici (`DimVec` boyut analizi, geçişli `uses` yetenek denetimi, `secret<T>` IFC sabit-zamanlılık/sızıntı yasağı, lineer `qubit` kopyalanamazlık).
- `crates/ahsare-jit`: `<5 ms` hedefli Cranelift JIT derleyici ve atomik sıfır-kesintili `AtomicDispatchTable` canlı hot-patching.
- `crates/ahsare-projection`: Aynı ikili AST'yi anlık İngilizce/Türkçe Temiz Kod, Mermaid Düğüm Grafı ve salt-okunur Semantik Diff'e yansıtan projeksiyon motoru.
- `crates/ahsare-runtime`: CoW `TimeTravelLog`, otonom `ImmuneSupervisor`, epoch compaction & RLS destekli `DeltaCrdtMap` ve canlı `SchemaMigrator`.
- `crates/ahsare-contracts`: `100 ms` zaman bütçeli `ContractVerifier` (+ property fuzzing düşüşü), `@realtime` `WcetAnalyzer` ve `QuantumSimulator`.
- `crates/ahsare-codegen`: C89/POSIX, WebAssembly Text (`.wat`), OpenQASM 3.0 ve enerji maliyet (`pJ`) tahmincisi.
- `crates/ahsare-mlir`: MLIR diyalektleri (`ahsare.core/secret/tensor/quantum`), LLVM IR (`.ll`) üretimi, ters-mod otomatik türev (`autodiff_mse_linear`) ve `clang` ile bağımsız yerel ikili derleme.
- `crates/ahsare-polyglot`: `import foreign` dış ekosistem köprüsü (C/C++/Rust/Python/npm/JVM/.NET/Swift/Go) ve `uses` yetenek kafesi (`PolyglotSandbox`).
- `crates/ahsare-cegis`: Türkçe/İngilizce `intent` doğal dil sentezleyicisi ve karşı-örnek eleyen kanıtlı `CegisSynthesizer`.
- `crates/ahsare-mesh`: Yerleşik LINQ `QueryEngine`, `RouteTable` ve Bizans-düğüm karantinalı `PlanetaryMesh`.
- `crates/ahsare-lang`: İki dilli (TR/EN) Lexer, Parser, birim/gizlilik/yetenek denetleyicisi, durum koruyan `hot_reload_source`, canlı `view` UI ve `route` HTTP yönlendirme motoru.
- `crates/ahsare-net`: Gerçek OS TCP üzerinde çalışan `AhsareHttpServer` (HTTP/1.1), BLAKE3 bütünlüklü disk `AhsareKvStore` ve gerçek TCP soket `CrdtPeerSync`.
- `crates/ahsare-packager`: Tek dosya çevrimdışı `index.html` Web uygulaması, bağımsız yerel ikili ve `.ahsr` paketleyici.
- `crates/ahsare-studio`: Aydınlık/Karanlık temalı, **1. Serbest Kod & Canlı Uygulama** + 4 rehberli senaryolu `eframe` + `wgpu` tabanlı **120 FPS Ahsare Studio** Live IDE.

Detaylı teknik spesifikasyon için: [docs/SPECIFICATION.md](docs/SPECIFICATION.md)

## Çalıştırma ve Test
```bash
# Tüm 16-crate workspace testleri
cargo test --workspace

# Stüdyo uçtan uca headless doğrulama
cargo run -p ahsare-studio -- --headless-check

# 120 FPS wgpu Ahsare Studio Live IDE'yi başlat
cargo run --release -p ahsare-studio
```
