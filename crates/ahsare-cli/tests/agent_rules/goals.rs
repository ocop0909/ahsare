use super::*;

fn json_out(s:&Shop,args:&[&str])->Value{
    serde_json::from_str(&s.ok(args)).unwrap()
}

const CALLERS:&str="# @id S\nfn ship(p: Bool, n: Int) -> Bool:\n    return p and n >= 500\n# @id V\nfn vip(n: Int) -> Bool:\n    return ship(true,n)\n# @id D\nfn deal(n: Int) -> Bool:\n    return vip(n)\n";

#[test]
fn goal_replay_and_version_comparison(){
    let s=Shop::new();
    s.ok(&["behavior","record","@id:S","v1"]);
    s.fail(&["behavior","record","@id:S","v1"],"E_EXISTS");
    s.fail(&["goal","@id:S","n>300"],"E_GOAL");
    s.fail(&["goal","@id:S","n>=500"],"E_UNCHANGED");
    s.fail(&["goal","@id:S","n>=299"],"E_NEVER");
    let preview=json_out(&s,&["goal","@id:S","n>=300","--tests","--json","--save"]);
    let rows=preview["tests"].as_array().unwrap();
    for n in [299,300,301,499,500,501]{
        let r=rows.iter().find(|row| row["input"]==format!("p=true,n={n}")).unwrap();
        assert_eq!(r["before"],(n>=500).to_string());
        assert_eq!(r["after"],(n>=300).to_string());
    }
    s.ok(&["change","--apply",preview["revision"].as_str().unwrap()]);
    s.ok(&["behavior","record","@id:S","v2"]);
    assert_eq!(json_out(&s,&["behavior","versions","@id:S"]),json!(["v1","v2"]));
    let comparison=json_out(&s,&["behavior","compare","@id:S","v1","v2"]);
    assert_eq!(comparison["same"],false);
    assert_eq!(comparison["differences"].as_array().unwrap().len(),1);
    let replay=json_out(&s,&["behavior","replay","@id:S","v1"]);
    assert_eq!(replay["cases"].as_array().unwrap(),&preview["tests"].as_array().unwrap().iter().map(|r|{
        let mut value=r.clone();value.as_object_mut().unwrap().remove("id");value
    }).collect::<Vec<_>>());
    s.ok(&["undo"]);
    assert_eq!(json_out(&s,&["behavior","replay","@id:S","v1"])["changed"],0);
}

#[test]
fn explain_and_repair_callers(){
    let s=Shop::new();
    s.put("main.ahs",CALLERS);
    let path=json_out(&s,&["behavior","origin","@id:D","@id:S"]);
    assert_eq!(path,json!(["main.ahs:deal","main.ahs:vip","main.ahs:ship"]));
    s.fail(&["behavior","origin","@id:S","@id:D"],"E_UNRELATED");
    s.fail(&["goal","@id:S","n>=300","--strict"],"via=");
    s.ok(&["behavior","record","@id:D","old"]);
    let args=["goal","@id:S","n>=300","--repair"];
    let draft=json_out(&s,&[&args[..],&["--json"]].concat());
    assert_eq!(draft["edits"][1]["kind"],"repair");
    assert_eq!(draft["proofs"],3);
    s.apply(&args);
    assert_eq!(json_out(&s,&["behavior","replay","@id:D","old"])["changed"],0);
    s.ok(&["undo"]);
    assert_eq!(s.read("main.ahs"),CALLERS);
}

#[test]
fn formula_and_inherit_are_typed(){
    let s=Shop::new();
    let src=s.read("main.ahs")+"# @id A\nfn alt(p: Bool, n: Int) -> Bool:\n    return n >= 8\n# @id F\nfn fee(x: Int) -> Int:\n    return x * 2\n";
    s.put("main.ahs",&src);
    s.put("plan","formula @id:F 3,2\ninherit @id:A @id:S");
    let draft=json_out(&s,&["change","plan","--json"]);
    assert_eq!(draft["proofs"],1);
    s.apply(&["change","plan"]);
    let result=s.read("main.ahs");
    assert!(result.contains("return ship(p, n)") && result.contains("return x * 3 + 2"));
    s.apply(&["goal","@id:S","n>=300"]);
    let groups=json_out(&s,&["agent","native","pack","@id:A","@id:S"]);
    assert_eq!(groups[0][0],json!(["@id:A","@id:S"]));
    s.put("plan","formula @id:S 5,2");
    s.fail(&["change","plan"],"E_FORMULA");
    s.put("plan","inherit @id:A @id:A");
    s.fail(&["change","plan"],"E_PARENT");
}

