use super::*;

#[test]
fn turkish_recursive_fib_factorial_and_dongu_loop() {
    let src = r#"
işlev faktoriyel(n):
    eğer n <= 1:
        döndür 1
    değilse:
        döndür n * faktoriyel(n - 1)

işlev fib(n):
    eğer n <= 0:
        döndür 0
    değilse eğer n == 1:
        döndür 1
    döndür fib(n - 1) + fib(n - 2)

işlev topla_dongu(limit):
    değişken i = 1
    değişken toplam = 0
    döngü i <= limit:
        toplam += i
        i += 1
    yaz("Toplam: {toplam}")
    döndür toplam
"#;

    let mut interp = AhsareInterpreter::from_source(src).expect("Turkish program should parse");
    assert_eq!(
        interp.eval_fn("faktoriyel", &[Value::Int(5)]).unwrap(),
        Value::Int(120)
    );
    assert_eq!(
        interp.eval_fn("fib", &[Value::Int(7)]).unwrap(),
        Value::Int(13)
    );
    assert_eq!(
        interp.eval_fn("topla_dongu", &[Value::Int(10)]).unwrap(),
        Value::Int(55)
    );
    assert_eq!(interp.logs(), &["Toplam: 55".to_string()]);
}

#[test]
fn english_functions_if_else_and_interpolation() {
    let src = r#"
var bonus = 5

fn greet_score(name, score):
    let total = score + bonus
    if total >= 100 and not false:
        print("Winner {name}: {total}")
        return "gold"
    else:
        print("Player {name}: {total}")
        return "silver"
"#;

    let mut interp = AhsareInterpreter::from_source(src).expect("English program should parse");
    let res1 = interp
        .eval_fn("greet_score", &[Value::Str("Ada".into()), Value::Int(96)])
        .unwrap();
    assert_eq!(res1, Value::Str("gold".into()));

    let res2 = interp
        .eval_fn("greet_score", &[Value::Str("Alan".into()), Value::Int(40)])
        .unwrap();
    assert_eq!(res2, Value::Str("silver".into()));

    assert_eq!(
        interp.logs(),
        &["Winner Ada: 101".to_string(), "Player Alan: 45".to_string()]
    );
}

#[test]
fn dimensional_unit_algebra_and_mismatch() {
    let ok_src = r#"
fn speed():
    return 100.0 Meter / 4.0 Second

fn budget():
    let a = 100 USD
    let b = 25 USD
    return a - b

fn payload():
    return 256 Byte + 256 Byte
"#;

    let mut interp = AhsareInterpreter::from_source(ok_src).unwrap();
    let v = interp.eval_fn("speed", &[]).unwrap();
    assert_eq!(
        v,
        Value::Qty {
            raw: 25.0,
            dim: DimVec::VELOCITY,
            label: "Meter/Second".to_string()
        }
    );
    assert_eq!(v.to_string(), "25 Meter/Second");

    assert_eq!(
        interp.eval_fn("budget", &[]).unwrap(),
        Value::Qty {
            raw: 75.0,
            dim: DimVec::USD,
            label: "USD".to_string()
        }
    );
    assert_eq!(
        interp.eval_fn("payload", &[]).unwrap(),
        Value::Qty {
            raw: 512.0,
            dim: DimVec::BYTE,
            label: "Byte".to_string()
        }
    );

    // Static DimensionMismatch check: 50 Meter + 10 USD
    let bad_src = r#"
fn invalid():
    return 50 Meter + 10 USD
"#;
    let err = AhsareInterpreter::from_source(bad_src).err().unwrap();
    assert!(matches!(
        err,
        LangError::DimensionMismatch {
            left,
            right,
            op
        } if left == DimVec::METER && right == DimVec::USD && op == "+"
    ));

    // Dynamic DimensionMismatch check through unannotated parameters
    let dyn_src = r#"
fn add_any(a, b):
    return a + b
"#;
    let mut dyn_interp = AhsareInterpreter::from_source(dyn_src).unwrap();
    let dyn_err = dyn_interp
        .eval_fn(
            "add_any",
            &[
                Value::Qty {
                    raw: 50.0,
                    dim: DimVec::METER,
                    label: "Meter".into(),
                },
                Value::Qty {
                    raw: 10.0,
                    dim: DimVec::USD,
                    label: "USD".into(),
                },
            ],
        )
        .unwrap_err();
    assert!(matches!(dyn_err, LangError::DimensionMismatch { .. }));
}

#[test]
fn secret_taint_blocks_print_and_interpolation() {
    let bad_print = r#"
fn leak():
    print(secret(1234))
"#;
    assert!(matches!(
        AhsareInterpreter::from_source(bad_print),
        Err(LangError::SecretLeak(_))
    ));

    let bad_interp = r#"
işlev sizdir():
    tanım s = gizli(9999)
    tanım mesaj = "Kod: {s}"
    döndür mesaj
"#;
    assert!(matches!(
        AhsareInterpreter::from_source(bad_interp),
        Err(LangError::SecretLeak(_))
    ));

    // Dynamic secret leak through unannotated helper + constant-time equality allowed
    let dyn_secret = r#"
fn verify(pin):
    return pin == secret(4242)

fn bad_log(x):
    print(x)
"#;
    let mut interp = AhsareInterpreter::from_source(dyn_secret).unwrap();
    assert_eq!(
        interp
            .eval_fn("verify", &[Value::Secret(Box::new(Value::Int(4242)))])
            .unwrap(),
        Value::Bool(true)
    );
    let err = interp
        .eval_fn("bad_log", &[Value::Secret(Box::new(Value::Int(1234)))])
        .unwrap_err();
    assert!(matches!(err, LangError::SecretLeak(_)));
}

#[test]
fn capability_checking_enforced_across_calls() {
    let bad_cap = r#"
fn fetch() uses Net:
    return 1

fn pure_caller():
    return fetch()
"#;
    let err = AhsareInterpreter::from_source(bad_cap).err().unwrap();
    assert!(matches!(
        err,
        LangError::CapabilityViolation { fn_name, missing }
        if fn_name == "pure_caller" && missing == "NET"
    ));

    let ok_cap = r#"
işlev ag_cagir() yetki Net:
    döndür 42

fn caller() uses Net:
    return ag_cagir()
"#;
    let mut interp = AhsareInterpreter::from_source(ok_cap).unwrap();
    assert_eq!(interp.eval_fn("caller", &[]).unwrap(), Value::Int(42));
}

#[test]
fn interactive_view_button_slider_and_hot_reload_preserves_state() {
    let src_v1 = r#"
sync var sayac = 0
eşzamanlı hiz = 25

işlev artir():
    sayac += 10

ekran AnaEkran():
    VStack:
        Title("Sayaç: {sayac}")
        Badge("Aktif")
        Button("Artır +1", || sayac += 1)
        Button("Artır +10", artir())
        Button("Sıfırla", do: sayac = 0)
        Slider("Hız", hiz, 0..100)
        Progress("İlerleme", sayac, 100)
"#;

    let mut interp = AhsareInterpreter::from_source(src_v1).unwrap();
    let ui1 = interp.render_ui().unwrap();
    assert_eq!(
        ui1,
        vec![UiNode::Container {
            kind: "VStack".into(),
            children: vec![
                UiNode::Title("Sayaç: 0".into()),
                UiNode::Badge("Aktif".into()),
                UiNode::Button {
                    id: 0,
                    label: "Artır +1".into()
                },
                UiNode::Button {
                    id: 1,
                    label: "Artır +10".into()
                },
                UiNode::Button {
                    id: 2,
                    label: "Sıfırla".into()
                },
                UiNode::Slider {
                    var_name: "hiz".into(),
                    label: "Hız".into(),
                    current: 25,
                    min: 0,
                    max: 100,
                },
                UiNode::Progress {
                    label: "İlerleme".into(),
                    value: 0.0,
                    max: 100.0,
                },
            ]
        }]
    );

    // Click buttons 0 (+1) and 1 (+10)
    interp.dispatch_ui_action(0).unwrap();
    interp.dispatch_ui_action(0).unwrap();
    interp.dispatch_ui_action(1).unwrap();
    assert_eq!(interp.get_var("sayac"), Some(&Value::Int(12)));

    // Adjust slider
    interp.set_var_i64("hiz", 80);

    // Hot reload with updated UI & a new variable while preserving `sayac` (12) and `hiz` (80)
    let src_v2 = r#"
sync var sayac = 0
eşzamanlı hiz = 25
var yeni_etiket = "v2"

view AnaEkran():
    Card:
        Title("Yeni Ekran {yeni_etiket}: {sayac}")
        Text("Hız: {hiz}")
        Button("Artır +1", || sayac += 1)
        Slider("Hız", hiz, 0..100)
"#;

    interp.hot_reload_source(src_v2).unwrap();
    assert_eq!(interp.get_var("sayac"), Some(&Value::Int(12)));
    assert_eq!(interp.get_var("hiz"), Some(&Value::Int(80)));
    assert_eq!(
        interp.get_var("yeni_etiket"),
        Some(&Value::Str("v2".into()))
    );

    let ui2 = interp.render_ui().unwrap();
    assert_eq!(
        ui2,
        vec![UiNode::Container {
            kind: "Card".into(),
            children: vec![
                UiNode::Title("Yeni Ekran v2: 12".into()),
                UiNode::Text("Hız: 80".into()),
                UiNode::Button {
                    id: 0,
                    label: "Artır +1".into()
                },
                UiNode::Slider {
                    var_name: "hiz".into(),
                    label: "Hız".into(),
                    current: 80,
                    min: 0,
                    max: 100,
                },
            ]
        }]
    );
}

