//! Lossless flat JSON migrations. No scripts, deletes, implicit casts or IO paths in plans.
use super::{
    change, digest, read, root,
    workflow::{err, lock},
    Result, Sources,
};
use ahsare_lang::context::valid_id;
use serde::{
    de::{MapAccess, Visitor},
    Deserialize, Deserializer,
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

type Fields = BTreeMap<String, Value>;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    from: Row,
    to: Row,
    #[serde(default)]
    rename: Row,
    #[serde(default)]
    add: Row,
}

#[derive(Default)]
struct Row(Fields);
impl<'de> Deserialize<'de> for Row {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct Object;
        impl<'de> Visitor<'de> for Object {
            type Value = Row;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("flat object")
            }
            fn visit_map<A: MapAccess<'de>>(
                self,
                mut map: A,
            ) -> std::result::Result<Row, A::Error> {
                let mut fields = Fields::new();
                while let Some((name, v)) = map.next_entry::<String, Value>()? {
                    if !super::limits::migration_fields(fields.len() + 1) || !valid_id(&name) || fields.insert(name, v).is_some() {
                        return Err(serde::de::Error::custom("invalid or duplicate field"));
                    }
                }
                Ok(Row(fields))
            }
        }
        d.deserialize_map(Object)
    }
}

fn matches(ty: &Value, value: &Value) -> bool {
    match ty.as_str() {
        Some("Int") => value.is_i64(),
        Some("Bool") => value.is_boolean(),
        Some("Str") => value.is_string(),
        _ => false,
    }
}
impl Plan {
    fn mapping(&self) -> Result<BTreeMap<&str, &str>> {
        let mut keys = BTreeSet::new();
        let mut map = BTreeMap::new();
        if self.from.0.is_empty() || self.rename.0.keys().any(|k| !self.from.0.contains_key(k)) {
            return Err(err("E_SCHEMA"));
        }
        for (k, t) in &self.from.0 {
            let dest = match self.rename.0.get(k) {
                Some(v) => v.as_str().ok_or_else(|| err("E_SCHEMA"))?,
                None => k,
            };
            if !matches!(t.as_str(), Some("Str" | "Int" | "Bool"))
                || self.to.0.get(dest) != Some(t)
                || !keys.insert(dest)
            {
                return Err(err("E_SCHEMA"));
            }
            map.insert(k.as_str(), dest);
        }
        for (k, v) in &self.add.0 {
            if !keys.insert(k) || !self.to.0.get(k).is_some_and(|ty| matches(ty, v)) {
                return Err(err("E_SCHEMA"));
            }
        }
        if keys.len() != self.to.0.len() {
            return Err(err("E_SCHEMA"));
        }
        Ok(map)
    }
    fn transform(&self, data: &[u8]) -> Result<String> {
        let map = self.mapping()?;
        let rows: Vec<Row> = serde_json::from_slice(data).map_err(|_| err("E_ROWS"))?;
        let mut output = String::from("[");
        for (i, Row(row)) in rows.into_iter().enumerate() {
            if row.len() != map.len()
                || row
                    .iter()
                    .any(|(k, v)| !self.from.0.get(k).is_some_and(|ty| matches(ty, v)))
            {
                return Err(err(&format!("E_ROW {i}")));
            }
            let mut next = self.add.0.clone();
            for (k, v) in row {
                next.insert(map[k.as_str()].into(), v);
            }
            if i != 0 {
                output.push(',');
            }
            output.push_str(&json!(next).to_string());
            if output.len() > (4 << 20) - 2 {
                return Err(err("E_LIMIT migration"));
            }
        }
        output.push_str("]\n");
        Ok(output)
    }
}

pub fn command(args: &[String]) -> Result<()> {
    let words: Vec<_> = args.iter().map(String::as_str).collect();
    let usage = || err("E_ARGS migrate PLAN.json DATA.json [--apply REV]");
    let [plan, data, tail @ ..] = words.as_slice() else {
        return Err(usage());
    };
    if plan == data
        || ![plan, data]
            .iter()
            .all(|p| p.strip_suffix(".json").is_some_and(valid_id))
    {
        return Err(usage());
    }
    let apply = match tail {
        [] => None,
        ["--apply", rev] => Some(*rev),
        _ => return Err(usage()),
    };
    let _guard = apply.map(|_| lock()).transpose()?;
    let root = root()?;
    let load = |name: &str, limit| -> Result<Vec<u8>> {
        let path = root.join(name);
        crate::exclusions::check_root(&root, &path)?;
        if !std::fs::symlink_metadata(&path)?.is_file() || path.canonicalize()? != path {
            return Err(err("E_WRITE path"));
        }
        read(&path, limit)
    };
    let schema = load(plan, 65536)?;
    let bytes = load(data, 4 << 20)?;
    let spec: Plan = serde_json::from_slice(&schema).map_err(|_| err("E_SCHEMA"))?;
    let result = spec.transform(&bytes)?;
    let revision = digest(
        format!(
            "migration/v1 {plan} {data} {} {}",
            digest(&schema),
            digest(&bytes)
        )
        .as_bytes(),
    );
    if let Some(rev) = apply {
        if rev != revision {
            return Err(err("E_STALE"));
        }
        let old = String::from_utf8(bytes).map_err(|_| err("E_ROWS"))?;
        let before = Sources::from([((*data).into(), old)]);
        let writes = Sources::from([((*data).into(), result)]);
        change::transact(
            &root,
            &before,
            &writes,
            || {
                if load(plan, 65536)? != schema {
                    return Err(err("E_STALE"));
                }
                Ok(())
            },
            None,
        )?;
        println!("{}", json!({"applied":rev}));
    } else {
        println!(
            "{{\"revision\":\"{revision}\",\"schema\":{},\"rows\":{}}}",
            json!(spec.to.0),
            result.trim_end()
        );
    }
    Ok(())
}
