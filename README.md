# Ahsare & Ahsare Studio (v1.0.0)

**Ahsare**, kaynak kodun düz metin yerine De Bruijn kanonikleştirilmiş BLAKE3 ikili AST (`.ahsr`) olarak **Ahsare Studio** içinde yazıldığı; Türkçe (`işlev`, `yapı`, `eğer`, `için`, `döngü`, `eşzamanlı`, `ekran`, `rota`, `yetki`, `gizli`) ve İngilizce (`fn`, `model`, `if`, `for`, `while`, `sync var`, `view`, `route`, `uses`, `secret`) sözdizimini doğrudan yazıp canlı çalıştırabilen, çerçevesiz (framework-less), yetenek-güvenli, SMT kanıtlı ve otonom programlama dili ekosistemidir.

## Crate Mimarisi (22 Modüler Crate)

### Çekirdek Dil, Tip & Güvenlik Katmanı
- `crates/ahsare-ast`: İkili Merkle-DAG AST (`.ahsr`), De Bruijn alfa-eşdeğer BLAKE3 hashleme, fiziksel boyut vektörü (`DimVec`) ve yetenek maskesi (`CapabilityMask`).
- `crates/ahsare-store`: İçerik adreslemeli `.ahsr` depo (`AhsareVault`), TR/EN `NameIndex`, LWW `AstCrdtLog` ve `RevocationLedger`.
- `crates/ahsare-types`: Çift yönlü tip denetleyici (`DimVec` boyut analizi, geçişli `uses` yetenek denetimi, `secret<T>` IFC sabit-zamanlılık/sızıntı yasağı, lineer `qubit` kopyalanamazlık).
- `crates/ahsare-lang`: İki dilli (TR/EN) Lexer, Parser, `model`/`yapı`, `List`/`Map`, `for`/`için`, `json_encode`/`json_decode`, `table_*`, `uses FileSystem` dosya erişimi, durum koruyan `hot_reload_source`, canlı `view` UI ve `route` motoru.
- `crates/ahsare-workspace`: Çok dosyalı `import`/`içe_aktar` çözümleyici, BLAKE3 `ahsare.lock` doğrulama, `RevocationLedger` denetimi ve `run_project_tests` test çalıştırıcısı.

### Kanıt, AI-CEGIS & Kuantum Katmanı
- `crates/ahsare-smt`: Saf Rust `BigInt`/`BigRational` + Simplex LP + Branch-and-Bound lineer tam sayı/boolean SMT çözücü (`check_sat`, `prove_implication`).
- `crates/ahsare-contracts`: `100 ms` zaman bütçeli `ContractVerifier` (+ fuzzing düşüşü), `@realtime` `WcetAnalyzer` ve `QuantumSimulator`.
- `crates/ahsare-cegis`: Türkçe/İngilizce `intent` doğal dil sentezleyicisi ve karşı-örnek eleyen kanıtlı `CegisSynthesizer`.

### Derleme, JIT & Evrensel Hedefler
- `crates/ahsare-jit`: `<1 ms` Cranelift JIT derleyici ve atomik `AtomicDispatchTable` canlı hot-patching.
- `crates/ahsare-projection`: Aynı ikili AST'yi İngilizce/Türkçe Temiz Kod, Mermaid Düğüm Grafı ve Semantik Diff'e yansıtan projeksiyon motoru.
- `crates/ahsare-codegen`: C89/POSIX, WebAssembly Text (`.wat`), OpenQASM 3.0 ve enerji (`pJ`) tahmincisi.
- `crates/ahsare-mlir`: MLIR diyalektleri (`ahsare.core/secret/tensor/quantum`), LLVM IR (`.ll`), ters-mod otomatik türev (`autodiff_mse_linear`) ve `clang` yerel ikili üretici.
- `crates/ahsare-compiler`: Gerçek WebAssembly 1.0 ikili (`.wasm`) kodlayıcısı, gömülü `.wasm` HTML paketi ve yerel ELF/EXE derleyici.
- `crates/ahsare-llvm`: LLVM `.ll` -> `clang -O3/-Oz` yerel ikili hattı ve 4 evrensel hedef paketleyicisi (**Android Gradle/Kotlin**, **iOS SwiftUI**, **WebGPU+Wasm**, **Embedded Cortex-M4 MCU**).
- `crates/ahsare-packager`: Tek dosya çevrimdışı `index.html`, bağımsız yerel ikili ve `.ahsr` paketleyici.
- `crates/ahsare-polyglot`: `import foreign` dış ekosistem köprüsü (C/C++/Rust/Python/npm/JVM/.NET/Swift/Go) ve `uses` yetenek kafesi (`PolyglotSandbox`).

### Otonom Çalışma Zamanı, Ağ & P2P
- `crates/ahsare-runtime`: CoW `TimeTravelLog`, otonom `ImmuneSupervisor`, epoch compaction & RLS destekli `DeltaCrdtMap` ve canlı `SchemaMigrator`.
- `crates/ahsare-net`: Gerçek OS TCP üzerinde `AhsareHttpServer` (HTTP/1.1), BLAKE3 bütünlüklü disk `AhsareKvStore` ve TCP `CrdtPeerSync`.
- `crates/ahsare-p2p`: BLAKE3 anahtarlı XOF akış şifreleme + Encrypt-then-MAC doğrulamalı çok eşli `EncryptedP2pPeer` TCP gossip senkronu.
- `crates/ahsare-mesh`: Yerleşik LINQ `QueryEngine`, `RouteTable` ve Bizans-düğüm karantinalı `PlanetaryMesh`.

### Stüdyo & Resmi CLI
- `crates/ahsare-cli`: Resmi `ahsare` komut satırı aracı (`new`, `check`, `run`, `test`, `build`, `export`, `inspect`, `version`).
- `crates/ahsare-studio`: Aydınlık/Karanlık temalı, **1. Serbest Kod & Canlı Uygulama** + **6. Görsel Tasarımcı & Çoklu Hedef** dahil 6 sekmeli `eframe` + `wgpu` tabanlı **120 FPS Ahsare Studio v1.0** Live IDE.

Detaylı teknik spesifikasyon için: [docs/SPECIFICATION.md](docs/SPECIFICATION.md)

## Çalıştırma, CLI ve Test
```bash
# Tüm 22-crate workspace testleri
cargo test --workspace

# Stüdyo uçtan uca headless doğrulama
cargo run -p ahsare-studio -- --headless-check

# Resmi ahsare CLI v1.0 kullanımı
cargo run -p ahsare-cli -- new ./merhaba
cargo run -p ahsare-cli -- check ./merhaba/main.ahs
cargo run -p ahsare-cli -- run ./merhaba/main.ahs
cargo run -p ahsare-cli -- test ./merhaba
cargo run -p ahsare-cli -- build ./merhaba/main.ahs --target wasm -o ./merhaba/out.wasm
cargo run -p ahsare-cli -- export ./merhaba/main.ahs --target android -o ./merhaba/android_app
cargo run -p ahsare-cli -- inspect ./merhaba/main.ahsr --lang tr

# 120 FPS wgpu Ahsare Studio v1.0 Live IDE'yi başlat
cargo run --release -p ahsare-studio
```