#[test]
fn route_dispatch_and_binary_ast_lowering() {
    let src = r#"
sync var sayac = 3

fn topla(a, b):
    let toplam = a + b
    return toplam

route GET "/api/sayac":
    return "sayac={sayac}"

rota POST "/api/artir":
    sayac += 2
    döndür "yeni={sayac}"
"#;

    let mut interp = AhsareInterpreter::from_source(src).unwrap();
    assert_eq!(interp.eval_route("GET", "/api/sayac").unwrap(), "sayac=3");
    assert_eq!(interp.eval_route("post", "/api/artir").unwrap(), "yeni=5");
    assert_eq!(interp.eval_route("GET", "/api/sayac").unwrap(), "sayac=5");

    // Unknown route returns UnknownSymbol
    assert!(matches!(
        interp.eval_route("GET", "/yok"),
        Err(LangError::UnknownSymbol(_))
    ));

    // Lower to binary .ahsr AstModule and roundtrip via ahsare_ast codec
    let module = interp.lower_to_binary_ast("demo_module");
    assert_eq!(module.name, "demo_module");
    assert_eq!(module.functions.len(), 1);
    assert_eq!(module.functions[0].name, "topla");

    let encoded = module.encode_ahsr().expect("encode_ahsr should succeed");
    assert!(encoded.starts_with(ahsare_ast::AHSR_MAGIC));
    let decoded = AstModule::decode_ahsr(&encoded).expect("decode_ahsr should succeed");
    assert_eq!(decoded, module);

    // Semantic hash is deterministic and sensitive to semantic edits
    let h1 = interp.semantic_hash();
    let interp_renamed = AhsareInterpreter::from_source(
        r#"
sync var sayac = 3

fn topla(x, y):
    let z = x + y
    return z

route GET "/api/sayac":
    return "sayac={sayac}"

rota POST "/api/artir":
    sayac += 2
    döndür "yeni={sayac}"
"#,
    )
    .unwrap();
    assert_eq!(
        module.functions[0].semantic_hash(),
        interp_renamed.lower_to_binary_ast("demo_module").functions[0].semantic_hash()
    );
    assert_ne!(
        h1,
        AhsareInterpreter::from_source("fn topla(a, b):\n    return a * b")
            .unwrap()
            .semantic_hash()
    );
}

#[test]
fn infinite_loop_safety_guard_prevents_hang() {
    let src = r#"
işlev sonsuz():
    değişken x = 0
    döngü doğru:
        x += 1
    döndür x
"#;
    let mut interp = AhsareInterpreter::from_source(src).unwrap();
    let err = interp.eval_fn("sonsuz", &[]).unwrap_err();
    assert!(matches!(err, LangError::RuntimeError(_)));
}

#[test]
fn failed_hot_reload_preserves_previous_program_and_state() {
    let src = r#"
sync var sayac = 10

ekran AnaEkran():
    HStack:
        eğer sayac > 5:
            Badge("Yüksek")
        değilse:
            Badge("Düşük")
        Button("+1", || sayac += 1)
"#;
    let mut interp = AhsareInterpreter::from_source(src).unwrap();
    interp.dispatch_ui_action(0).unwrap();
    assert_eq!(interp.vars().get("sayac"), Some(&Value::Int(11)));

    // Bad hot reload with SecretLeak must fail and leave existing state untouched
    let bad_reload = r#"
sync var sayac = 0
fn oops():
    print(secret(99))
"#;
    assert!(matches!(
        interp.hot_reload_source(bad_reload),
        Err(LangError::SecretLeak(_))
    ));
    assert_eq!(interp.get_var("sayac"), Some(&Value::Int(11)));
    let ui = interp.render_ui().unwrap();
    assert_eq!(
        ui,
        vec![UiNode::Container {
            kind: "HStack".into(),
            children: vec![
                UiNode::Badge("Yüksek".into()),
                UiNode::Button {
                    id: 0,
                    label: "+1".into()
                },
            ]
        }]
    );
}

#[test]
fn route_secret_leak_and_lex_parse_diagnostics() {
    let bad_route = r#"
rota GET "/gizli":
    döndür gizli(123)
"#;
    assert!(matches!(
        AhsareInterpreter::from_source(bad_route),
        Err(LangError::SecretLeak(_))
    ));

    let bad_lex = "var x = \"unterminated";
    assert!(matches!(
        AhsareInterpreter::from_source(bad_lex),
        Err(LangError::LexError { line: 1, .. })
    ));

    let bad_parse = "fn foo(\n    return 1";
    assert!(matches!(
        AhsareInterpreter::from_source(bad_parse),
        Err(LangError::ParseError { .. })
    ));
}

#[test]
fn model_and_yapi_defaults_instantiation_and_field_mutation() {
    let src = r#"
model Task:
    title: String
    done: Bool = false
    budget: USD = 0 USD

yapı Gorev:
    baslik: Metin
    puan: Tam = 10
    etiket = "genel"

var active_task = Task(title: "Ship v0.3")

fn update_task():
    let t = Task(title: "Test", done: true, budget: 50 USD)
    t.done = false
    t.budget += 25 USD
    return t

işlev gorev_test():
    tanım g = Gorev(baslik: "Deneme")
    g.puan += 5
    döndür "{g.baslik}:{g.puan}:{g.etiket}"

ekran TaskView():
    Text("{active_task.title}:{active_task.done}")
    Button("Complete", || active_task.done = true)
"#;

    let mut interp = AhsareInterpreter::from_source(src).unwrap();
    let t = interp.eval_fn("update_task", &[]).unwrap();
    match &t {
        Value::Model(fields) => {
            assert_eq!(fields.name(), "Task");
            assert_eq!(fields.get("title"), Some(&Value::Str("Test".into())));
            assert_eq!(fields.get("done"), Some(&Value::Bool(false)));
            assert_eq!(
                fields.get("budget"),
                Some(&Value::Qty {
                    raw: 75.0,
                    dim: DimVec::USD,
                    label: "USD".into()
                })
            );
        }
        other => panic!("Expected Value::Model, got {other:?}"),
    }
    assert_eq!(
        t.to_string(),
        "Task { budget: 75 USD, done: false, title: \"Test\" }"
    );

    assert_eq!(
        interp.eval_fn("gorev_test", &[]).unwrap(),
        Value::Str("Deneme:15:genel".into())
    );

    // UI button action mutating model field
    let ui_before = interp.render_ui().unwrap();
    assert_eq!(ui_before[0], UiNode::Text("Ship v0.3:false".into()));
    interp.dispatch_ui_action(0).unwrap();
    let ui_after = interp.render_ui().unwrap();
    assert_eq!(ui_after[0], UiNode::Text("Ship v0.3:true".into()));

    // Missing required field rejected cleanly
    let missing_req = r#"
model Task:
    title: String
    done: Bool = false

fn bad():
    return Task(done: true)
"#;
    assert!(matches!(
        AhsareInterpreter::from_source(missing_req),
        Err(LangError::RuntimeError(_))
    ));

    // Dimension mismatch on model typed field rejected statically
    let bad_dim = r#"
model Task:
    title: String
    budget: USD = 0 USD

fn bad():
    return Task(title: "X", budget: 10 Meter)
"#;
    assert!(matches!(
        AhsareInterpreter::from_source(bad_dim),
        Err(LangError::DimensionMismatch { .. })
    ));
}

#[test]
fn list_map_indexing_mutation_and_methods() {
    let src = r#"
fn test_collections():
    var nums = [10, 20, 30]
    nums[1] = 99
    nums.push(40)
    let empty_l = []

    var m = {"alpha": 1, "beta": 2}
    m["gamma"] = 3
    m["alpha"] = 10

    let s = "Merhaba Ahsare"
    let ok1 = s.contains("Ahsare")
    let ok2 = m.contains("beta")
    let keys = m.keys()
    return {
        "n0": nums[0],
        "n1": nums[1],
        "nlen": nums.len(),
        "elen": empty_l.len(),
        "ma": m["alpha"],
        "mg": m["gamma"],
        "mlen": m.len(),
        "klen": keys.len(),
        "k0": keys[0],
        "ok1": ok1,
        "ok2": ok2,
        "up": s.upper(),
        "lo": s.lower(),
        "slen": s.len(),
        "empty_map_len": {}.len(),
    }
"#;

    let mut interp = AhsareInterpreter::from_source(src).unwrap();
    let res = interp.eval_fn("test_collections", &[]).unwrap();
    match res {
        Value::Map(map) => {
            assert_eq!(map.get("n0"), Some(&Value::Int(10)));
            assert_eq!(map.get("n1"), Some(&Value::Int(99)));
            assert_eq!(map.get("nlen"), Some(&Value::Int(4)));
            assert_eq!(map.get("elen"), Some(&Value::Int(0)));
            assert_eq!(map.get("ma"), Some(&Value::Int(10)));
            assert_eq!(map.get("mg"), Some(&Value::Int(3)));
            assert_eq!(map.get("mlen"), Some(&Value::Int(3)));
            assert_eq!(map.get("klen"), Some(&Value::Int(3)));
            assert_eq!(map.get("k0"), Some(&Value::Str("alpha".into())));
            assert_eq!(map.get("ok1"), Some(&Value::Bool(true)));
            assert_eq!(map.get("ok2"), Some(&Value::Bool(true)));
            assert_eq!(map.get("up"), Some(&Value::Str("MERHABA AHSARE".into())));
            assert_eq!(map.get("lo"), Some(&Value::Str("merhaba ahsare".into())));
            assert_eq!(map.get("slen"), Some(&Value::Int(14)));
            assert_eq!(map.get("empty_map_len"), Some(&Value::Int(0)));
        }
        other => panic!("Expected Value::Map, got {other:?}"),
    }
}

