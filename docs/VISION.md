# Ahsare Programlama Dili ve Ahsare Studio — Baş Derleyici Mimarisi ve Tam Teknik Spesifikasyon

> [!WARNING]
> **DURUM (0.4.0-alpha.10): Bu belge uzun vadeli bir TASARIM VİZYONUDUR; bugünkü ürünün tarifi değildir.**
>
> **Bugün gerçekten var olan (tam olarak 8 Rust kasası, sürüm `0.4.0-alpha.10`):**
> - `ahsare-ast` — kanonik AST/IR düğümleri, yetenek (capability) ve boyut vektörleri.
> - `ahsare-lang` — lexer, parser, birim/`secret`/`uses` denetleyicisi (derleme zamanı), ağaç gezen yorumlayıcı (interpreter), `clang` ile C99 AOT, tracer, formatter.
> - `ahsare-matrix` — yoğun FP32, paketli üçlü (`t158`, 2 bit/ağırlık) matris, 2:4 seyrek, düşük rank ve birleşik FFN çekirdekleri.
> - `ahsare-ai-dsl` — 3 satırlık tensör çekirdek DSL'i; `verify_shapes` yalnızca sembolik ŞEKİLLERİ doğrular (sayısal doğruluk iddia etmez), IR'ye indirgeme, referans değerlendirici, C99 üreteci.
> - `ahsare-gpu` — `wgpu` ile WGSL çalıştırma/ölçüm ve CUDA `.cu` kaynak üreteci (CUDA bu depoda nvcc ile derlenmemiş, GPU'da çalıştırılmamıştır).
> - `ahsare-safetensors` — SafeTensors okuyucu, kalıcı `.ahsq` biçimi, eğitim sonrası absmean üçlüleştirme, küçük Transformer çıkarım demosu.
> - `ahsare-mcp` — `stdio` JSON-RPC MCP sunucusu (4 araç, sınırlı ve dizin-kum havuzlu).
> - `ahsare-cli` — tek `ahsare` komut satırı programı.
>
> **Bugün OLMAYAN her şey:** Ahsare Studio / IDE, JIT, P2P / Planetary Mesh, kuantum ve nöromorfik tipler, TEE, yerleşik veritabanı, CRDT (`sync var`), ikili Merkle-DAG `.ahsr` depo, Z3/SMT sözleşme kanıtlayıcı, `intent` sentezi, otomatik türetme (autodiff), 29 kasalık klasör ağacı ve bu belgedeki tüm performans/boyut/gecikme tabloları. Bunlar tasarım HEDEFLERİdir, ölçüm değildir; "kanıt", "garanti" ve "sıfır maliyet" ifadeleri hedeflenen davranışı anlatır, mevcut kodun yaptığını değil.
>
> Bugünkü gerçek durum için bkz. [README.md](../README.md), [ROADMAP.md](../ROADMAP.md) ve [SECURITY.md](../SECURITY.md).

> [!IMPORTANT]
> Bu spesifikasyon; yalnızca kendi kapalı devre **Rust + wgpu + GPUI** tabanlı 120 FPS stüdyosu (**Ahsare Studio**) içinde kriptografik ikili AST (`.ahsr`) olarak yazılabilen, ancak çıktıları gelmiş geçmiş tüm donanım ve işletim sistemlerinde (eski 32-bit ve gömülü mikrodenetleyicilerden modern masaüstü/mobil/web, bulut, TEE ve kuantum/nöromorfik çiplere kadar) yerel hızda çalışan, gerektiğinde tüm yazılım ekosistemlerinin kütüphanelerini güvenli yetenek kafesiyle kullanabilen ve yeni başlayanlar için bile son derece kolay **Ahsare** programlama dilinin tam mühendislik planını tanımlar.

---

## 1. Dil Kimliği ve Sözdizimi Rehberi (Principal Language & Type-System Reference)

> **Planlanan / uygulanmadı:** Bu bölümdeki sözdiziminin yalnızca küçük bir alt kümesi (birimler, `secret`, `uses`, `model`, `List`/`Map`) bugünkü `ahsare-lang` içinde vardır; `sync var`, kuantum tipleri, sözleşmeler, `intent`, ikili `.ahsr` kaynak ve GC-free bellek modeli yoktur. `secret` ve `uses` derleme zamanı denetimleridir; kriptografik bellek sabitleme/silme yoktur.

Ahsare'de diskteki gerçek kaynak düz metin değil, **De Bruijn kanonikleştirilmiş BLAKE3 Merkle-DAG ikili AST**'dir (`.ahsr`). Aşağıdaki tüm sözdizimi kuralları, Ahsare Studio'nun **Temiz Kod Projeksiyonu (Clean Code Projection)** görünümünü ve alttaki zorunlu tip/derleyici mekaniklerini tanımlar.

### 1.1. Değişkenler, Sabitler ve `comptime` Değerlendirme
- `let x: T = expr` — Değişmez (immutable) bağlama. Tip çıkarımı (bidirectional Hindley-Milner + effect/unit inference) zorunlu olmayan yerlerde tipi otomatik çıkarır.
- `var x: T = expr` — Değiştirilebilir (mutable) bağlama. Yalnızca açık `ref mut` ile ödünç verilebilir.
- `comptime N: usize = 1024` — Derleme zamanında değerlendirilen, bellek düzeni (`StackArena<N>`), tensör boyutları ve hedef donanım seçimleri için tip sistemine giren sabitler.

```ahsare
let pi = 3.141592653589793
var retry_count: u32 = 0
comptime BLOCK_SIZE: usize = 64
comptime TARGET_IS_GPU: Bool = @target_arch().has_gpu()
```

### 1.2. Yerleşik Çevrimdışı-Öncelikli CRDT Primitifi (`sync var`)
`sync var`, dilin birinci sınıf durum çoğaltma primitifidir. Derleyici tipine göre arka planda uygun **$\delta$-CRDT (Delta-State CRDT)** durum makinesini otomatik seçer ve yerel MVCC kalıcılık + uçtan uca şifreli QUIC/WebRTC senkronizasyonu bağlar:

| Ahsare `sync var` Tipi | Derlenen $\delta$-CRDT Algoritması | Birleştirme (Join Semilattice) Kuralı |
| :--- | :--- | :--- |
| `sync var x: T` (Skaler) | **LWW-Register** (Hybrid Logical Clock + PeerId) | En yüksek HLC zaman damgası kazanır; deterministik tie-break |
| `sync var c: Counter<i64>` | **PN-Counter** | Her eşin artı/eksi vektörü bileşen bazında $\max$ alınır |
| `sync var s: Text` | **Fugue / RGA Sequence CRDT** | Karakter düzeyinde interleaving-free eşzamanlı düzenleme |
| `sync var m: Map<K, V>` | **Observed-Remove Map (OR-Map)** | Add-wins semantiği; iç içe alanlar özyinelemeli CRDT olarak birleşir |

```ahsare
sync var active_users: Counter<i64> = 0
sync var doc_body: Text = ""
sync var shared_ledger: Map<UUID, USD> = {}
```

### 1.3. Kriptografik ve Donanım Güvenlik Tipi (`secret<T>`)
`secret<T>`, derleyici tarafından **Bilgi Akışı Kontrolü (Information-Flow Control / IFC)** ile zorlanan monadik bir güvenlik sarmalayıcısıdır:
- **Dallanma ve Önbellek Yan Kanal Yasağı:** `if secret_val == 0` veya `table[secret_idx]` derleme zamanında **HATA (E-CT01)** verir. Yalnızca sabit zamanlı seçici `ct_select(cond, a, b)` ve maskeli aritmetik izinlidir.
- **Sızıntı Yasağı:** `secret<T>` değerleri `Log`, `Display`, `Debug` veya şifresiz `Net` kanallarına verilemez (**HATA E-IFC02**).
- **Donanım & ZK Sınırı:** `secret<T>` yalnızca `uses Enclave` (Intel SGX / ARM TrustZone / AMD SEV-SNP) içinde işlenebilir, onaylı AEAD ile şifrelenebilir veya `zk_prove { ... }` bloğunda Zero-Knowledge Proof (R1CS / Halo2) devresine derlenebilir.
- **Zorunlu Bellek Sıfırlama:** Kapsam sonunda derleyici optimizasyonla silinemeyen `volatile_zero` üretir.

```ahsare
fn verify_pin(input: secret<u32>, stored: secret<u32>) -> secret<Bool>
    uses Enclave
:
    // Sabit zamanlı karşılaştırma (cmov / XOR-reduce; asla dallanma üretmez)
    return ct_eq(input, stored)

// Derleyici tarafından REDDEDİLEN kod:
// fn leak(k: secret<Bytes<32>>): print("{k}") // HATA E-IFC02: secret<T> Display/Log sınırını aşamaz
```

### 1.4. Fiziksel ve Finansal Birim Güvenliği (Zero-Cost Dimensional Analysis)
Her ölçü birimi, derleme zamanında bir tamsayı boyut üs vektörü olarak temsil edilir:
$$\text{Qty}\langle S, \vec{d} \rangle, \quad \vec{d} = (d_{\text{Length}}, d_{\text{Mass}}, d_{\text{Time}}, d_{\text{Current}}, d_{\text{Temp}}, d_{\text{Currency}}, d_{\text{Info}}) \in \mathbb{Z}^7$$
Tip denetiminden sonra $\vec{d}$ tamamen silinir (**0 bayt / 0 CPU** çalışma zamanı maliyeti):

```ahsare
unit Meter
unit Second
unit Kilogram
unit Byte
currency USD(scale: 10^-2, repr: i128) // Finansal birimler kayan nokta hatasız sabit noktalı (fixed-point)

derived Velocity = Meter / Second
derived Acceleration = Meter / Second^2
derived Energy = Kilogram * Meter^2 / Second^2 // Joule

let v: Velocity = 100.0 Meter / 4.0 Second // 25.0 m/s
let price: USD = 49.99 USD
// let bad = v + price // DERLEME HATASI E-DIM04: Meter*Second^-1 ile USD toplanamaz!
```

### 1.5. Kuantum ve Nöromorfik Tipler (`qubit`, `superpose`, `entangle`)
Kuantum fiziğinin **Kopyalanamazlık Teoremi (No-Cloning Theorem)**, Ahsare'in lineer sahiplik (`own`) tip sistemiyle birebir örtüşür:
- `qubit` tipi `Copy` değildir ve `shared` yapılamaz; bir `qubit` iki kez geçirilirse veya ölçülmeden (veya sıfırlanmadan) kapsam dışına çıkarsa derleme hatası verir.
- Kapı operasyonları (`superpose`, `entangle`, `phase`, `rx`, `ry`, `rz`) `ref mut qubit` alır; `measure(own q)` kübiti tüketir ve klasik `Bit` döndürür.

```ahsare
fn prepare_ghz_3() -> (Bit, Bit, Bit)
    uses Quantum
:
    var q0 = qubit(0)
    var q1 = qubit(0)
    var q2 = qubit(0)
    superpose(ref mut q0)
    entangle(ref mut q0, ref mut q1)
    entangle(ref mut q1, ref mut q2)
    // measure(own q0) sonrası q0 tekrar kullanılamaz (Lineer tip ihlali: E-LIN01)
    return (measure(own q0), measure(own q1), measure(own q2))
```

### 1.6. Yetenek Tabanlı Güvenlik (`uses` ve Effect Polymorphism)
Ahsare'de her fonksiyon varsayılan olarak **tamamen saftır (`uses ∅`)**. İşletim sistemi veya donanım kaynaklarına erişim ancak fonksiyon imzasında açıkça deklare edilen yetenek satırıyla (effect row) mümkündür:
- **Çekirdek Yetenekler:** `Net`, `FileSystem`, `Clock`, `Random`, `Db`, `Enclave`, `Accelerator`, `Quantum`, `Mesh`.
- **Geçişli Kural:** Eğer $f$ fonksiyonu $g$'yi çağırıyorsa $\text{Caps}(g) \subseteq \text{Caps}(f)$ zorunludur.
- **Yüksek Mertebeli Polimorfizm:** `fn map<T, U, effect E>(list: ref List<T>, f: fn(ref T) -> U uses E) -> List<U> uses E`.

```ahsare
fn hash_only(data: ref Bytes) -> Bytes<32>:
    // 'uses' yok -> Ağa çıkamaz, dosya okuyamaz, sistem saatini bile sorgulayamaz!
    return blake3(data)

fn fetch_rate(url: Url) -> USD ! NetError
    uses Net(allow_hosts: ["api.ecb.europa.eu"]), Clock
:
    let resp = Net.get(url, timeout: 2.0 Second)?
    return ok resp.parse_json<USD>()?
```

### 1.7. Sözleşmeli Programlama (`contract`, `requires`, `ensures`, `invariant`)
Sözleşmeler belgeleme yorumu değil, gömülü **Z3/CVC5 SMT çözücüsü** tarafından derleme anında kanıtlanan matematiksel aksiyomlardır:

```ahsare
model Account:
    balance: USD
    credit_limit: USD
    invariant self.balance >= -self.credit_limit

contract TransferRules:
    requires from.id != to.id
    requires amount > 0.00 USD
    ensures from.balance == old(from.balance) - amount
    ensures to.balance == old(to.balance) + amount
    ensures from.balance + to.balance == old(from.balance + to.balance) // Para korunumu kanıtı!

fn transfer(from: ref mut Account, to: ref mut Account, amount: USD) -> Unit ! LedgerError
    satisfies TransferRules
    requires from.balance - amount >= -from.credit_limit
:
    from.balance -= amount
    to.balance += amount
    return ok ()
```

### 1.8. AI-Native `intent` Blokları (CEGIS + Kanıt Taşıyan Sentez)
`intent` bloğu derleyiciye doğrudan algoritmik hedefi ve performans/kaynak kısıtlarını verir. Derleyici **CEGIS (Counterexample-Guided Inductive Synthesis)** döngüsüyle aday AST üretir, Z3 ile tüm `requires`/`ensures`/`uses` kurallarını kanıtlar ve yalnızca **Proof Certificate** alan makine kodunu kabul eder:

```ahsare
fn median_of_sorted(a: ref Slice<f64>, b: ref Slice<f64>) -> f64
    requires a.len() + b.len() > 0
    requires is_sorted(a) and is_sorted(b)
    ensures result == exact_median(concat(a, b))
    ensures heap_allocations() == 0 Byte
    @optimize(latency)
:
    intent "O(log(min(|a|, |b|))) ikili arama ile sıfır bellek tahsisli tam medyan hesapla"
```

### 1.9. Deterministik Hata Yönetimi (`T ! E`, `?`, `recover` — İstisna Yasaktır)
`try`/`catch`, `throw` ve gizli yığın açma (stack unwinding) Ahsare'de **yasaktır**. Hata üretebilecek her işlem dönüş tipinde açık bir ayrık birleşim (`T ! E1 | E2`) taşır ve çağırıcı hatayı işlemek veya `?` ile açıkça yukarı iletmek zorundadır:

```ahsare
enum ParseErr: InvalidUtf8 | Overflow(usize)

fn load_config(path: Path) -> Config ! FsError | ParseErr
    uses FileSystem
:
    let raw = FileSystem.read(path)?
    let cfg = parse_toml<Config>(ref raw) recover |err| match err:
        ParseErr.InvalidUtf8 => return fail err
        ParseErr.Overflow(_) => Config.default()
    return ok cfg
```

### 1.10. Çöp Toplayıcısız (GC-Free) Hibrit Bellek Yönetimi Kuralları
Rust'ın açık yaşam süresi işaretleri (`'a`, `'b`), **İkinci Sınıf Sözcüksel Ödünçler (Second-Class Lexical Borrows)** kuralıyla tamamen kaldırılır:

1. **`own` (Varsayılan — Tekil Sahiplik):** Değer taşınır (move); kapsam sonunda deterministik `drop` çağrılır. Ek maliyet: `0`.
2. **`ref` / `ref mut` (İkinci Sınıf Sözcüksel Ödünç):** Yalnızca fonksiyon parametreleri ve yerel bloklarda geçerlidir; bir `model`/`struct` içine kaydedilemez ve çağrı kapsamından dışarı döndürülemez (**Escape Prohibition**). Aynı anda tek bir `ref mut` veya çoklu `ref` kuralı (aliasing XOR mutability) derleme anında yerel veri akışıyla doğrulanır — bu nedenle `'a` yaşam süresi parametresi asla gerekmez.
3. **`shared` / `weak` (Döngü-Güvenli Deterministik ARC):** Gerçek çoklu sahiplik gereken grafik/UI düğümleri için kullanılır. Derleyici kaçış/ömür analiziyle gereksiz `retain`/`release` atomiklerini siler (ARC elision) ve tip grafında güçlü referans döngüsü (cycle) oluşursa `weak` kırıcıyı zorunlu kılar (**HATA E-MEM07**).
4. **`comptime Alloc` (Derleme Zamanı Ayırıcılar):** Arena, slab, bump veya sabit gömülü bellek ayırıcıları tip düzeyinde sıfır sanal çağrı maliyetiyle enjekte edilir.

---

## 2. Tek Modüllük Gerçek Dünya Kod Örnekleri

> **Planlanan / uygulanmadı:** Aşağıdaki örnekler çalışan kod değil, tasarım taslağıdır; mevcut yorumlayıcı/derleyici bunları çalıştırmaz.

### Örnek 1: Canlı Ekrana Yansıyan, Çok Kullanıcılı ve Güvenli Full-Stack Uygulama
*Harici framework yok (React/Express/Prisma/Redis sıfır): `Stateful Live-Canvas`, `sync var` (CRDT), `secret<T>`, `USD` sabit noktalı birim güvenliği, yerleşik `table` veritabanı, `query` (LINQ), `uses` yetenek güvenliği ve reaktif 120 FPS `view` tek modülde.*

```ahsare
module EscrowWorkspace

currency USD(scale: 10^-2, repr: i128)
unit Second

model EscrowItem:
    id: UUID
    title: String
    amount: USD
    approved_by_buyer: Bool = false
    approved_by_seller: Bool = false
    invariant self.amount >= 0.00 USD

// Yerleşik ACID + MVCC veritabanı tablosu (harici ORM / Prisma yok)
table audit_logs:
    id: UUID @primary_key
    item_id: UUID @indexed
    settled_amount: USD
    timestamp_ms: i64

// Çevrimdışı-öncelikli, çok kullanıcılı yerleşik OR-Map CRDT (ek WebSocket/senkronizasyon kodu yok)
sync var active_escrows: Map<UUID, EscrowItem> = {}

// Donanım Enclave içinde çalışan sabit zamanlı HMAC imza doğrulayıcı
fn verify_approval_sig(
    payload_hash: Bytes<32>,
    user_sig: secret<Bytes<32>>,
    vault_secret: secret<Bytes<32>>
) -> Bool
    uses Enclave
    ensures result == constant_time_hmac_verify(payload_hash, user_sig, vault_secret)
:
    let expected: secret<Bytes<32>> = Enclave.hmac_sha256(vault_secret, payload_hash)
    return ct_reveal_bool(ct_eq(user_sig, expected))

// Yerleşik HTTP/QUIC yönlendiricisi + LINQ sorgusu + Yetenek ve Sözleşme güvenliği
route POST "/api/escrow/settle" (
    item_id: UUID,
    sig: secret<Bytes<32>>,
    min_fee: USD
) -> USD ! AuthError | EscrowError | DbError
    uses Net, Db, Enclave, Clock
    requires min_fee >= 0.00 USD
    ensures |settled| settled >= 0.00 USD
:
    let vault_key = Db.load_enclave_secret("escrow_master_key")?
    if !verify_approval_sig(blake3(item_id.as_bytes()), sig, vault_key):
        return fail AuthError.InvalidSignature

    let item = active_escrows.get(item_id) ?? return fail EscrowError.NotFound
    if !(item.approved_by_buyer and item.approved_by_seller):
        return fail EscrowError.PendingConsensus

    // Birinci sınıf LINQ sorgusu: yerleşik veritabanı üzerinde derleme zamanı tip denetimli sorgu
    let already_settled = query row in audit_logs
        where row.item_id == item_id
        count()

    if already_settled > 0:
        return fail EscrowError.AlreadySettled

    let net_payout: USD = item.amount - min_fee
    if net_payout < 0.00 USD:
        return fail EscrowError.FeeExceedsAmount

    Db.transaction:
        audit_logs.insert(AuditRow {
            id: UUID.v7(Clock.now_ms()),
            item_id: item_id,
            settled_amount: net_payout,
            timestamp_ms: Clock.now_ms(),
        })?
        active_escrows.remove(item_id)

    return ok net_payout

// Stateful Live-Canvas reaktif UI: Web (Wasm+WebGPU), Masaüstü (wgpu) ve Mobil (iOS/Android) için tek kaynak
@live_canvas(fps: 120, preserve_state: true)
view EscrowApp()
    uses Net, Db, Enclave, Clock
:
    var filter_min: USD = 500.00 USD
    var status_banner: String = "Çevrimdışı hazır — Eşler senkronize"

    // LINQ sorgusu doğrudan reaktif CRDT durumu üzerinde canlı çalışır
    let visible_items = query e in active_escrows.values()
        where e.amount >= filter_min
        order by e.amount desc
        select e

    let total_locked: USD = visible_items.sum(|e| e.amount)

    VStack(padding: 20 px, gap: 16 px):
        HStack(justify: SpaceBetween):
            Title("Ahsare Güvenli Emanet Panosu")
            Pill("Aktif Eş: {active_escrows.peer_count()} | Kilitli: {total_locked}")

        Text(status_banner, tone: Muted)
        Slider(label: "Minimum Tutar", value: ref mut filter_min, range: 0.00 USD .. 50_000.00 USD)

        List(visible_items, key: |e| e.id): |item|
            Card(padding: 12 px):
                HStack(justify: SpaceBetween):
                    VStack:
                        Text(item.title, weight: Bold)
                        Text("{item.amount}", tone: Accent)
                    HStack(gap: 10 px):
                        Toggle("Alıcı", checked: ref mut active_escrows[item.id].approved_by_buyer)
                        Toggle("Satıcı", checked: ref mut active_escrows[item.id].approved_by_seller)
```

---

### Örnek 2: AI-Native, Küresel Dağıtık, Enerji Duyarlı & Kuantum/GPU Bilimi
*Yerleşik `tensor`, ters-mod otomatik türev (`grad`), `qubit` varyasyonel kuantum devresi (`superpose`/`entangle`), `@distributed` Planetary P2P Mesh dağıtımı, `@optimize(energy)` ve SMT kanıtlı `intent` optimizasyonu.*

```ahsare
module QuantumMolecularVQE

unit Joule
unit Kelvin

// Derleyiciye gömülü CEGIS + Z3 kanıtlı yüksek performanslı Hamiltonyen seyrek çarpımı
fn sparse_hamiltonian_expectation<comptime N: usize>(
    amplitudes: ref tensor<f32, [N]>,
    diag_energies: ref tensor<f32, [N]>
) -> Joule
    requires N > 0 and (N & (N - 1)) == 0
    requires abs(sum(amplitudes * amplitudes) - 1.0) <= 1e-5
    ensures !result.is_nan()
    ensures heap_allocations() == 0 Byte
    @optimize(energy)
:
    intent "SIMD vektörleştirilmiş FMA ile olasılık yoğunluklarının beklenen enerjisini sıfır tahsisle hesapla"

// Hibrit Kuantum Devresi (Ansatz): Bugün GPU durum-vektör simülatörü, yarın QIR/OpenQASM donanımı
fn vqe_ansatz_circuit(theta: ref tensor<f32, [4]>) -> tensor<f32, [4]>
    uses Quantum
    @optimize(energy)
:
    var q0 = qubit(0)
    var q1 = qubit(0)

    // Parametrik süperpozisyon ve dolanıklık katmanı
    superpose(ref mut q0)
    ry(ref mut q0, theta[0])
    ry(ref mut q1, theta[1])
    entangle(ref mut q0, ref mut q1)
    rz(ref mut q0, theta[2])
    rz(ref mut q1, theta[3])

    // Ölçüm olasılık dağılımı (No-Cloning gereği q0 ve q1 sahiplikle tüketilir)
    return measure_probabilities(own q0, own q1)

// Küresel izinli P2P ağında (Planetary Compute Mesh) TEE doğrulamasıyla çalışan enerji duyarlı eğitim adımı
@distributed(
    mesh: PlanetaryPublic,
    redundancy: 2,
    verify: TeeAttestation | ProofOfExecution,
    max_power_budget: 150 Watt
)
@optimize(energy)
fn distributed_vqe_epoch(
    params: tensor<f32, [4]>,
    molecular_hamiltonian: tensor<f32, [4]>,
    batch_features: tensor<f16, [128, 64]>,
    surrogate_w: tensor<f16, [64, 4]>,
    lr: f32
) -> (tensor<f32, [4]>, tensor<f16, [64, 4]>, Joule)
    uses Accelerator, Quantum, Mesh
    requires lr > 0.0 and lr < 1.0
:
    // 1. Nöral vekil (surrogate) modelin GPU/TPU üzerinde yerleşik otomatik türevi
    let surrogate_loss = |w: tensor<f16, [64, 4]>|
        mse(silu(batch_features @ w), params.broadcast_as<[128, 4]>().cast<f16>())
    let grad_w = grad(surrogate_loss, surrogate_w)
    let next_w = surrogate_w - lr.cast<f16>() * grad_w

    // 2. Kuantum devresi üzerinde parametre-kaydırmalı (parameter-shift) otomatik türev
    let quantum_energy = |th: tensor<f32, [4]>|
        let probs = vqe_ansatz_circuit(ref th)
        sparse_hamiltonian_expectation<4>(ref probs, ref molecular_hamiltonian).raw_value()

    let grad_theta = grad(quantum_energy, params)
    let next_theta = params - lr * grad_theta

    let final_probs = vqe_ansatz_circuit(ref next_theta)
    let ground_energy: Joule = sparse_hamiltonian_expectation<4>(ref final_probs, ref molecular_hamiltonian)

    return (next_theta, next_w, ground_energy)
```

---

### Örnek 3: Otonom Bağışıklık Sistemli Kesintisiz Dağıtık Mikroservis
*Konum şeffaflığı (`@location_transparent`), yerleşik M:N eşzamanlılık (`spawn`/`chan`), Biyolojik Bağışıklık Sistemi (`@self_healing` + Time-Travel CoW rollback + CEGIS otomatik yama) ve sıfır kesintili canlı şema/kod güncellemesi (`@hot_swap`, `migrate`).*

```ahsare
module TelemetryIngestMesh

unit Byte
unit Millisecond

// Canlı sistem çalışırken v1'den v2'ye sıfır bağlantı kopmasıyla otomatik şema göçü
@schema_version(2)
model IngestPacket:
    device_id: UUID
    payload_size: Byte
    latency: Millisecond
    priority: u8 = 1 // v2'de yeni eklenen alan

// Eski v1 bellek düzenindeki canlı nesneleri duraklama olmadan (<1ms) v2'ye çeviren göç lenci
migrate IngestPacket from v1 to v2:
    device_id    <- old.device_id
    payload_size <- old.payload_size
    latency      <- old.latency
    priority     <- if old.payload_size > 65_536 Byte then 3 else 1

// Biyolojik Bağışıklık Politikası: Anomali anında karantina -> Time-Travel dönüş -> Kanıtlı yama
immune_policy CriticalIngestPolicy:
    detect:
        - MemoryCorruption | EccBitFlip
        - ContractViolation | CapabilityProbe
        - LatencySpike(p99 > 25 Millisecond)
    on_anomaly:
        1. quarantine_actor(timeout: 0.2 Millisecond)   // Mikrosaniyede yetenekleri kes
        2. time_travel_rollback(to: LastVerifiedCheckpoint)
        3. synthesize_and_prove_patch(verifier: Z3, max_budget: 200 Millisecond)
        4. canary_hot_swap(traffic_ratio: 0.05, promote_after: 500 Millisecond)

// Konum Şeffaf (Location-Transparent) Aktör: Yerel çekirdekte veya kıtalararası düğümde aynı çağrı
@location_transparent(transport: QuicMtls, shard_by: device_id)
@self_healing(policy: CriticalIngestPolicy)
@hot_swap(preserve_connections: true)
actor ShardProcessor:
    var processed_bytes: Byte = 0 Byte
    var window_packets: RingBuffer<IngestPacket, 4096> = RingBuffer.new()
    invariant self.processed_bytes >= 0 Byte

    fn handle_packet(self: ref mut Self, pkt: own IngestPacket) -> Ack ! IngestError
        uses Clock, Db
        requires pkt.payload_size <= 4_194_304 Byte // 4 MiB üst sınırı (DoS koruması)
        ensures self.processed_bytes == old(self.processed_bytes) + pkt.payload_size
    :
        self.processed_bytes += pkt.payload_size
        self.window_packets.push(own pkt)
        return ok Ack { accepted_at_ms: Clock.now_ms() }

// Yüksek trafikli giriş kapısı: yerleşik M:N iş parçacıkları (spawn) ve tipli kanallar (chan)
route STREAM "/v2/ingest" (inbound: chan<IngestPacket>, outbound: chan<Ack>)
    -> Unit ! NetError
    uses Net, Clock, Db
    @hot_swap(preserve_connections: true)
:
    // Konum şeffaf aktör havuzuna sıfır konfigürasyonla bağlan (yerel veya uzak düğüm farkı yok)
    let shard_router = ShardProcessor.cluster_ref("eu-central-ingest")

    for pkt in inbound:
        let target_shard = shard_router.route(pkt.device_id)
        spawn:
            // Uzak makinedeyse derleyici şeffaf QUIC/mTLS RPC üretir; yerelse doğrudan kanal aktarımı
            let ack = target_shard.handle_packet(own pkt) recover |err|
                Ack.rejected(err, Clock.now_ms())
            outbound.send(ack)?

    return ok ()
```

---

## 3. Rust + wgpu/GPUI + MLIR/LLVM Mimari ve Klasör Yapısı Planı

> **Planlanan / uygulanmadı:** Bu bölüm hedef mimariyi anlatır. Depoda yalnızca 9 kasa vardır (`ahsare-ast`, `ahsare-lang`, `ahsare-matrix`, `ahsare-ai-dsl`, `ahsare-gpu`, `ahsare-safetensors`, `ahsare-mcp`, `ahsare-cli`, `ahsare-web`); aşağıdaki 29 kasalık ağacın çoğu (studio, store, borrowck, mesh, polyglot vb.) yoktur. JIT ve koşul satırları (`requires` / `ensures`, `ahsare prove`) ayrı kasa olarak değil, `ahsare-lang` içinde vardır.

VS Code, Language Server Protocol (LSP) ve düz metin tabanlı derleyici mimarisi tamamen dışlanmıştır. Tüm **Ahsare** motoru ve **Ahsare Studio** arayüzü tek bir **Rust Cargo Workspace** içinde, sıkı katman sınırlarıyla organize edilir.

### 3.1. Crate Bağımlılık Grafı (Architectural DAG)

> **Planlanan / uygulanmadı:** Hedef grafik; çoğu düğüm uygulanmamıştır.

```mermaid
flowchart TD
    AST["ahsare-ast (İkili Merkle-DAG + BLAKE3 + rkyv)"]
    STORE["ahsare-store (.ahsr Depo + AST-CRDT + Revocation + Cache)"]
    UNITS["ahsare-units (Boyut Cebiri Z^7)"]
    BORROW["ahsare-borrowck (own / 2nd-Class ref / ARC Elision)"]
    TYPES["ahsare-types (Tip + Capability Row + secret IFC)"]
    CONTRACTS["ahsare-contracts (Z3 SMT + 100ms Fallback + WCET)"]
    CEGIS["ahsare-cegis (Nöral/Sembolik intent Sentezleyici)"]
    IR["ahsare-ir (SSA + Ownership + Effects + Schema Diff)"]
    JIT["ahsare-jit (<5ms Cranelift JIT + Hot-Patch Trambolin)"]
    SEC["ahsare-secret-lowering (CT Verify + SGX/TrustZone + Halo2 ZK)"]
    POLY["ahsare-polyglot (import foreign: C/C++/Rust/Py/JS/JVM/.NET)"]
    MLIR["ahsare-mlir (melior: core / tensor / quantum / secret)"]
    LLVM["ahsare-llvm (inkwell + Enerji Opt + Legacy/MCU + Gömülü LLD)"]
    RT["ahsare-runtime (M:N + QUIC + Time-Travel + Self-Healing + CRDT + Mesh)"]
    CANVAS["ahsare-live-canvas (Zero-Copy DMA-BUF/IOSurface/DXGI Sandbox)"]
    PROJ["ahsare-projection (4 Modlu Hibrit Lens + TR/EN + Diff + AccessKit)"]
    STUDIO["ahsare-studio (Tek İkili: wgpu + GPUI 120 FPS Stüdyo)"]

    AST --> STORE
    STORE --> TYPES
    UNITS --> TYPES
    BORROW --> TYPES
    POLY --> TYPES
    TYPES --> CONTRACTS
    CONTRACTS --> CEGIS
    CEGIS --> IR
    IR --> JIT
    IR --> MLIR
    SEC --> MLIR
    MLIR --> LLVM
    JIT --> CANVAS
    RT --> CANVAS
    RT --> LLVM
    STORE --> PROJ
    PROJ --> STUDIO
    CANVAS --> STUDIO
    JIT --> STUDIO
    LLVM --> STUDIO
```

### 3.2. Eksiksiz Rust Workspace Klasör ve Modül Planı

> **Planlanan / uygulanmadı:** Hedef klasör planı; bugünkü depo yalnızca 9 kasa içerir.

```text
ahsare/
├── Cargo.toml                         # Workspace kök yapılandırması ve paylaşımlı bağımlılıklar
├── rust-toolchain.toml                # Sabitlenmiş Rust sürümü ve hedef bileşenler
├── crates/
│   ├── ahsare-ast/                    # [1] Kriptografik İkili AST Çekirdeği
│   │   └── src/
│   │       ├── node.rs                # #[repr(C)] AhsareAstNode, NodeKind, NodeHash (BLAKE3-256)
│   │       ├── debruijn.rs            # Alfa-eşdeğer kanonikleştirme (isim değişikliği hash bozmaz)
│   │       ├── codec.rs               # rkyv sıfır-kopyalı .ahsr ikili serileştirme/doğrulama
│   │       └── signature.rs           # Ed25519 yazar imzası ve modül yetenek kök mührü
│   │
│   ├── ahsare-store/                  # [2] İçerik Adreslemeli Kod Deposu, AST-CRDT & Revocation
│   │   └── src/
│   │       ├── vault.rs               # mmap tabanlı append-only .ahsr-vault motoru (redb destekli)
│   │       ├── ast_crdt.rs            # Düğüm kimliği bazlı çakışmasız yapısal birleştirme günlüğü
│   │       ├── name_index.rs          # Çok dilli (TR/EN/...) sembol <-> NodeHash eşleme tablosu
│   │       ├── revocation.rs          # Kriptografik Hash Revocation Ledger & güvenli yükseltme politikası
│   │       └── salsa_db.rs            # Salsa artımlı sorgu veritabanı (early-cutoff önbellekleme)
│   │
│   ├── ahsare-units/                  # [3] Fiziksel ve Finansal Boyut Analizi
│   │   └── src/
│   │       ├── dim_vec.rs             # [i8; 7] boyut üs vektörü cebiri (+, -, *, /, pow)
│   │       └── fixed_currency.rs      # USD vb. sabit noktalı i128 para birimi taşma denetimi
│   │
│   ├── ahsare-borrowck/               # [4] GC-Free Hibrit Bellek Analizörü
│   │   └── src/
│   │       ├── affine.rs              # own / qubit lineer ve afin tüketim denetleyicisi
│   │       ├── lexical_ref.rs         # 2. sınıf ref kaçış yasağı ve aliasing XOR mutability
│   │       ├── arc_elision.rs         # shared statik döngü tespiti (weak zorunluluğu) ve ARC silme
│   │       └── comptime_alloc.rs      # StackArena / Bump / Slab derleme zamanı ayırıcı çözümleyici
│   │
│   ├── ahsare-types/                  # [5] Birleşik Tip, Yetenek ve secret IFC Motoru
│   │   └── src/
│   │       ├── infer.rs               # Çift yönlü tip çıkarımı ve T ! ErrorUnion kapsama denetimi
│   │       ├── effects.rs             # Effect-row capability (uses Net, Db...) geçişli doğrulayıcı
│   │       └── secret_ifc.rs          # secret<T> leke yayılımı, dallanma/indeksleme/log yasağı
│   │
│   ├── ahsare-contracts/              # [6] Design by Contract, SMT Zaman Bütçesi & WCET
│   │   └── src/
│   │       ├── smt_encode.rs          # requires / ensures / invariant -> Z3/CVC5 AST kodlayıcı
│   │       ├── proof_cache.rs         # NodeHash bazlı Proof-Carrying Code sertifika önbelleği
│   │       ├── fallback_budget.rs     # 100ms SMT bütçesi -> runtime assertion + property fuzzing düşüşü
│   │       ├── wcet_analyzer.rs       # @realtime(no_alloc, max_us) en kötü durum süre kanıtlayıcı
│   │       └── counterexample.rs      # Başarısız kanıtlar için sade dilde somut karşı örnek çıkarıcı
│   │
│   ├── ahsare-cegis/                  # [7] AI-Native Nöral/Sembolik Sentezleyici
│   │   └── src/
│   │       ├── synthesizer.rs         # intent "..." -> aday AhsareAstNode üretici (yerel ONNX/LLM)
│   │       ├── cegis_loop.rs          # Sentezle -> ahsare-contracts ile kanıtla -> karşı örnek besle
│   │       └── pgo_evolve.rs          # Çalışma zamanı telemetrisine göre otonom algoritma yenileme
│   │
│   ├── ahsare-ir/                     # [8] Orta Temsil (Ahsare-IR) ve Canlı Şema Farkı
│   │   └── src/
│   │       ├── ssa.rs                 # Sahiplik, yetenek, CRDT ve tensör açıklamalı SSA IR
│   │       ├── autodiff.rs            # grad() için derleme zamanı ters-mod otomatik türev geçişi
│   │       └── schema_diff.rs         # OldTypeHash -> NewTypeHash otomatik Migrate<V1, V2> üretici
│   │
│   ├── ahsare-jit/                    # [9] <5 ms Katman 1 Canlı Artımlı Derleyici
│   │   └── src/
│   │       ├── cranelift_gen.rs       # Fonksiyon bazlı paralel makine kodu üretimi (<2.5ms hedefi)
│   │       ├── hot_patch.rs           # Atomik GOT / DispatchTable trambolin işaretçi değişimi
│   │       └── inline_sandbox.rs      # CoW bellek kopyası üzerinde satır içi ifade/sorgu yürütücü
│   │
│   ├── ahsare-secret-lowering/        # [10] Enclave, Constant-Time ve ZK Devre Üreteci
│   │   └── src/
│   │       ├── ct_verify.rs           # Makine IR seviyesinde gizli-bağımlı dallanma denetimi
│   │       ├── enclave_abi.rs         # Intel SGX / ARM TrustZone / AMD SEV-SNP ECALL/OCALL köprüsü
│   │       └── zk_r1cs.rs             # zk_prove bloklarını Halo2 / R1CS aritmetik devresine indirme
│   │
│   ├── ahsare-polyglot/               # [11] Evrensel Dış Kütüphane Köprüsü (import foreign)
│   │   └── src/
│   │       ├── abi_importer.rs        # C/C++ (Clang AST), Rust, Python (PyPI), JS/TS (npm), JVM, .NET, Swift, Go
│   │       └── capability_sandbox.rs  # Dış kütüphaneleri Ahsare 'uses' yetenek kafesine alma motoru
│   │
│   ├── ahsare-mlir/                   # [12] Katman 2 MLIR Diyalektleri (melior)
│   │   └── src/
│   │       ├── dialect_core.rs        # ahsare.core -> cf/arith/llvm
│   │       ├── dialect_tensor.rs      # ahsare.tensor -> linalg -> gpu/spirv/nvvm/rocdl/tosa
│   │       ├── dialect_quantum.rs     # ahsare.quantum -> QIR / OpenQASM 3 / GPU durum-vektörü
│   │       └── dialect_secret.rs      # ahsare.secret -> sabit zamanlı bariyer ve bellek sıfırlama
│   │
│   ├── ahsare-llvm/                   # [13] LLVM (inkwell), Enerji Opt, Legacy/MCU & Çapraz Derleme
│   │   └── src/
│   │       ├── codegen.rs             # MLIR -> LLVM IR -> hedef makine kodu
│   │       ├── energy_pass.rs         # @optimize(energy): pJ/op ve DRAM erişim maliyet fonksiyonu
│   │       ├── embedded_lld.rs        # Gömülü LLD bağlayıcısı ve sıkıştırılmış hedef sysroot'lar
│   │       ├── legacy_targets.rs      # 32-bit/eski donanım, MCU (Cortex-M/AVR/RISC-V) & C89/POSIX ihracı
│   │       └── ffi_bridge.rs          # C/C++/Rust ABI ve Python DLPack sıfır kopya köprüsü
│   │
│   ├── ahsare-runtime/                # [14] Ahsare Otonom Çalışma Zamanı
│   │   └── src/
│   │       ├── scheduler.rs           # M:N work-stealing yeşil iş parçacıkları (io_uring/kqueue/IOCP)
│   │       ├── quic_actor.rs          # Konum şeffaf aktör yönlendirme ve mTLS QUIC serileştirme
│   │       ├── timetravel.rs          # CoW bellek anlık görüntüleri + yetenek giriş halka tamponu
│   │       ├── immune.rs              # Anomali algılayıcı, mikrosaniye karantina, rollback & canary swap
│   │       ├── crdt_engine.rs         # Delta-CRDT + Epoch Tombstone Compaction + RLS Kısmi Alt-Graf Senkronu
│   │       └── planetary_mesh.rs      # @distributed P2P görev dağıtıcı ve TEE/Proof-of-Execution
│   │
│   ├── ahsare-projection/             # [15] 4 Modlu Hibrit Projeksiyon, Semantik Diff & Erişilebilirlik
│   │   └── src/
│   │       ├── code_lens.rs           # Metin akıcılığında hibrit yapısal düzenleyici + çok dilli (TR/EN) projeksiyon
│   │       ├── graph_lens.rs          # Düğüm tabanlı mimari ve veri akışı grafı projeksiyonu
│   │       ├── math_lens.rs           # Tensör/birim/sözleşme etkileşimli matematiksel projeksiyon
│   │       ├── ui_block_lens.rs       # Reaktif view ağacı sürükle-bırak blok projeksiyonu
│   │       ├── semantic_diff.rs       # Salt-okunur Web/CLI PR Diff görüntüleyici ve kanonik dışa aktarım
│   │       └── accessibility.rs       # Ekran okuyucu (ARIA/AccessKit) yapısal AST seslendirme ağacı
│   │
│   ├── ahsare-live-canvas/            # [16] 120 FPS Stateful Live-Canvas Köprüsü
│   │   └── src/
│   │       ├── shared_surface.rs      # DMA-BUF (Linux) / IOSurface (macOS) / DXGI (Windows) zero-copy
│   │       ├── state_migrator.rs      # Canlı bellek arenasında <1ms Migrate<V1, V2> uygulayıcı
│   │       └── telemetry_pipe.rs      # Shared-memory halka tamponu üzerinden satır içi telemetri akışı
│   │
│   └── ahsare-studio/                 # [17] Tek Çalıştırılabilir Ahsare Studio İkilisi (Rust + wgpu + GPUI)
│       └── src/
│           ├── main.rs                # Tek ikili giriş noktası (Studio + Worker Sandbox alt modları)
│           ├── gpu_renderer.rs        # wgpu 120 FPS retained scene graph + SDF glyphon tipografi
│           ├── split_workspace.rs     # Sol: Projeksiyonlu Editör | Sağ: Live-Canvas & Time-Travel UI
│           └── one_click_deploy.rs    # Evrensel hedef derleme, paketleme ve kriptografik imzalama
│
└── tests/
    ├── formal-soundness/              # Bellek, boyut, capability ve constant-time reddetme testleri
    └── perf-budgets/                  # <5ms JIT ve 8.33ms (120 FPS) kare bütçesi CI testleri
```

### 3.3. Çekirdek Rust Arayüz Sözleşmesi (Crate Sınırları)
Her katman bir sonrakine metin değil, yalnızca **BLAKE3 hash'li ikili yapılar** geçirir:

```rust
pub trait IncrementalCompilerEngine: Send + Sync {
    /// Bir AST düğümü düzenlendiğinde <5 ms bütçe ile yalnızca etkilenen fonksiyonu yeniden derler.
    fn patch_node(
        &mut self,
        edit: AstStructuralEdit,
        live_table: &AtomicDispatchTable,
    ) -> Result<HotPatchReport, CompileDiagnostic>;

    /// Üretim ve tüm cihazlar için MLIR + LLVM + Gömülü LLD üzerinden yerel ikili üretir.
    fn build_universal_target(
        &self,
        root_hash: NodeHash,
        target: UniversalTarget, // Windows, macOS, Linux, iOS, Android, Wasm, Legacy32, CortexM, Qir
        opt_profile: OptimizeDirective, // Energy | Latency | RealtimeWcet
    ) -> Result<SignedArtifact, CompileDiagnostic>;
}
```

---

## 4. Tek İkili Dosya (Unified Studio Binary) Çalışma Prensibi

> **Planlanan / uygulanmadı:** Studio, çok süreçli mimari, JIT, hot-swap ve Planetary Mesh dağıtımı uygulanmamıştır; yalnızca vizyondur.

Geliştirici bilgisayarında SDK, VS Code, Node.js, Python, Docker, LLVM araç zinciri veya harici derleyici kurulumu yapmaz. İndirdiği **tek bir çalıştırılabilir dosya** (`ahsare-studio.exe`, `Ahsare Studio.app` veya `ahsare-studio` Linux ELF) tüm geliştirme ve dağıtım yaşam döngüsünü tek çatı altında birleştirir.

### 4.1. Çok Süreçli İç Mimari (Tek İkili, İzole Süreç Rolleri)
Aynı ikili dosya açıldığında işletim sistemi düzeyinde birbirinden bellek olarak yalıtılmış **3 işbirlikçi rol** başlatır (kendi kendini `--role=...` argümanıyla fork/spawn ederek):

```mermaid
flowchart LR
    subgraph Bin["Tek İkili: ahsare-studio (.exe / .app / ELF)"]
        UI["Süreç 1: Studio GPU Arayüzü (wgpu + GPUI 120 FPS)"]
        ENG["Süreç 2: Anlamsal Motor + Salsa + Z3 + CEGIS + MLIR/LLVM"]
        SBX["Süreç 3: İzole Live-Canvas Sandbox + Runtime + Time-Travel"]
    end

    UI -- "Yapısal AST Düzenleme (Shared-Mem IPC <50 us)" --> ENG
    ENG -- "Katman 1 JIT Makine Kodu + Migrate<V1,V2> (<4 ms)" --> SBX
    SBX -- "Zero-Copy GPU Yüzeyi (DMA-BUF / IOSurface / DXGI)" --> UI
    SBX -- "Satır İçi Telemetri + Time-Travel Zaman Çizelgesi" --> UI
```

### 4.2. Tek İkili İçindeki 7 Bütünleşik Alt Sistemin Birlikte Çalışması

1. **Projeksiyonlu Kod Editörü (Sol Bölme — `Süreç 1`):**
   - Diskteki `.ahsr` deposunu `mmap` ile sıfır kopyayla açar.
   - Geliştirici tuşa bastığında karakter değil doğrudan bir `AstStructuralEdit` olayı üretir; `ahsare-projection` ekranı 120 FPS'te anında günceller.
2. **Katman 1 Artımlı Derleyici ve Satır İçi Test Motoru (`Süreç 2`):**
   - `AstStructuralEdit` geldiği anda Salsa sorgu motoru BLAKE3 hash değişimini hesaplar.
   - Tip, boyutsal analiz, `uses` yetenek, `secret` IFC ve `requires`/`ensures` SMT kanıtları arka planda paralel çalışır.
   - Değişen fonksiyon `<2.5 ms` içinde Cranelift ile makine koduna çevrilir; aynı anda gömülü **property-based test & inline sandbox** motoru fonksiyonu örnek/sınır girdileriyle çalıştırıp sonuçları satır içinde telemetri olarak geri gönderir.
3. **Stateful Live-Canvas Önizlemesi (Sağ Bölme — `Süreç 3`):**
   - Kullanıcının uygulaması izole sandbox sürecinde çalışır (çökerse veya sonsuz döngüye girerse Ahsare Studio asla donmaz/kapanmaz).
   - Uygulamanın GPU render tamponu işletim sistemi paylaşımlı GPU yüzeyi (`DMA-BUF` / `IOSurface` / `DXGI`) üzerinden **tek bir piksel bile CPU belleğine kopyalanmadan** Stüdyo'nun sağ bölmesinde 120 FPS çizilir.
4. **Hot-Swap, Otomatik Şema Göçü ve Self-Healing Yöneticisi (`Süreç 2 -> Süreç 3`):**
   - Yeni derlenen fonksiyon `AtomicDispatchTable` üzerinden çalışmakta olan uygulamanın belleğine canlı enjekte edilir.
   - Eğer bir `model` şeması değiştiyse `Migrate<V1, V2>` arenadaki canlı nesneleri `<1 ms` içinde dönüştürür.
   - Çalışma sırasında bir anomali veya sözleşme ihlali tetiklenirse `ahsare-runtime::immune` arızalı aktörü mikrosaniyede karantinaya alır, Time-Travel belleğinden son temiz kontrol noktasına döner ve CEGIS onarıcıya kanıtlı yama ürettirir.
5. **Time-Travel Hata Ayıklayıcı (`Süreç 3 -> Süreç 1`):**
   - Stüdyo'nun alt çubuğundaki zaman çizelgesi doğrudan sandbox sürecinin CoW anlık görüntü indeksine bağlıdır.
   - Geliştirici zaman çubuğunu geriye çektiğinde uygulama deterministik olarak o milisaniyedeki bellek ve UI durumuna döner; kodu o geçmiş noktada düzenleyip yeni bir yürütme dalı (branch) başlatabilir.
6. **Tek Tıkla Evrensel Dağıtım (Universal One-Click Deploy — `Süreç 2`):**
   - İkili dosyanın içinde zstd ile sıkıştırılmış **minimum hedef ABI sysroot paketleri** (Windows, macOS, Linux musl/glibc, WASI/WebGPU, iOS/Android çekirdek köprüleri) ve **gömülü LLD bağlayıcısı** bulunur.
   - Geliştirici "Derle & Yayınla" düğmesine bastığında Katman 2 (**MLIR `melior` + LLVM `inkwell`**) devreye girer; `@optimize(energy | latency)` profiline göre tüm seçili hedefler için yerel ikilileri, Wasm paketlerini, TEE enclave imajlarını ve QIR/OpenQASM kuantum devrelerini tek tıkla üretir, Ed25519 ile imzalar ve isterse doğrudan Planetary Mesh'e veya hedef sunucuya sıfır kesintiyle (hot-swap) dağıtır.

### 4.3. Tek İkili Dosya Boyut ve Bellek Bütçesi (Hedef Mühendislik Metrikleri)

> **Planlanan / uygulanmadı:** Tablodaki tüm boyut ve süreler HEDEFTİR; hiçbiri ölçülmemiştir ve böyle bir ikili yoktur.

| Gömülü Bileşen | Sıkıştırılmış İkili Payı | Açılış / Çalışma Notu |
| :--- | :---: | :--- |
| Ahsare Studio (`wgpu` + GPUI + SDF Fontlar + Projeksiyon) | `~18 MB` | Soğuk açılış `<180 ms`; sabit 120 FPS |
| Çekirdek Derleyici (AST, Types, Cranelift JIT, Z3 SMT) | `~28 MB` | Tuş vuruşu artımlı derleme p99 `<5 ms` |
| MLIR (`melior`) + LLVM (`inkwell`) + Gömülü LLD | `~65 MB` | Yalnızca üretim/çapraz derlemede belleğe eşlenir (`lazy mmap`) |
| Sıkıştırılmış Evrensel Sysroot, Legacy/MCU & Runtime Şablonları | `~29 MB` | Sıfır harici SDK ile eski/yeni tüm platformlara tek tıkla çıktı |
| **Toplam Tek İkili Boyutu (`ahsare-studio`)** | **`~140 MB`** | **Sıfır kurulum, sıfır dış bağımlılık, tam egemen geliştirme ortamı** |

---

## 5. Tamamlayıcı Kritik Katmanlar: Evrensel Cihaz & Kütüphane Uyumluluğu, Dayanıklılık ve Ultra-Kolay Kullanım

> **Planlanan / uygulanmadı:** Bu bölümün tamamı hedef/vizyondur. Bugün yalnızca `ahsare build` ile yerel C99 AOT (clang) ve `wgpu` ile WGSL çalıştırma vardır.

Ahsare'nin gerçek üretim dünyasında kusursuz çalışması, gelmiş geçmiş tüm cihazlarda koşması, gerektiğinde dünyadaki tüm yazılım kütüphanelerini tek satırla kullanabilmesi ve yeni başlayanların bile dakikalar içinde ürün çıkarabilmesi için aşağıdaki 7 tamamlayıcı mimari katman çekirdeğe eklenmiştir:

### 5.1. Gelmiş Geçmiş Tüm Platform ve Cihaz Uyumluluğu (Universal Target Matrix)

> **Planlanan / uygulanmadı:** Tablo bir hedef matrisidir; bugün bu platformların hiçbiri için bu arka uçlar (MLIR/LLVM, Wasm, MCU, kuantum) mevcut değildir. Hazır ikili yalnızca Linux x86_64 ve macOS arm64 için yayımlanır (Windows exe elle indirilir).
Ahsare, yalnızca en yeni donanımları değil, eski cihazlardan en küçük mikrodenetleyicilere ve geleceğin çiplerine kadar tüm spektrumu tek kaynaktan hedefler:

| Cihaz / Platform Sınıfı | Derleme Arka Ucu & Çalışma Stratejisi | Grafik / Arayüz Uyumluluğu |
| :--- | :--- | :--- |
| **Modern Masaüstü & Sunucu** (Windows, macOS, Linux — x86_64, ARM64, RISC-V) | MLIR + LLVM yerel makine kodu + gömülü LLD | `wgpu` (DX12 / Metal / Vulkan) 120 FPS |
| **Mobil, Tablet, Saat, TV & XR** (iOS, Android, watchOS, WearOS, VisionOS) | Yerel ARM64 ikili + gömülü platform köprüleri | Metal / Vulkan yerel reaktif `view` |
| **Web ve Tarayıcılar** (Eski & Yeni tüm tarayıcılar) | WebAssembly (Wasm) + otomatik JS fallback köprüsü | WebGPU -> otomatik WebGL2 / Canvas2D düşüşü |
| **Eski / Legacy Bilgisayarlar ve Sunucular** (32-bit x86/ARM, eski Windows/Linux/POSIX) | LLVM 32-bit hedefi + taşınabilir **C89/C99 + POSIX** kaynak ihracı modu | OpenGL / CPU Software Rasterizer (GPU gerekmeden çalışır) |
| **Gömülü Sistemler & Mikrodenetleyiciler** (ARM Cortex-M, ESP32, RISC-V MCU, AVR) | `@realtime(no_alloc)` + `no_std` bare-metal çekirdek (`<16 KB` ayak izi) | Framebuffer / E-Ink / OLED doğrudan sürücü |
| **Gelecek Donanımlar** (GPU/TPU, Nöromorfik, Kuantum) | `ahsare.tensor` (SPIR-V/NVVM/ROCm) & `ahsare.quantum` (QIR/OpenQASM 3 + GPU Sim) | Donanım yoksa otomatik yüksek hızlı simülatör |

### 5.2. Evrensel Kütüphane Köprüsü: Gerektiğinde Dünyadaki Tüm Kütüphaneler (`import foreign`)
Ahsare'nin yerleşik "Everything-in-the-Box" standart çekirdeği (UI, Web, DB, CRDT, AI/Tensor, 2D/3D/Audio/Video, Kriptografi, IoT) çoğu projede harici kütüphane ihtiyacını ortadan kaldırır. **Gerek duyulduğunda** ise `ahsare-polyglot` motoru dünyadaki tüm mevcut ekosistemlerin kütüphanelerini tek satırda, sıfır manuel köprü koduyla ve **Ahsare `uses` yetenek kafesi içinde** içeri alır:

```ahsare
// İhtiyaç halinde C/C++, Rust, Python (PyPI), JS/TS (npm), JVM, .NET, Swift veya Go kütüphaneleri tek satırda:
import foreign python "scikit-learn>=1.5" as sklearn uses Accelerator
import foreign rust   "serde_json@1.0"    as serde_json
import foreign cpp    "opencv4/core.hpp"  as cv uses Accelerator
import foreign npm    "three@0.170"       as three uses Net(deny_all)

// Dış kütüphaneler Ahsare'nin yetenek sınırını aşamaz: 'three' modülü asla dosya okuyamaz veya ağa çıkamaz!
```
- **Çalışma Mekanizması:** C/C++/Rust/Swift kütüphaneleri doğrudan sıfır maliyetli yerel ABI/LLVM linkleme ile; Python/JS/JVM/.NET paketleri ise Ahsare Studio'nun gömülü mikro-köprüsü (DLPack / shared-memory / Wasm-Component) üzerinden otomatik tip üretimiyle bağlanır.

### 5.3. Yazması, Anlaması ve Yapması Ultra-Kolay Tasarım (Progressive Disclosure & Çok Dilli Projeksiyon)
Ahsare, yeni başlayan biri için Python kadar sade, Baş Sistem Mühendisi için Rust/Zig kadar güçlü olacak şekilde **Kademeli Karmaşıklık (Progressive Disclosure)** prensibiyle çalışır:

1. **Seviye 1 — 5 Dakikada İlk Uygulama (Sıfır Karmaşıklık):** Yeni başlayan geliştirici `own`, `ref`, `comptime`, `uses` veya `requires` yazmak zorunda değildir; derleyici güvenli varsayılanları otomatik çıkarır ve canlı ekranda sonucu anında gösterir:
   ```ahsare
   // Yalnızca 5 satırla çalışan, çok kullanıcılı, web/mobil/masaüstü 120 FPS uygulama:
   sync var sayac = 0

   view AnaEkran():
       VStack(padding: 24 px, gap: 12 px):
           Title("Toplam Tıklama: {sayac}")
           Button("Artır", on_click: || sayac += 1)
   ```
2. **Seviye 2 — Doğal Dil ve Görsel Ortak Yazım:** Geliştirici ister kod yazar, ister düğüm grafında veya UI bloklarında sürükle-bırak yapar, ister `intent "..."` ile Türkçe/İngilizce doğal dille ne istediğini söyleyip kanıtlı Ahsare AST'sini anında ürettirir.
3. **Seviye 3 — Anlık Çok Dilli Projeksiyon (Türkçe / İngilizce / Diğer Diller):** Kaynak kod ikili AST olduğu için, aynı `.ahsr` projesi bir geliştiricinin ekranında İngilizce anahtar kelimelerle (`fn`, `if`, `return`), diğerinin ekranında tamamen **Türkçe anahtar kelimelerle** (`işlev`, `eğer`, `döndür`) sıfır çeviri hatasıyla görüntülenip düzenlenebilir.
4. **Seviye 4 — Uzman Gücü (Yalnızca İhtiyaç Olduğunda):** `@realtime(no_alloc)`, `secret<T>`, `qubit` veya `comptime Alloc` ileri düzey sistem problemlerinde devreye girer.

### 5.4. Hibrit Yapısal Düzenleme, Web/CLI Semantik Diff ve Erişilebilirlik
- **Metin Akıcılığında Hibrit Yapısal Editör:** Projeksiyonlu editör, serbest metin yazar gibi hızlı klavye akışı, kes/yapıştır ve arama-değiştirme sunar; ifadeyi anında geçerli ikili AST düğümüne çözümler.
- **Salt-Okunur Web/CLI Semantik Diff Görüntüleyici (`ahsare-diff-viewer`):** Kod yalnızca Ahsare Studio'da düzenlenebilse de CI/CD, GitHub/GitLab PR incelemeleri ve acil terminal kontrolleri için `.ahsr` farklarını okunabilir biçimde gösteren hafif Wasm/CLI görüntüleyici sunulur.
- **Tam Erişilebilirlik (AccessKit / Screen Reader):** İkili AST doğrudan anlamsal ağaç olduğu için görme engelli geliştiricilere ham karakterler yerine doğrudan yapısal anlamı ("`transfer` fonksiyonu, 3 parametre, `USD` birimli sözleşme kanıtlandı") seslendirir.

### 5.5. Kriptografik İptal ve Yükseltme Yönetişimi (Hash Revocation Ledger)
İçerik adreslemeli depoda eski bir hash'te (`#7a1c..`) güvenlik açığı (CVE) bulunduğunda imzalı **Revocation Ledger** ilgili hash'i `REVOKED(severity, replacement_hash)` olarak işaretler. Ahsare Studio ve derleyici tek tıkla uyumlu hash yükseltmesi + SMT regresyon kanıtı çalıştırır ve kritik açığı olan hash'lerin üretim derlemesine girmesini engeller.

### 5.6. CRDT Epoch Sıkıştırma (Compaction) ve Kısmi Yetkili Senkronizasyon (Partial Sync & RLS)
- **Epoch Tombstone Compaction:** `sync var` yapılarında silinmiş kayıtların mezar taşları (tombstones) tüm aktif eşlerin gördüğü kararlı vektör saati (causal stability barrier) geçildiğinde otomatik sıkıştırılır; bellek sonsuza kadar büyümez.
- **Kısmi Alt-Graf Senkronizasyonu ve Satır Güvenliği (RLS):** Milyonlarca kayıt içeren `sync var` koleksiyonlarında her cihaz yalnızca kendi yetki filtresine (`sync_policy where row.owner_id == peer.id`) uyan alt kümeyi senkronize eder.

### 5.7. SMT Çözücü Zaman Bütçesi (`max_solver_ms: 100`) ve Sert Gerçek Zamanlı Profil (`@realtime`)
- **SMT Zaman Bütçesi (`max_solver_ms: 100`):** Z3/CVC5 bir sözleşmeyi 100 ms içinde kanıtlayamazsa derleme donmaz; kademeli olarak **çalışma zamanı sözleşme denetimi + otomatik property-based fuzzing** moduna geçer ve geliştiriciye eksik varsayımı sade dilde gösterir.
- **Sert Gerçek Zamanlı ve Gömülü Profil (`@realtime(no_alloc, max_us: 200)`):** Havacılık, tıp, otomotiv ve robotik sistemler için dinamik bellek tahsisini, `shared` (ARC) ve sınırsız döngüleri derleme anında yasaklar; `ahsare-contracts::wcet_analyzer` hedef işlemcideki **En Kötü Durum Yürütme Süresini (WCET)** matematiksel olarak garanti eder.
