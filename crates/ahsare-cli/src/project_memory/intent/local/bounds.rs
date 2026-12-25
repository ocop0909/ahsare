//! Half-open ranges use one extra endpoint so counting and complementation
//! still work at i64::MAX. No point enumeration is needed.
use super::{err, intent, json, valid_id, CliError, Project, Result, Value};

const FIRST: i128 = i64::MIN as i128;
const END: i128 = i64::MAX as i128 + 1;

#[derive(Clone, Copy)]
pub(super) struct Span(pub i128, pub i128);

impl Span {
    pub const FULL: Self = Self(FIRST, END);
    pub fn parse(token: &str) -> Result<Self> {
        let (lo, hi) = token.split_once("..").ok_or_else(|| err("E_RANGE"))?;
        let range = Self(number(lo)?, number(hi)? + 1);
        if range.empty() {
            return Err(err("E_RANGE"));
        }
        Ok(range)
    }
    pub fn empty(self) -> bool {
        self.0 >= self.1
    }
    pub fn len(self) -> i128 {
        (self.1 - self.0).max(0)
    }
    pub fn contains(self, x: i128) -> bool {
        self.0 <= x && x < self.1
    }
    pub fn intersect(self, b: Self) -> Self {
        Self(self.0.max(b.0), self.1.min(b.1))
    }
    pub fn view(self) -> Value {
        if self.empty() {
            Value::Null
        } else {
            json!([self.0 as i64, (self.1 - 1) as i64])
        }
    }
    pub fn region(self) -> String {
        if self.len() == 1 {
            self.0.to_string()
        } else {
            format!("{}..{}", self.0, self.1 - 1)
        }
    }
}

pub(super) fn number(s: &str) -> Result<i128> {
    s.parse::<i64>()
        .map(i128::from)
        .map_err(|_| err("E_INTEGER"))
}

pub(super) struct Rule {
    pub id: String,
    pub field: String,
    pub op: String,
    pub bound: i128,
    pub guard: Option<String>,
}

impl Rule {
    pub fn load(p: &Project, target: &str, describe: bool) -> Result<Self> {
        let (id, scope) = match target.split_once('[') {
            Some((id, v)) => (id, Some(v.strip_suffix(']').ok_or_else(|| err("E_SCOPE"))?)),
            None => (target, None),
        };
        let id = id
            .strip_prefix("@id:")
            .filter(|s| valid_id(s))
            .ok_or_else(|| err("E_ID"))?;
        let info = intent::threshold_info(&p.files, id)
            .map_err(CliError::Diagnostic)?
            .ok_or_else(|| err("E_THRESHOLD"))?;
        if info.arity != 1 + usize::from(info.guard.is_some()) {
            return Err(err("E_SIGNATURE"));
        }
        intent::pure(&p.files, id).map_err(CliError::Diagnostic)?;
        let guard = info.guard.map(|(key, value)| format!("{key}={value}"));
        if scope != guard.as_deref() && !(describe && scope.is_none()) {
            return Err(err("E_SCOPE use local show"));
        }
        Ok(Self {
            id: id.to_owned(),
            field: info.field,
            op: info.operator,
            bound: i128::from(info.value),
            guard,
        })
    }
    pub fn upper(&self) -> bool {
        self.op.starts_with('<')
    }
    // The accepted integer nearest to the rejected side.
    pub fn shift(&self) -> i128 {
        match self.op.as_str() {
            "<" => -1,
            ">" => 1,
            _ => 0,
        }
    }
    pub fn edge(&self) -> i128 {
        self.bound + self.shift()
    }
    pub fn side(&self, accepted: bool) -> Span {
        let cut = if self.upper() {
            self.edge() + 1
        } else {
            self.edge()
        };
        if accepted == self.upper() {
            Span(FIRST, cut)
        } else {
            Span(cut, END)
        }
    }
    pub fn input(&self, x: &str) -> String {
        let prefix = self
            .guard
            .as_ref()
            .map(|g| format!("{g},"))
            .unwrap_or_default();
        format!("{prefix}{}={x}", self.field)
    }
    pub fn peer(&self, p: &Project, target: &str) -> Result<Self> {
        let other = Self::load(p, target, false)?;
        if other.field != self.field {
            return Err(err("E_AXIS"));
        }
        Ok(other)
    }
}

pub(super) fn read(p: &Project, words: &[&str]) -> Result<Value> {
    let [action, target, tail @ ..] = words else {
        return Err(err("E_ARGS local query"));
    };
    let r = Rule::load(p, target, *action == "show")?;
    let yes = r.side(true);
    let no = r.side(false);
    let out = match (*action, tail) {
        ("show", []) => {
            json!({"field":r.field,"operator":r.op,"cutoff":r.bound as i64,"guard":r.guard,"accepted":yes.view(),"rejected":no.view()})
        }
        ("test", values) if (1..=64).contains(&values.len()) => {
            let results = values
                .iter()
                .map(|v| number(v).map(|x| yes.contains(x)))
                .collect::<Result<Vec<_>>>()?;
            json!({"answers":results})
        }
        ("count", [range]) => {
            let area = Span::parse(range)?;
            json!({"accepted":area.intersect(yes).len().to_string(),"rejected":area.intersect(no).len().to_string()})
        }
        ("nearest", [v, want]) => {
            let x = number(v)?;
            let side = r.side(want.parse().map_err(|_| err("E_BOOL"))?);
            let y = (!side.empty()).then(|| x.clamp(side.0, side.1 - 1) as i64);
            json!({"input":y})
        }
        ("edges", []) => {
            let rows = (r.bound - 1..=r.bound + 1)
                .filter(|x| Span::FULL.contains(*x))
                .map(|x| json!([x as i64, yes.contains(x)]))
                .collect::<Vec<_>>();
            json!({"cases":rows})
        }
        ("overlap", [other]) => {
            json!({"overlap":yes.intersect(r.peer(p,other)?.side(true)).view()})
        }
        ("gap", [other, area]) => {
            json!({"gap":no.intersect(r.peer(p,other)?.side(false)).intersect(Span::parse(area)?).view()})
        }
        ("implies", [other]) => {
            let diff = yes.intersect(r.peer(p, other)?.side(false));
            let x = (!diff.empty()).then(|| 0i128.clamp(diff.0, diff.1 - 1) as i64);
            json!({"implies":diff.empty(),"counterexample":x})
        }
        _ => return Err(err("E_ARGS local query")),
    };
    Ok(json!({"status":"answered","target":target,"result":out}))
}