#[test]
fn for_and_icin_loops_over_range_and_list() {
    let src = r#"
fn sum_range():
    var total = 0
    for i in 0..5:
        total += i
    return total

işlev liste_topla(liste):
    değişken toplam = 0
    için oge in liste:
        toplam += oge
    döndür toplam

fn find_first_gt(nums, limit):
    for n in nums:
        if n > limit:
            return n
    return -1

fn huge_range():
    var c = 0
    for i in 0..2000000:
        c += 1
    return c
"#;

    let mut interp = AhsareInterpreter::from_source(src).unwrap();
    assert_eq!(interp.eval_fn("sum_range", &[]).unwrap(), Value::Int(10));
    assert_eq!(
        interp
            .eval_fn(
                "liste_topla",
                &[Value::list(vec![
                    Value::Int(3),
                    Value::Int(7),
                    Value::Int(10)
                ])]
            )
            .unwrap(),
        Value::Int(20)
    );
    assert_eq!(
        interp
            .eval_fn(
                "find_first_gt",
                &[
                    Value::list(vec![Value::Int(2), Value::Int(9), Value::Int(15)]),
                    Value::Int(5)
                ]
            )
            .unwrap(),
        Value::Int(9)
    );
    let err = interp.eval_fn("huge_range", &[]).unwrap_err();
    assert!(matches!(err, LangError::RuntimeError(_)));
}

#[test]
fn json_encode_decode_roundtrip_and_secret_leak() {
    let ok_src = r#"
model Item:
    name: String
    qty: Int = 2
    price: USD = 5 USD

fn roundtrip():
    let item = Item(name: "Widget\n\"A\"")
    let payload = {
        "ok": true,
        "count": 42,
        "ratio": 1.5,
        "items": [1, "two", false],
        "item": item,
    }
    let encoded = json_encode(payload)
    let decoded = json_decode(encoded)
    return decoded
"#;

    let mut interp = AhsareInterpreter::from_source(ok_src).unwrap();
    let decoded = interp.eval_fn("roundtrip", &[]).unwrap();
    match decoded {
        Value::Map(m) => {
            assert_eq!(m.get("ok"), Some(&Value::Bool(true)));
            assert_eq!(m.get("count"), Some(&Value::Int(42)));
            assert_eq!(m.get("ratio"), Some(&Value::Float(1.5)));
            assert_eq!(
                m.get("items"),
                Some(&Value::list(vec![
                    Value::Int(1),
                    Value::Str("two".into()),
                    Value::Bool(false)
                ]))
            );
            match m.get("item") {
                Some(Value::Map(im)) => {
                    assert_eq!(im.get("name"), Some(&Value::Str("Widget\n\"A\"".into())));
                    assert_eq!(im.get("qty"), Some(&Value::Int(2)));
                }
                other => panic!("Expected decoded model as Map, got {other:?}"),
            }
        }
        other => panic!("Expected Value::Map, got {other:?}"),
    }

    // Static SecretLeak on json_encode(secret(...))
    let bad_static = r#"
fn leak():
    return json_encode(secret("token"))
"#;
    assert!(matches!(
        AhsareInterpreter::from_source(bad_static),
        Err(LangError::SecretLeak(_))
    ));

    // Dynamic SecretLeak when a secret is nested inside a map or passed via unannotated param
    let dyn_src = r#"
fn encode_any(v):
    return json_encode({"wrapped": v})
"#;
    let mut dyn_interp = AhsareInterpreter::from_source(dyn_src).unwrap();
    let err = dyn_interp
        .eval_fn(
            "encode_any",
            &[Value::Secret(Box::new(Value::Str("s".into())))],
        )
        .unwrap_err();
    assert!(matches!(err, LangError::SecretLeak(_)));
}

#[test]
fn builtin_table_primitives_and_math_stdlib() {
    let src = r#"
model User:
    name: String
    score: Int

fn run_demo():
    let c0 = table_count("users")
    let c1 = table_insert("users", User(name: "Ada", score: 100))
    let c2 = table_insert("users", User(name: "Alan", score: 95))
    let all = table_all("users")
    return {
        "c0": c0,
        "c1": c1,
        "c2": c2,
        "count": table_count("users"),
        "first_name": all[0].name,
        "second_score": all[1].score,
        "abs_i": abs(-17),
        "abs_usd": abs(-25 USD),
        "min_i": min(9, 4),
        "max_usd": max(10 USD, 30 USD),
    }
"#;

    let mut interp = AhsareInterpreter::from_source(src).unwrap();
    let res = interp.eval_fn("run_demo", &[]).unwrap();
    match res {
        Value::Map(m) => {
            assert_eq!(m.get("c0"), Some(&Value::Int(0)));
            assert_eq!(m.get("c1"), Some(&Value::Int(1)));
            assert_eq!(m.get("c2"), Some(&Value::Int(2)));
            assert_eq!(m.get("count"), Some(&Value::Int(2)));
            assert_eq!(m.get("first_name"), Some(&Value::Str("Ada".into())));
            assert_eq!(m.get("second_score"), Some(&Value::Int(95)));
            assert_eq!(m.get("abs_i"), Some(&Value::Int(17)));
            assert_eq!(
                m.get("abs_usd"),
                Some(&Value::Qty {
                    raw: 25.0,
                    dim: DimVec::USD,
                    label: "USD".into()
                })
            );
            assert_eq!(m.get("min_i"), Some(&Value::Int(4)));
            assert_eq!(
                m.get("max_usd"),
                Some(&Value::Qty {
                    raw: 30.0,
                    dim: DimVec::USD,
                    label: "USD".into()
                })
            );
        }
        other => panic!("Expected Value::Map, got {other:?}"),
    }
}

#[test]
fn capability_gated_file_read_and_write() {
    let pure_read = r#"
fn illegal_read(p):
    return file_read(p)
"#;
    assert!(matches!(
        AhsareInterpreter::from_source(pure_read),
        Err(LangError::CapabilityViolation { fn_name, missing })
        if fn_name == "illegal_read" && missing == "FS"
    ));

    let pure_write = r#"
fn illegal_write(p, c):
    return file_write(p, c)
"#;
    assert!(matches!(
        AhsareInterpreter::from_source(pure_write),
        Err(LangError::CapabilityViolation { fn_name, missing })
        if fn_name == "illegal_write" && missing == "FS"
    ));

    let ok_src = r#"
fn save_data(path, content) uses FileSystem:
    return file_write(path, content)

işlev oku_veri(yol) yetki FileSystem:
    döndür file_read(yol)
"#;
    let mut interp = AhsareInterpreter::from_source(ok_src).unwrap();
    let tmp_path =
        std::env::temp_dir().join(format!("ahsare_lang_v03_test_{}.txt", std::process::id()));
    let tmp_str = tmp_path.to_string_lossy().to_string();

    let wrote = interp
        .eval_fn(
            "save_data",
            &[
                Value::Str(tmp_str.clone().into()),
                Value::Str("Merhaba v0.3!".into()),
            ],
        )
        .unwrap();
    assert_eq!(wrote, Value::Bool(true));

    let read_back = interp
        .eval_fn("oku_veri", &[Value::Str(tmp_str.clone().into())])
        .unwrap();
    assert_eq!(read_back, Value::Str("Merhaba v0.3!".into()));

    let _ = std::fs::remove_file(&tmp_path);
}

#[test]
fn nested_secret_in_collections_and_models_blocked() {
    let list_leak = r#"
fn leak():
    let xs = [1, secret(2)]
    print(xs)
"#;
    assert!(matches!(
        AhsareInterpreter::from_source(list_leak),
        Err(LangError::SecretLeak(_))
    ));

    let dyn_model_leak = r#"
model Creds:
    user: String
    pin

fn show(p):
    let c = Creds(user: "ada", pin: p)
    print(c)
"#;
    let mut interp = AhsareInterpreter::from_source(dyn_model_leak).unwrap();
    let err = interp
        .eval_fn("show", &[Value::Secret(Box::new(Value::Int(9999)))])
        .unwrap_err();
    assert!(matches!(err, LangError::SecretLeak(_)));

    // Display formatting masks nested secrets instead of exposing inner text
    let mut fields = std::collections::BTreeMap::new();
    fields.insert("pin".to_string(), Value::Secret(Box::new(Value::Int(1234))));
    let m = Value::Model(crate::value::Record::new("Creds", fields));
    assert_eq!(m.to_string(), "Creds { pin: <secret> }");
    assert!(matches!(
        m.to_observable_string("test"),
        Err(LangError::SecretLeak(_))
    ));
}