#[test]
fn native_plans_and_transitive_ownership(){
    let s=Shop::new();
    s.put("main.ahs",CALLERS);
    let spec="p=true,n=300..499=>true";
    assert!(s.ok(&["agent","native","context","@id:S"]).contains("ship"));
    let menu=json_out(&s,&["agent","native","grammar","@id:S",spec,"p=false,n=0=>true"]);
    assert_eq!(menu["enum"],json!([format!("change @id:S {spec}")]));
    let draft=json_out(&s,&["agent","native","preview","@id:S",spec]);
    assert_eq!(draft,json_out(&s,&["change","@id:S",spec,"--json"]));
    s.ok(&["team","assign","blue","@id:D"]);
    s.fail(&["team","assign","red","@id:S","@id:D"],"E_OWNED");
    assert_eq!(json_out(&s,&["team","list"]),json!({"D":"blue"}));
    let args=["change","@id:S",spec,"--apply",draft["revision"].as_str().unwrap()];
    s.fail(&args,"E_OWNED");
    assert_eq!(s.read("main.ahs"),CALLERS);
    s.ok(&["team","release","blue","@id:D"]);
    s.ok(&args);
}

#[test]
fn json_migration_checks_every_row_and_undo(){
    let s=Shop::new();
    s.put("plan.json",r#"{"from":{"id":"Int","x":"Str"},"to":{"id":"Int","name":"Str","vip":"Bool"},"rename":{"x":"name"},"add":{"vip":false}}"#);
    let args=["migrate","plan.json","users.json"];
    let rows=r#"[{"id":7,"x":"A"}]"#;
    s.put("users.json",rows);
    let result=json_out(&s,&args);
    assert_eq!(result["rows"],json!([{"id":7,"name":"A","vip":false}]));
    let rev=result["revision"].as_str().unwrap();
    let apply=[&args[..],&["--apply",rev]].concat();
    s.put("users.json",r#"[{"id":7,"x":"A"},{"id":8,"x":1}]"#);
    s.fail(&args,"E_ROW 1");
    s.put("users.json",r#"[{"id":7,"id":8,"x":"A"}]"#);
    s.fail(&args,"E_ROWS");
    s.put("users.json","[]");
    s.fail(&apply,"E_STALE");
    s.put("users.json",rows);
    s.ok(&apply);
    assert_eq!(serde_json::from_str::<Value>(&s.read("users.json")).unwrap(),result["rows"]);
    s.ok(&["undo"]);
    assert_eq!(s.read("users.json"),rows);
    s.put("plan.json",r#"{"from":{"a":"Int","b":"Int"},"to":{"a":"Int"},"rename":{"b":"a"}}"#);
    s.fail(&args,"E_SCHEMA");
    s.fail(&["migrate","plan.json","../users.json"],"E_ARGS");
}

#[test]
fn mcp_only_applies_approved_request_once(){
    let s=Shop::new();
    let draft=json_out(&s,&["goal","@id:S","n>=300","--save","--json"]);
    let rev=draft["revision"].as_str().unwrap();
    let call=|args:Value|json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"ahsare_apply","arguments":args}});
    let right=call(json!({"revision":rev}));
    let wrong=call(json!({"revision":"bad"}));
    let extra=call(json!({"revision":rev,"path":"main.ahs"}));
    let old=s.read("main.ahs");
    let plain=s.run(&["mcp"],&format!("{right}\n"));
    assert!(serde_json::from_slice::<Value>(&plain.stdout).unwrap().get("error").is_some());
    assert_eq!(s.read("main.ahs"),old);
    let list=json!({"jsonrpc":"2.0","id":2,"method":"tools/list"});
    let out=s.run(&["mcp","--allow-apply",rev],&format!("{list}\n{wrong}\n{extra}\n{right}\n{right}\n"));
    assert!(out.status.success(),"{out:?}");
    let rows:Vec<Value>=String::from_utf8(out.stdout).unwrap().lines().map(|line|serde_json::from_str(line).unwrap()).collect();
    assert_eq!(rows.len(),5);
    assert!(rows[0]["result"]["tools"].as_array().unwrap().iter().any(|t|t["name"]=="ahsare_apply"));
    for i in [1,2,4] {assert_eq!(rows[i]["result"]["isError"],true);}
    assert_eq!(rows[3]["result"]["content"][0]["text"],format!("applied {rev}"));
    assert_ne!(s.read("main.ahs"),old);
    s.ok(&["undo"]);
    assert_eq!(s.read("main.ahs"),old);
}
