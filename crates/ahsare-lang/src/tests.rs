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
        .eval_fn(
            "greet_score",
            &[Value::Str("Ada".into()), Value::Int(96)],
        )
        .unwrap();
    assert_eq!(res1, Value::Str("gold".into()));

    let res2 = interp
        .eval_fn(
            "greet_score",
            &[Value::Str("Alan".into()), Value::Int(40)],
        )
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
        Value::Model { name, fields } => {
            assert_eq!(name, "Task");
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
    for i in 0..1000000:
        c += 1
    return c
"#;

    let mut interp = AhsareInterpreter::from_source(src).unwrap();
    assert_eq!(interp.eval_fn("sum_range", &[]).unwrap(), Value::Int(10));
    assert_eq!(
        interp
            .eval_fn(
                "liste_topla",
                &[Value::List(vec![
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
                    Value::List(vec![Value::Int(2), Value::Int(9), Value::Int(15)]),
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
                Some(&Value::List(vec![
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
        .eval_fn("encode_any", &[Value::Secret(Box::new(Value::Str("s".into())))])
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
    let tmp_path = std::env::temp_dir().join(format!(
        "ahsare_lang_v03_test_{}.txt",
        std::process::id()
    ));
    let tmp_str = tmp_path.to_string_lossy().to_string();

    let wrote = interp
        .eval_fn(
            "save_data",
            &[Value::Str(tmp_str.clone()), Value::Str("Merhaba v0.3!".into())],
        )
        .unwrap();
    assert_eq!(wrote, Value::Bool(true));

    let read_back = interp
        .eval_fn("oku_veri", &[Value::Str(tmp_str.clone())])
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
    let m = Value::Model {
        name: "Creds".to_string(),
        fields,
    };
    assert_eq!(m.to_string(), "Creds { pin: <secret> }");
    assert!(matches!(
        m.to_observable_string("test"),
        Err(LangError::SecretLeak(_))
    ));
}

#[test]
fn pure_turkish_kafe_siparis_example_ui_routes_and_hot_reload() {
    let src = include_str!("../../../examples/kafe_siparis.ahs");
    let mut interp = AhsareInterpreter::from_source(src).expect("kafe_siparis.ahs should parse");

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
    assert_eq!(
        ui1[2],
        UiNode::Badge("Orders: 2 | Total: 20 USD".into())
    );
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