#[test]
fn pure_turkish_kafe_siparis_example_ui_routes_and_hot_reload() {
    let src = r#"sayfa "☕ Ahsare Kafe":
    ciro = 0 USD
    adet = 0
    indirim = 0 USD

    başlık "☕ Ahsare Kafe — Canlı Kasa"
    rozet "Sipariş: {adet} | Brüt: {ciro} | İndirim: {indirim}"
    çubuk "Günlük Hedef (200 USD)", ciro - indirim, 200
    düğme "☕ Kahve Ekle (+12 USD)": ciro += 12 USD; adet += 1
    düğme "🥐 Kruvasan (+5 USD)": ciro += 5 USD; adet += 1
    düğme "🏷️ 2 USD İndirim": indirim += 2 USD
    düğme "🔄 Kasayı Sıfırla": ciro = 0 USD; adet = 0; indirim = 0 USD

rota GET "/api/ciro":
    "Ciro: {ciro} | Sipariş: {adet}"
"#;
    let mut interp = AhsareInterpreter::from_source(src).expect("kafe_siparis should parse");

    let ui0 = interp.render_ui().unwrap();
    assert_eq!(
        ui0,
        vec![
            UiNode::Title("☕ Ahsare Kafe — Canlı Kasa".into()),
            UiNode::Badge("Sipariş: 0 | Brüt: 0 USD | İndirim: 0 USD".into()),
            UiNode::Progress {
                label: "Günlük Hedef (200 USD)".into(),
                value: 0.0,
                max: 200.0,
            },
            UiNode::Button {
                id: 0,
                label: "☕ Kahve Ekle (+12 USD)".into(),
            },
            UiNode::Button {
                id: 1,
                label: "🥐 Kruvasan (+5 USD)".into(),
            },
            UiNode::Button {
                id: 2,
                label: "🏷️ 2 USD İndirim".into(),
            },
            UiNode::Button {
                id: 3,
                label: "🔄 Kasayı Sıfırla".into(),
            },
        ]
    );

    // Click Kahve (+12 USD, +1 adet)
    interp.dispatch_ui_action(0).unwrap();
    assert_eq!(
        interp.get_var("ciro"),
        Some(&Value::Qty {
            raw: 12.0,
            dim: DimVec::USD,
            label: "USD".into(),
        })
    );
    assert_eq!(interp.get_var("adet"), Some(&Value::Int(1)));

    // Click Kruvasan (+5 USD, +1 adet) -> 17 USD, 2
    interp.dispatch_ui_action(1).unwrap();
    assert_eq!(
        interp.get_var("ciro"),
        Some(&Value::Qty {
            raw: 17.0,
            dim: DimVec::USD,
            label: "USD".into(),
        })
    );
    assert_eq!(interp.get_var("adet"), Some(&Value::Int(2)));

    // Click 2 USD İndirim -> net progress = 15.0
    interp.dispatch_ui_action(2).unwrap();
    let ui1 = interp.render_ui().unwrap();
    assert_eq!(
        ui1[1],
        UiNode::Badge("Sipariş: 2 | Brüt: 17 USD | İndirim: 2 USD".into())
    );
    assert_eq!(
        ui1[2],
        UiNode::Progress {
            label: "Günlük Hedef (200 USD)".into(),
            value: 15.0,
            max: 200.0,
        }
    );

    // Route reflects live state declared inside `sayfa`
    assert_eq!(
        interp.eval_route("GET", "/api/ciro").unwrap(),
        "Ciro: 17 USD | Sipariş: 2"
    );

    // Hot reload preserves live `ciro`, `adet`, and `indirim`, while registering new `bahsis`
    let reloaded = r#"
sayfa "☕ Ahsare Kafe":
    ciro = 0 USD
    adet = 0
    indirim = 0 USD
    bahsis = 3 USD

    başlık "☕ Ahsare Kafe — v2"
    yazı "Bahşiş: {bahsis}"
    rozet "Sipariş: {adet} | Brüt: {ciro} | İndirim: {indirim}"
    çubuk "Günlük Hedef (200 USD)", ciro - indirim, 200
    kart:
        düğme "🔄 Kasayı Sıfırla": ciro = 0 USD; adet = 0; indirim = 0 USD
"#;
    interp.hot_reload_source(reloaded).unwrap();
    assert_eq!(
        interp.get_var("ciro"),
        Some(&Value::Qty {
            raw: 17.0,
            dim: DimVec::USD,
            label: "USD".into(),
        })
    );
    assert_eq!(interp.get_var("adet"), Some(&Value::Int(2)));
    assert_eq!(
        interp.get_var("indirim"),
        Some(&Value::Qty {
            raw: 2.0,
            dim: DimVec::USD,
            label: "USD".into(),
        })
    );
    assert_eq!(
        interp.get_var("bahsis"),
        Some(&Value::Qty {
            raw: 3.0,
            dim: DimVec::USD,
            label: "USD".into(),
        })
    );
    let ui2 = interp.render_ui().unwrap();
    assert_eq!(ui2[0], UiNode::Title("☕ Ahsare Kafe — v2".into()));
    assert_eq!(ui2[1], UiNode::Text("Bahşiş: 3 USD".into()));
    assert_eq!(
        ui2[2],
        UiNode::Badge("Sipariş: 2 | Brüt: 17 USD | İndirim: 2 USD".into())
    );

    // Reset button inside `kart:` resets all live state
    interp.dispatch_ui_action(0).unwrap();
    assert_eq!(
        interp.get_var("ciro"),
        Some(&Value::Qty {
            raw: 0.0,
            dim: DimVec::USD,
            label: "USD".into(),
        })
    );
    assert_eq!(interp.get_var("adet"), Some(&Value::Int(0)));
}

#[test]
fn pure_english_page_with_optional_parens_and_multi_stmt_buttons() {
    let src = r#"
page "☕ Cafe":
    total = 0 USD
    count = 0
    tip = 5

    heading "☕ Cafe Register"
    label "Welcome"
    badge "Orders: {count} | Total: {total}"
    meter "Daily Goal", total, 100
    slider "Tip (%)", tip, 0..30
    card:
        button "Add": total += 10 USD; count += 1
        button("Reset"):
            total = 0 USD
            count = 0

route GET "/api/total":
    "Total: {total} | Count: {count}"
"#;

    let mut interp = AhsareInterpreter::from_source(src).expect("English page should parse");
    let ui0 = interp.render_ui().unwrap();
    assert_eq!(
        ui0,
        vec![
            UiNode::Title("☕ Cafe Register".into()),
            UiNode::Text("Welcome".into()),
            UiNode::Badge("Orders: 0 | Total: 0 USD".into()),
            UiNode::Progress {
                label: "Daily Goal".into(),
                value: 0.0,
                max: 100.0,
            },
            UiNode::Slider {
                var_name: "tip".into(),
                label: "Tip (%)".into(),
                current: 5,
                min: 0,
                max: 30,
            },
            UiNode::Container {
                kind: "Card".into(),
                children: vec![
                    UiNode::Button {
                        id: 0,
                        label: "Add".into(),
                    },
                    UiNode::Button {
                        id: 1,
                        label: "Reset".into(),
                    },
                ],
            },
        ]
    );

    interp.dispatch_ui_action(0).unwrap();
    interp.dispatch_ui_action(0).unwrap();
    assert_eq!(
        interp.eval_route("GET", "/api/total").unwrap(),
        "Total: 20 USD | Count: 2"
    );

    let ui1 = interp.render_ui().unwrap();
    assert_eq!(ui1[2], UiNode::Badge("Orders: 2 | Total: 20 USD".into()));
    assert_eq!(
        ui1[3],
        UiNode::Progress {
            label: "Daily Goal".into(),
            value: 20.0,
            max: 100.0,
        }
    );

    // Indented block button resets state
    interp.dispatch_ui_action(1).unwrap();
    assert_eq!(
        interp.eval_route("GET", "/api/total").unwrap(),
        "Total: 0 USD | Count: 0"
    );

    // Hot reload preserves live state
    interp.dispatch_ui_action(0).unwrap();
    interp.hot_reload_source(src).unwrap();
    assert_eq!(
        interp.eval_route("GET", "/api/total").unwrap(),
        "Total: 10 USD | Count: 1"
    );
}

#[test]
fn bilingual_ui_keywords_parens_and_dimension_safety() {
    // Both parenthesized and unparenthesized Turkish/English UI forms + comma-action `düğme`
    let src = r#"
sayfa:
    puan = 10
    bakiye = 0 USD

    başlık("Başlık Parantezli")
    yazı("Alt metin")
    rozet("Durum: {puan}")
    çubuk("İlerleme", bakiye, 50)
    kaydırıcı("Puan", puan, 0..100)
    düğme "Artır", || bakiye += 25 USD; puan += 5

page:
    heading("Heading With Parens")
    label("Body")
    badge("OK")
    meter("Meter", 5, 10)
    slider("Level", puan, 0..10)
"#;
    let mut interp = AhsareInterpreter::from_source(src).unwrap();
    let ui = interp.render_ui().unwrap();
    assert_eq!(ui[0], UiNode::Title("Başlık Parantezli".into()));
    assert_eq!(ui[1], UiNode::Text("Alt metin".into()));
    assert_eq!(ui[2], UiNode::Badge("Durum: 10".into()));
    assert_eq!(
        ui[3],
        UiNode::Progress {
            label: "İlerleme".into(),
            value: 0.0,
            max: 50.0,
        }
    );
    assert_eq!(
        ui[4],
        UiNode::Slider {
            var_name: "puan".into(),
            label: "Puan".into(),
            current: 10,
            min: 0,
            max: 100,
        }
    );
    assert_eq!(
        ui[5],
        UiNode::Button {
            id: 0,
            label: "Artır".into(),
        }
    );
    assert_eq!(ui[6], UiNode::Title("Heading With Parens".into()));

    interp.dispatch_ui_action(0).unwrap();
    assert_eq!(interp.get_var("puan"), Some(&Value::Int(15)));
    assert_eq!(
        interp.get_var("bakiye"),
        Some(&Value::Qty {
            raw: 25.0,
            dim: DimVec::USD,
            label: "USD".into(),
        })
    );

    // Static dimension mismatch inside `sayfa` button action must still be rejected
    let bad_dim = r#"
sayfa "Hatalı":
    ciro = 0 USD
    düğme "Bozuk": ciro += 5 Meter
"#;
    assert!(matches!(
        AhsareInterpreter::from_source(bad_dim),
        Err(LangError::DimensionMismatch { .. })
    ));
}

