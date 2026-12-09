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