#[test]
fn source_mapped_diagnostics_formatting() {
    let bad_lex_src = "let ok = 1\nlet bad = \"unterminated";
    let err = AhsareInterpreter::from_source(bad_lex_src).err().unwrap();
    let diag = err.format_diagnostic("demo.ahs", bad_lex_src);
    assert!(diag.contains("error: "));
    assert!(diag.contains("--> demo.ahs:2"));
    assert!(diag.contains("2 | let bad = \"unterminated"));
    assert!(diag.contains("^^^"));

    let bad_parse_src = "fn alpha():\n    let x = 1\n    fn(";
    let p_err = AhsareInterpreter::from_source(bad_parse_src).err().unwrap();
    let p_diag = p_err.format_diagnostic("syntax.ahs", bad_parse_src);
    assert!(p_diag.contains("--> syntax.ahs:3"));
    assert!(p_diag.contains("3 |     fn("));

    let dim_err = LangError::DimensionMismatch {
        left: DimVec::METER,
        right: DimVec::USD,
        op: "+".into(),
    };
    let dim_diag = dim_err.format_diagnostic("units.ahs", "");
    assert!(dim_diag.contains("error: dimension mismatch for `+`"));
    assert!(dim_diag.contains("--> units.ahs"));
    assert!(dim_diag.contains("Meter"));
    assert!(dim_diag.contains("USD"));

    let sec_diag =
        LangError::SecretLeak("cannot print secret".into()).format_diagnostic("sec.ahs", "");
    assert!(sec_diag.contains("error: secret leak detected"));
    assert!(sec_diag.contains("--> sec.ahs"));

    let cap_diag = LangError::CapabilityViolation {
        fn_name: "worker".into(),
        missing: "FS".into(),
    }
    .format_diagnostic("cap.ahs", "");
    assert!(cap_diag.contains("capability violation in `worker`"));
    assert!(cap_diag.contains("--> cap.ahs"));

    let sym_diag = LangError::UnknownSymbol("missing_fn".into()).format_diagnostic("sym.ahs", "");
    assert!(sym_diag.contains("unknown symbol `missing_fn`"));
    assert!(sym_diag.contains("--> sym.ahs"));

    let rt_diag =
        LangError::RuntimeError("division by zero".into()).format_diagnostic("rt.ahs", "");
    assert!(rt_diag.contains("error: division by zero"));
    assert!(rt_diag.contains("--> rt.ahs"));
}

#[test]
fn canonical_formatter_normalizes_indent_blanks_and_else() {
    let messy = "fn check(x):   \n\t\n\n\n  if x > 10:\t  \n      println(\"big\")  \n  elif x == 10:\n      println(\"ten\")\n  else:\n      println(\"small\")\n\n\n\n";
    let formatted = format_source(messy);
    let expected = "\
fn check(x):

    if x > 10:
        println(\"big\")
    elif x == 10:
        println(\"ten\")
    else:
        println(\"small\")
";
    assert_eq!(formatted, expected);
    // Formatting is strictly idempotent
    assert_eq!(format_source(&formatted), formatted);
}

#[test]
fn tensor_t158_bench_builtin_works_and_blocks_secrets() {
    let src = r#"
fn run_bench():
    return tensor_t158_bench(4, 64, 128)
"#;
    let mut interp = AhsareInterpreter::from_source(src).unwrap();
    let res = interp.eval_fn("run_bench", &[]).unwrap();
    match res {
        Value::Map(m) => {
            let dense_bytes = match m.get("dense_bytes") {
                Some(Value::Int(v)) => *v,
                other => panic!("Expected Int dense_bytes, got {other:?}"),
            };
            let t158_bytes = match m.get("t158_bytes") {
                Some(Value::Int(v)) => *v,
                other => panic!("Expected Int t158_bytes, got {other:?}"),
            };
            let ram_ratio = match m.get("ram_ratio") {
                Some(Value::Float(v)) => *v,
                other => panic!("Expected Float ram_ratio, got {other:?}"),
            };
            let cosine_sim = match m.get("cosine_sim") {
                Some(Value::Float(v)) => *v,
                other => panic!("Expected Float cosine_sim, got {other:?}"),
            };
            assert!(dense_bytes > t158_bytes);
            assert!(ram_ratio > 15.0);
            assert!(cosine_sim > 0.90, "cosine_sim too low: {cosine_sim}");
            assert!(matches!(m.get("dense_us"), Some(Value::Int(_))));
            assert!(matches!(m.get("tmac_us"), Some(Value::Int(_))));
            assert!(matches!(m.get("simd_backend"), Some(Value::Str(s)) if !s.is_empty()));
        }
        other => panic!("Expected Value::Map, got {other:?}"),
    }

    let bad_secret = r#"
fn bad():
    return tensor_t158_bench(secret(4), 64, 128)
"#;
    assert!(matches!(
        AhsareInterpreter::from_source(bad_secret),
        Err(LangError::SecretLeak(_))
    ));
}

#[test]
fn fib_native_example_runs_traces_and_compiles_via_aot_c99() {
    let src = include_str!("../../../examples/fib_native.ahs");

    // 1. Interpreter execution
    let mut interp = AhsareInterpreter::from_source(src).expect("fib_native.ahs should parse");
    let ret = interp.eval_fn("main", &[]).unwrap();
    assert_eq!(ret, Value::Int(70));
    assert_eq!(interp.logs(), &["fib(10) = 55, primes(<50) = 15"]);

    // 2. Execution tracer
    let trace = trace_source(src).expect("trace_source should succeed");
    assert_eq!(trace.return_value, Value::Int(70));
    assert_eq!(
        trace.logs,
        vec!["fib(10) = 55, primes(<50) = 15".to_string()]
    );
    assert!(!trace.events.is_empty());
    assert_eq!(trace.events[0].depth, 0);
    assert_eq!(trace.events[0].fn_name, "main");
    assert_eq!(trace.events[0].result, "70");
    assert!(trace
        .events
        .iter()
        .any(|e| e.fn_name == "fib" && e.depth >= 1));
    assert!(trace
        .events
        .iter()
        .any(|e| e.fn_name == "count_primes" && e.result == "15"));

    // 3. Emit C99 and compile native executable with clang -O3 -g
    let c_code = emit_general_c99(src, "examples/fib_native.ahs").expect("emit C99 should succeed");
    assert!(c_code.contains("#line "));
    assert!(c_code.contains("examples/fib_native.ahs"));
    assert!(c_code.contains("int main(void)"));

    let out_bin =
        std::env::temp_dir().join(format!("ahsare_fib_native_test_{}", std::process::id()));
    let report = compile_general_native(src, "examples/fib_native.ahs", &out_bin)
        .expect("clang native build should succeed");
    assert!(report.c_bytes > 100);
    assert!(report.binary_bytes > 1000);
    assert!(report.output_path.exists());

    let run_out = std::process::Command::new(&report.output_path)
        .output()
        .expect("compiled binary should execute");
    let _ = std::fs::remove_file(&report.output_path);
    assert!(run_out.status.success(), "native binary exited with error");
    let stdout = String::from_utf8_lossy(&run_out.stdout);
    assert_eq!(stdout.trim(), "fib(10) = 55, primes(<50) = 15");
}

#[test]
fn aot_c99_top_level_script_units_logical_ops_and_rejections() {
    let script_src = r#"
let rate: USD = 12.5 USD
mut total = 0.0 USD
for i in 1..5:
    if i % 2 == 0 and !(i == 4):
        total += rate * 2.0
    elif i == 4 || false:
        total += rate
    else:
        total += 5.0 USD
println("Total USD:", total)
"#;
    let interp = AhsareInterpreter::from_source(script_src).unwrap();
    assert_eq!(interp.logs(), &["Total USD: 47.5 USD"]);
    assert_eq!(interp.get_var("rate").unwrap().as_f64().unwrap(), 12.5);

    let out_bin = std::env::temp_dir().join(format!("ahsare_script_aot_{}", std::process::id()));
    let report = compile_general_native(script_src, "script.ahs", &out_bin).unwrap();
    let run_out = std::process::Command::new(&report.output_path)
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&report.output_path);
    assert!(run_out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&run_out.stdout).trim(),
        "Total USD: 47.5 USD"
    );

    // Static DimensionMismatch must be rejected BEFORE emitting C99
    let bad_units = "fn f():\n    return 10 USD + 5 Meter\n";
    assert!(matches!(
        emit_general_c99(bad_units, "bad_units.ahs"),
        Err(LangError::DimensionMismatch { .. })
    ));

    // Unsupported constructs return a clear RuntimeError
    let unsupported = "fn f():\n    let m = {\"a\": secret(1)}\n    return m\n";
    let err = emit_general_c99(unsupported, "map.ahs").unwrap_err();
    assert!(
        matches!(err, LangError::RuntimeError(ref msg) if msg.contains("does not yet support"))
    );
}

#[test]
fn tracer_caps_events_on_deep_recursion() {
    let deep_src = r#"
fn countdown(n: Int) -> Int:
    if n <= 0:
        return 0
    return 1 + countdown(n - 1)

fn main() -> Int:
    return countdown(300)
"#;
    let err = trace_source(deep_src).unwrap_err();
    assert!(matches!(err, LangError::RuntimeError(_)));

    // fib(15) makes 1,973 recursive calls (at safe depth <= 15); tracer caps events at 500
    let many_calls_src = r#"
fn fib(n: Int) -> Int:
    if n <= 1:
        return n
    return fib(n - 1) + fib(n - 2)

fn main() -> Int:
    return fib(15)
"#;
    let rep = trace_source(many_calls_src).unwrap();
    assert_eq!(rep.return_value, Value::Int(610));
    assert_eq!(rep.events.len(), 500);
}

#[test]
fn word_freq_and_finance_units_examples_execute_cleanly() {
    let wf_src = include_str!("../../../examples/word_freq.ahs");
    let mut wf_interp =
        AhsareInterpreter::from_source(wf_src).expect("word_freq.ahs should parse and check");
    let wf_res = wf_interp.eval_fn("main", &[]).unwrap();
    match wf_res {
        Value::Map(m) => {
            assert_eq!(m.get("top_word"), Some(&Value::Str("and".into())));
            assert_eq!(m.get("top_count"), Some(&Value::Int(3)));
            assert_eq!(m.get("unique_words"), Some(&Value::Int(10)));
        }
        other => panic!("Expected Map from word_freq.ahs, got {other:?}"),
    }
    assert!(wf_interp.logs()[0].starts_with("Word Frequency Summary: {"));

    let fin_src = include_str!("../../../examples/finance_units.ahs");
    let mut fin_interp =
        AhsareInterpreter::from_source(fin_src).expect("finance_units.ahs should parse and check");
    let fin_res = fin_interp.eval_fn("main", &[]).unwrap();
    match fin_res {
        Value::Map(m) => {
            assert_eq!(
                m.get("route"),
                Some(&Value::Str("Istanbul-Ankara Freight".into()))
            );
            assert_eq!(
                m.get("speed"),
                Some(&Value::Qty {
                    raw: 25.0,
                    dim: DimVec::VELOCITY,
                    label: "Meter/Second".into(),
                })
            );
            assert_eq!(
                m.get("cost"),
                Some(&Value::Qty {
                    raw: 9000.0,
                    dim: DimVec::USD,
                    label: "USD".into(),
                })
            );
            assert_eq!(m.get("authorized"), Some(&Value::Bool(true)));
        }
        other => panic!("Expected Map from finance_units.ahs, got {other:?}"),
    }
    assert_eq!(
        fin_interp.logs(),
        &["Route: Istanbul-Ankara Freight | Speed: 25 Meter/Second | Cost: 9000 USD | Auth: true"]
    );
}

/// Compiles `src` and asserts it is rejected with a message containing `needle`.
fn assert_rejected(src: &str, needle: &str) {
    let err = match AhsareInterpreter::from_source(src) {
        Ok(_) => panic!("program unexpectedly accepted:\n{src}"),
        Err(e) => e,
    };
    assert!(
        err.to_string()
            .to_lowercase()
            .contains(&needle.to_lowercase()),
        "expected `{needle}` in `{err}` for:\n{src}"
    );
}

/// Compiles `src` and runs `main`, returning the runtime error message.
fn run_main_err(src: &str) -> String {
    let mut interp = AhsareInterpreter::from_source(src).expect("program should compile");
    interp
        .eval_fn("main", &[])
        .expect_err("main should fail at runtime")
        .to_string()
}

#[test]
fn integer_division_and_modulo_overflow_are_runtime_errors_not_panics() {
    let div = "fn main():\n    let a = -9223372036854775807 - 1\n    return a / -1\n";
    assert!(run_main_err(div).contains("Integer overflow"));
    let rem = "fn main():\n    let a = -9223372036854775807 - 1\n    return a % -1\n";
    assert!(run_main_err(rem).contains("Integer overflow"));
    assert!(run_main_err("fn main():\n    return 1 / 0\n").contains("Division by zero"));
    assert!(run_main_err("fn main():\n    return 1 % 0\n").contains("Modulo by zero"));
}

#[test]
fn huge_range_bounds_are_a_size_error_not_an_i64_overflow_panic() {
    let src = "fn main():\n    let a = -9223372036854775807 - 1\n    let r = a..9223372036854775807\n    return r.len()\n";
    assert!(run_main_err(src).contains("Range size exceeds limit"));
    let for_src = "fn main():\n    let a = -9223372036854775807 - 1\n    for i in a..9223372036854775807:\n        println(i)\n";
    assert!(run_main_err(for_src).contains("Loop iteration limit"));
}

#[test]
fn dimension_exponent_overflow_is_rejected_statically_and_at_runtime() {
    // Statically: Meter^128 does not fit in an i8 exponent.
    let mut src = String::from("fn main():\n    let a = 2 Meter\n");
    let mut prev = "a".to_string();
    for i in 0..7 {
        src.push_str(&format!("    let b{i} = {prev} * {prev}\n"));
        prev = format!("b{i}");
    }
    src.push_str(&format!("    return {prev}\n"));
    assert_rejected(&src, "exponent overflow");

    // Dynamically, bypassing the checker: the value model never wraps or panics either.
    let big = |e: i8| Value::Qty {
        raw: 2.0,
        dim: DimVec([e, 0, 0, 0, 0, 0, 0]),
        label: "big".into(),
    };
    for op in ["*", "/"] {
        let res = value::eval_arith(op, big(100), big(if op == "*" { 100 } else { -100 }));
        assert!(
            matches!(&res, Err(LangError::RuntimeError(m)) if m.contains("overflow")),
            "{op}: {res:?}"
        );
    }
    let inv = value::eval_arith("/", Value::Int(1), big(-128));
    assert!(matches!(inv, Err(LangError::RuntimeError(_))), "{inv:?}");
    // In-range exponents still work.
    let ok = value::eval_arith("*", big(60), big(60)).unwrap();
    assert!(matches!(
        ok,
        Value::Qty {
            dim: DimVec([120, 0, 0, 0, 0, 0, 0]),
            ..
        }
    ));
}

#[test]
fn lexer_strips_bom_and_rejects_out_of_range_float_literals() {
    let mut interp = AhsareInterpreter::from_source("\u{feff}fn main():\n    return 1\n")
        .expect("a UTF-8 BOM must not break lexing");
    assert_eq!(interp.eval_fn("main", &[]).unwrap(), Value::Int(1));

    let huge = format!("fn main():\n    return 1{}.0\n", "0".repeat(400));
    assert_rejected(&huge, "out of range");
}

#[test]
fn parser_bounds_nesting_instead_of_overflowing_the_stack() {
    // On a thread with the stack a run has (the command line gives the interpreter a large
    // one): an unoptimised test build uses far larger frames than a release build, and on
    // macOS the default test thread overflowed before the parser reached its limit.
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(parser_bounds_nesting_body)
        .expect("spawn parser thread")
        .join()
        .expect("parser thread");
}

fn parser_bounds_nesting_body() {
    let deep = |open: &str, inner: &str, close: &str, n: usize| {
        format!(
            "fn main():\n    return {}{inner}{}\n",
            open.repeat(n),
            close.repeat(n)
        )
    };
    for n in [200usize, 5000] {
        assert_rejected(&deep("(", "1", ")", n), "nesting too deep");
        assert_rejected(&deep("[", "1", "]", n), "nesting too deep");
        assert_rejected(&deep("- ", "1", "", n), "nesting too deep");
        assert_rejected(&deep("not ", "true", "", n), "nesting too deep");
        assert_rejected(
            &format!("fn main():\n    return 1{}\n", " + 1".repeat(n)),
            "nesting too deep",
        );
        assert_rejected(&deep("abs(", "1", ")", n), "nesting too deep");
        let mut ifs = String::from("fn main():\n");
        for i in 0..n {
            ifs.push_str(&"    ".repeat(i + 1));
            ifs.push_str("if true:\n");
        }
        ifs.push_str(&"    ".repeat(n + 1));
        ifs.push_str("print(1)\n");
        assert_rejected(&ifs, "nesting too deep");
        let mut interp = String::from("1");
        for _ in 0..n {
            interp = format!("\"{{{interp}}}\"");
        }
        assert_rejected(
            &format!("fn main():\n    return {interp}\n"),
            "nesting too deep",
        );
    }

    // Realistic nesting is unaffected.
    let mut ok = AhsareInterpreter::from_source(&deep("(", "7", ")", 20)).unwrap();
    assert_eq!(ok.eval_fn("main", &[]).unwrap(), Value::Int(7));
    let chain = format!("fn main():\n    return 1{}\n", " + 1".repeat(60));
    let mut ok = AhsareInterpreter::from_source(&chain).unwrap();
    assert_eq!(ok.eval_fn("main", &[]).unwrap(), Value::Int(61));

    // The deepest accepted programs still lower to an AST that survives an .ahsr round trip.
    let mut nested = String::from("fn main():\n");
    for i in 0..45 {
        nested.push_str(&"    ".repeat(i + 1));
        nested.push_str("if true:\n");
    }
    nested.push_str(&"    ".repeat(46));
    nested.push_str("return 1\n");
    let interp = AhsareInterpreter::from_source(&nested).unwrap();
    let module = interp.lower_to_binary_ast("deep");
    assert_eq!(
        AstModule::decode_ahsr(&module.encode_ahsr().unwrap()).unwrap(),
        module
    );
}

#[test]
fn evaluation_depth_is_bounded_across_recursive_calls_and_nested_expressions() {
    // 60 active calls, each sitting inside 40 nested negations, used to exhaust the native stack.
    let src = format!(
        "fn f(n):\n    if n <= 0:\n        return 0\n    return {}f(n - 1)\n\nfn main():\n    return f(60)\n",
        "- ".repeat(40)
    );
    let handle = std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(move || run_main_err(&src))
        .unwrap();
    let msg = handle
        .join()
        .expect("interpreter must not overflow the stack");
    assert!(msg.contains("nesting too deep"), "{msg}");

    // Plain deep recursion within the call-depth limit keeps working.
    let ok = "fn count(n: Int) -> Int:\n    if n <= 0:\n        return 0\n    return 1 + count(n - 1)\n\nfn main() -> Int:\n    return count(60)\n";
    let mut interp = AhsareInterpreter::from_source(ok).unwrap();
    assert_eq!(interp.eval_fn("main", &[]).unwrap(), Value::Int(60));
}

#[test]
fn secrets_cannot_flow_into_non_secret_declared_types() {
    let cases = [
        // annotated binding
        "fn main():\n    let x: Int = secret(5)\n    print(x)\n",
        // annotated parameter
        "fn show(x: Int):\n    print(x)\nfn main():\n    show(secret(5))\n",
        // annotated return type
        "fn f() -> Int:\n    return secret(5)\nfn main():\n    print(f())\n",
        // annotated model field
        "model U:\n    pw: String\nfn main():\n    let u = U(pw: secret(\"x\"))\n    println(u)\n",
    ];
    for src in cases {
        let err = AhsareInterpreter::from_source(src).err();
        assert!(
            matches!(err, Some(LangError::SecretLeak(_))),
            "expected SecretLeak for:\n{src}\ngot {err:?}"
        );
    }
    // Declared secret destinations and untyped destinations are fine.
    let ok = "fn keep(x: secret(Int)) -> secret(Int):\n    return x\nfn main():\n    let t: secret(Int) = keep(secret(5))\n    return t == secret(5)\n";
    let mut interp = AhsareInterpreter::from_source(ok).unwrap();
    assert_eq!(interp.eval_fn("main", &[]).unwrap(), Value::Bool(true));
}

#[test]
fn declared_parameter_and_return_units_are_enforced() {
    assert_rejected(
        "fn f(d: Meter) -> Meter:\n    return d\nfn main():\n    return f(5 Second)\n",
        "call argument",
    );
    assert_rejected(
        "fn f(d: Meter) -> Meter:\n    return d\nfn main():\n    return f(5)\n",
        "call argument",
    );
    assert_rejected(
        "fn f() -> Meter:\n    return 5 Second\nfn main():\n    return f()\n",
        "return",
    );
    let ok = "fn f(d: Meter) -> Meter:\n    return d\nfn main():\n    return f(5 Meter)\n";
    assert!(AhsareInterpreter::from_source(ok).is_ok());
}

#[test]
fn overwriting_a_secret_is_public_only_on_the_paths_that_overwrite_it() {
    // Straight-line overwrite really does make the variable public.
    let straight = "fn main():\n    var x = secret(1)\n    x = 5\n    println(x)\n";
    let mut interp = AhsareInterpreter::from_source(straight).unwrap();
    interp.eval_fn("main", &[]).unwrap();
    assert_eq!(interp.logs(), &["5"]);

    // Within the overwriting block the value is public...
    let inner =
        "fn main():\n    var x = secret(1)\n    if true:\n        x = 5\n        println(x)\n";
    assert!(AhsareInterpreter::from_source(inner).is_ok());

    // ...but after the block the other path may still hold the secret.
    let after = "fn main():\n    var x = secret(1)\n    if true:\n        x = 5\n    println(x)\n";
    let err = AhsareInterpreter::from_source(after).err();
    assert!(matches!(err, Some(LangError::SecretLeak(_))), "{err:?}");
}

#[test]
fn duplicate_functions_parameters_and_builtin_redefinitions_are_rejected() {
    assert_rejected(
        "fn f(a):\n    return a\nfn f(a, b):\n    return a + b\nfn main():\n    return f(1, 2)\n",
        "duplicate function",
    );
    assert_rejected(
        "fn f(a, a):\n    return a\nfn main():\n    return f(1, 2)\n",
        "duplicate parameter",
    );
    assert_rejected(
        "fn max(a, b, c):\n    return a\nfn main():\n    return max(1, 2, 3)\n",
        "built-in",
    );
}

#[test]
fn model_field_defaults_cannot_bypass_capability_checks() {
    // A pure function must not reach the filesystem just by instantiating a model.
    let direct = "model M:\n    a: String = file_read(\"/etc/hostname\")\nfn main():\n    let m = M()\n    return m.a\n";
    let err = AhsareInterpreter::from_source(direct).err();
    assert!(
        matches!(err, Some(LangError::CapabilityViolation { .. })),
        "{err:?}"
    );

    let via_fn = "fn peek() uses FS:\n    return file_read(\"/etc/hostname\")\nmodel M:\n    a: String = peek()\nfn main():\n    let m = M()\n    return m.a\n";
    let err = AhsareInterpreter::from_source(via_fn).err();
    assert!(
        matches!(err, Some(LangError::CapabilityViolation { .. })),
        "{err:?}"
    );

    // Pure defaults, including calls to pure user functions, keep working.
    let pure = "fn base():\n    return 40\nmodel M:\n    a: Int = base() + 2\nfn main():\n    let m = M()\n    return m.a\n";
    let mut interp = AhsareInterpreter::from_source(pure).unwrap();
    assert_eq!(interp.eval_fn("main", &[]).unwrap(), Value::Int(42));
}

#[test]
fn program_semantic_hash_ignores_comments_blank_lines_and_line_shifts() {
    let base = "model M:\n    a: Int = 1\nsync var s = 3\nroute GET \"/x\":\n    return \"hi\"\nfn f(x):\n    return x\nview V():\n    VStack:\n        Title(\"t\")\n";
    let shifted = format!("# header comment\n\n\n{base}");
    let h1 = AhsareInterpreter::from_source(base)
        .unwrap()
        .semantic_hash();
    let h2 = AhsareInterpreter::from_source(&shifted)
        .unwrap()
        .semantic_hash();
    assert_eq!(h1, h2);
    let edited = base.replace("a: Int = 1", "a: Int = 2");
    assert_ne!(
        h1,
        AhsareInterpreter::from_source(&edited)
            .unwrap()
            .semantic_hash()
    );
}

#[test]
fn formatter_ignores_brackets_inside_nested_strings_of_interpolations() {
    let src = "fn main():\n    let m = {\"k\": 2}\n    let t = \"a{m[\"(\" ]}b\"\n    println(t)\n    return 1\n";
    let formatted = format_source(src);
    assert_eq!(formatted, src);
    assert_eq!(format_source(&formatted), formatted);
    // Brackets inside plain strings and trailing comments were already ignored.
    let plain = "fn main():\n    let a = \"(\"  # (\n    return 1\n";
    assert_eq!(
        format_source(plain),
        "fn main():\n    let a = \"(\"  # (\n    return 1\n"
    );
}

#[test]
fn aot_c99_escapes_trigraphs_and_control_characters_in_string_literals() {
    let src = "fn main() -> Int:\n    println(\"a??/b ??= \u{1}a\")\n    return 0\n";
    let c = emit_general_c99(src, "t.ahs").unwrap();
    assert!(!c.contains("??"), "unescaped trigraph start in:\n{c}");
    assert!(c.contains("a\\?\\?/b \\?\\?= \\001a"), "{c}");
}

#[test]
fn top_level_bindings_after_statements_run_in_source_order() {
    // `avg` used to be hoisted and evaluated before the loop, silently printing `6 0`.
    let src = "var total = 0\nfor x in [1, 2, 3]:\n    total += x\nlet avg = total / 3\nprintln(\"{total} {avg}\")\n";
    let interp = AhsareInterpreter::from_source(src).unwrap();
    assert_eq!(interp.logs(), &["6 2"]);

    // A binding between two prints sees the state at its own position.
    let src =
        "var n = 1\nprintln(n)\nn += 1\nlet snapshot = n\nn += 10\nprintln(\"{snapshot} {n}\")\n";
    let interp = AhsareInterpreter::from_source(src).unwrap();
    assert_eq!(interp.logs(), &["1", "2 12"]);

    // Bindings declared before the first statement are still globals visible to functions.
    let src =
        "let scale = 3\nfn scaled(v: Int) -> Int:\n    return v * scale\nprintln(scaled(2))\n";
    let interp = AhsareInterpreter::from_source(src).unwrap();
    assert_eq!(interp.logs(), &["6"]);
}

#[test]
fn global_initializers_can_call_functions_and_see_earlier_globals() {
    let src = "let base = 4\nlet doubled = twice(base)\nfn twice(v: Int) -> Int:\n    return v * 2\nfn plus_base(v: Int) -> Int:\n    return v + base\nlet shifted = plus_base(doubled)\nprintln(\"{doubled} {shifted}\")\n";
    let interp = AhsareInterpreter::from_source(src).unwrap();
    assert_eq!(interp.get_var("doubled"), Some(&Value::Int(8)));
    assert_eq!(interp.get_var("shifted"), Some(&Value::Int(12)));
    assert_eq!(interp.logs(), &["8 12"]);
}

#[test]
fn hot_reload_initializes_new_globals_with_new_functions_and_rolls_back_on_error() {
    let mut interp = AhsareInterpreter::from_source("var count = 2\n").unwrap();
    interp.set_var_i64("count", 7);

    let v2 = "var count = 2\nlet label = describe(count)\nfn describe(v: Int) -> String:\n    return \"count={v}\"\n";
    interp.hot_reload_source(v2).unwrap();
    assert_eq!(interp.get_var("count"), Some(&Value::Int(7)));
    assert_eq!(interp.get_var("label"), Some(&Value::Str("count=7".into())));

    // A failing initializer must leave the previous program and live values untouched.
    let bad = "var count = 2\nlet label = describe(count)\nlet boom = explode(1)\nfn describe(v: Int) -> String:\n    return \"count={v}\"\nfn explode(v: Int) -> Int:\n    return v / 0\n";
    assert!(interp.hot_reload_source(bad).is_err());
    assert_eq!(interp.get_var("count"), Some(&Value::Int(7)));
    assert_eq!(interp.get_var("label"), Some(&Value::Str("count=7".into())));
    assert_eq!(interp.get_var("boom"), None);
    assert!(interp.has_fn("describe"));
    assert!(!interp.has_fn("explode"));
}

/// Every `ahsare` block in docs/SPECIFICATION.md runs and prints what the document says; every
/// `ahsare-reject` block fails the static check with the error kind in its first comment.
#[test]
fn specification_examples_run_as_documented() {
    let (runs, rejects) = run_documented_examples(include_str!("../../../docs/SPECIFICATION.md"));
    assert!(runs >= 8 && rejects >= 3, "runs={runs} rejects={rejects}");
}

/// The agent guide is loaded into models as the whole language primer, so its examples must
/// run exactly as written too.
#[test]
fn agent_guide_examples_run_as_documented() {
    let (runs, _) = run_documented_examples(include_str!("../../../docs/AGENT_GUIDE.md"));
    assert!(runs >= 2, "runs={runs}");
}

/// The quick reference is what `ahsare guide` prints and what a model reads first: its program
/// runs as written, the copy in docs/ is the same text, and the table's spellings are real.
#[test]
fn quick_reference_runs_as_documented() {
    let page = crate::QUICK_REFERENCE;
    assert_eq!(
        page.replace("\r\n", "\n"),
        include_str!("../../../docs/QUICK_REFERENCE.md").replace("\r\n", "\n"),
        "docs/QUICK_REFERENCE.md and crates/ahsare-lang/src/quick_reference.md differ"
    );
    let (runs, _) = run_documented_examples(page);
    assert_eq!(runs, 1);
    let table = "xs = [1, -2, 3]\nd = {\"a\": 1}\nlet x: Int = 3\ncount = 0\n\
                 fn bump():\n    count += 1\nbump()\n\
                 print(7 / 2, d[\"k\"] else 0, \"big\" if x > 2 else \"small\", xs where it > 0, count)\n";
    let interp = AhsareInterpreter::from_source(table).expect("table spellings run");
    assert_eq!(interp.logs(), ["3 0 big [1, 3] 1"]);
}

/// The "Files and JSON" list on the quick reference page, claim by claim.
#[test]
fn quick_reference_file_and_json_lines_hold() {
    let dir = std::env::temp_dir().join(format!("ahsare_quick_ref_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("rows.txt").to_str().unwrap().replace('\\', "/");
    let missing = dir.join("none.txt").to_str().unwrap().replace('\\', "/");
    let src = format!(
        r#"fn load(name) uses FS:
    return file_read(name)
fn total(name) uses FS:
    var sum = 0
    for line in load(name).lines:
        sum += int(line.split(",")[1])
    return sum
print(file_write("{file}", "a,1\nb,2\n"))
text = file_read("{file}")
print(text.lines, "x  y z".split, total("{file}"))
try:
    file_read("{missing}")
except e:
    print("no file")
m = json_decode('{{"n": [1, 2.5, "s", true, null]}}')
print(type(m), [type(v) for v in m["n"]])
print(json_encode(m), m.contains("k"), m["k"] else 0)
"#
    );
    let interp = AhsareInterpreter::from_source(&src).expect("file and JSON lines run");
    assert_eq!(
        interp.logs(),
        [
            "true",
            r#"["a,1", "b,2"] ["x", "y", "z"] 3"#,
            "no file",
            r#"Map ["Int", "Float", "String", "Bool", "Unit"]"#,
            r#"{"n":[1,2.5,"s",true,null]} false 0"#,
        ]
    );
    // `else` does not catch a missing file, and a caller must also say `uses FS`.
    let with_else = format!("x = file_read(\"{missing}\") else \"\"\n");
    assert!(stops_with(&with_else).contains("file_read failed"));
    let no_fs = "fn load(name) uses FS:\n    return file_read(name)\nfn first(name):\n    return load(name)\nfirst(\"x\")\n";
    assert!(stops_with(no_fs).contains("FS"));
    assert!(stops_with("m = {\"a\": 1}\nm[\"k\"]\n").contains("not found"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The shapes with an instruction of their own (a lent list item, a count kept in a map, a
/// text with holes, `a[i][k]`, record fields) and the cases each leaves to the general code:
/// an index out of range or negative, a missing key, a shared map, an overflow, a Float.
#[test]
fn instruction_list_shortcuts_keep_the_general_results() {
    let src = r#"model P(x, y)
fn setx(v, r):
    r.x = v
    return v
fn grow(v, r):
    r.push(v)
    return r.len
fn count(words):
    m = {}
    for w in words:
        m[w] = (m[w] else 0) + 1
    return m
fn main_():
    ps = [P(1, 2), P(3, 4)]
    a = setx(7, ps[0])
    b = "none"
    try:
        b = setx(8, ps[5])
    except e:
        b = e
    ls = [[1], [2]]
    c = grow(5, ls[1])
    g = [[1, 2], [3, 4]]
    d = g[1][0]
    i = 0 - 1
    h = "none"
    try:
        h = g[i][i]
    except e:
        h = e
    f = "none"
    try:
        f = g[0][9]
    except e:
        f = e
    m = count(["a", "b", "a"])
    big = {"k": 9223372036854775807}
    k = "k"
    o = "none"
    try:
        big[k] = (big[k] else 0) + 1
    except e:
        o = e
    fl = {"k": 1.5}
    fl[k] = (fl[k] else 0) + 1
    t = "x{a}-{d}:{1.5}{true}{ps[0]}{ls}!"
    print(a, b, c, d)
    print(h)
    print(f)
    print(m, o, fl)
    print(t)
    print(ps, ls, big)
main_()
qs = [P(1, 2)]
n = setx(5, qs[0])
tally = {"a": 1}
key = "a"
miss = "z"
shared = tally
tally[key] = (tally[key] else 0) + 1
tally[miss] = (tally[miss] else 10) + 1
grid = [[n, 2]]
cell = grid[0][0]
line = "{n}/{cell}/{tally}/{shared}/{qs}"
print(line)
"#;
    let interp = AhsareInterpreter::from_source(src).unwrap();
    assert_eq!(
        interp.logs(),
        [
            r#"7 List index 5 out of bounds (len=2) 2 3"#,
            r#"4"#,
            r#"List index 9 out of bounds (len=2)"#,
            r#"{"a": 2, "b": 1} Integer overflow {"k": 2.5}"#,
            r#"x7-3:1.5trueP { x: 7, y: 2 }[[1], [2, 5]]!"#,
            r#"[P { x: 7, y: 2 }, P { x: 3, y: 4 }] [[1], [2, 5]] {"k": 9223372036854775807}"#,
            r#"5/5/{"a": 2, "z": 11}/{"a": 1}/[P { x: 5, y: 2 }]"#,
        ]
    );
}

fn stops_with(src: &str) -> String {
    match AhsareInterpreter::from_source(src) {
        Ok(interp) => panic!("expected an error, got output {:?}\n{src}", interp.logs()),
        Err(e) => e.to_string(),
    }
}

/// Runs the `ahsare` and `ahsare-reject` blocks of a Markdown document; returns their counts.
fn run_documented_examples(doc: &str) -> (usize, usize) {
    let spec = doc.replace("\r\n", "\n");
    let mut runs = 0;
    let mut rejects = 0;
    let mut rest = spec.as_str();
    while let Some(start) = rest.find("```ahsare") {
        let after = &rest[start + 3..];
        let header_end = after.find('\n').expect("code fence header");
        let lang = &after[..header_end];
        let body_and_more = &after[header_end + 1..];
        let end = body_and_more.find("```").expect("closing fence");
        let body = &body_and_more[..end];
        rest = &body_and_more[end + 3..];
        match lang {
            "ahsare" => {
                let (code, expected) = body
                    .split_once("# output:\n")
                    .unwrap_or_else(|| panic!("example without `# output:`:\n{body}"));
                let expected: Vec<String> = expected
                    .lines()
                    .map(|l| l.strip_prefix("# ").unwrap_or(l).to_string())
                    .collect();
                let interp = AhsareInterpreter::from_source(code)
                    .unwrap_or_else(|e| panic!("specification example failed: {e}\n{code}"));
                assert_eq!(interp.logs(), expected.as_slice(), "\n{code}");
                runs += 1;
            }
            "ahsare-reject" => {
                let kind = body
                    .lines()
                    .next()
                    .and_then(|l| l.strip_prefix("# "))
                    .expect("reject block starts with `# kind`");
                let report = crate::check_report(body, "spec.ahs");
                assert_eq!(report["ok"], false, "\n{body}");
                assert_eq!(report["diagnostics"][0]["kind"], kind, "\n{body}\n{report}");
                rejects += 1;
            }
            other => panic!("unknown code block language `{other}`"),
        }
    }
    (runs, rejects)
}
