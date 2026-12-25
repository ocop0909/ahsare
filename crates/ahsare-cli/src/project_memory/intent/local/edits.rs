use super::{
    bounds::{number, Rule, Span},
    err, json, BTreeSet, Project, Result, Value,
};

#[derive(Default)]
pub(super) struct Batch {
    targeted: BTreeSet<String>,
    pub statements: Vec<String>,
    pub changes: Vec<Value>,
    pub skipped: Vec<String>,
    pub assertions: usize,
    failed_on_original: bool,
}

fn positive(v: &str) -> Result<i128> {
    let n = number(v)?;
    if n <= 0 {
        return Err(err("E_POSITIVE"));
    }
    Ok(n)
}

impl Batch {
    fn record(&mut self, rule: &Rule, kind: &str, spec: Option<String>) -> Result<()> {
        let target = format!("@id:{}", rule.id);
        if !self.targeted.insert(target.clone()) {
            return Err(err("E_OVERLAP target"));
        }
        if self.targeted.len() > 16 {
            return Err(err("E_LIMIT targets"));
        }
        if let Some(spec) = spec {
            self.statements.push(format!("pure {target} required"));
            self.statements.push(format!("{kind} {target} {spec}"));
            self.changes.push(json!({"target":target,"guard":rule.guard,
                "from":format!("{}{}{}",rule.field,rule.op,rule.bound),"kind":kind,"to":spec}));
        } else {
            self.skipped.push(target);
        }
        Ok(())
    }

    fn set(&mut self, rule: &Rule, value: i128) -> Result<()> {
        if !(0..=i128::from(i64::MAX)).contains(&value) {
            return Err(err("E_RANGE cutoff"));
        }
        let spec = (value != rule.bound).then(|| format!("{}{}{value}", rule.field, rule.op));
        self.record(rule, "goal", spec)
    }

    fn ensure(&mut self, r: &Rule, area: &str, want: bool) -> Result<()> {
        let opposite = r.side(!want);
        let mut pieces = Vec::new();
        if area.contains("..") {
            let delta = opposite.intersect(Span::parse(area)?);
            if !delta.empty() {
                pieces.push(delta.region());
            }
        } else {
            let points = area
                .split(',')
                .map(number)
                .collect::<Result<BTreeSet<_>>>()?;
            if points.len() > 8 {
                return Err(err("E_LIMIT points"));
            }
            pieces.extend(
                points
                    .into_iter()
                    .filter(|x| opposite.contains(*x))
                    .map(|x| x.to_string()),
            );
        }
        let spec = (!pieces.is_empty()).then(|| {
            pieces
                .iter()
                .map(|x| format!("{}=>{want}", r.input(x)))
                .collect::<Vec<_>>()
                .join("|")
        });
        self.record(r, "change", spec)
    }

    pub fn add(&mut self, p: &Project, row: &[&str]) -> Result<()> {
        let [action, target, tail @ ..] = row else {
            return Err(err("E_ARGS local row"));
        };
        let r = Rule::load(p, target, false)?;
        let value = match (*action, tail) {
            ("set", [v]) => number(v)?,
            ("scale", [factor]) => {
                let (a, b) = factor.split_once('/').ok_or_else(|| err("E_RATIO"))?;
                let numerator = number(a)?;
                if numerator < 0 {
                    return Err(err("E_RATIO"));
                }
                let denominator = positive(b)?;
                let product = r.bound * numerator;
                if product % denominator != 0 {
                    return Err(err("E_ROUNDING"));
                }
                product / denominator
            }
            ("ceil" | "floor", [step]) => {
                let by = positive(step)?;
                let adjust = if *action == "ceil" { by - 1 } else { 0 };
                (r.bound + adjust) / by * by
            }
            ("clamp", [range]) => {
                let bounds = Span::parse(range)?;
                if bounds.0 < 0 {
                    return Err(err("E_RANGE cutoff"));
                }
                r.bound.clamp(bounds.0, bounds.1 - 1)
            }
            ("tighten" | "relax", [n]) => {
                let delta = positive(n)?;
                if (*action == "tighten") == r.upper() {
                    r.bound - delta
                } else {
                    r.bound + delta
                }
            }
            ("align" | "swap", [other]) | ("offset", [other, _]) => {
                let peer = r.peer(p, other)?;
                if r.upper() != peer.upper() {
                    return Err(err("E_DIRECTION"));
                }
                if *action == "swap" {
                    self.set(&peer, r.edge() - peer.shift())?;
                }
                let offset = if *action == "offset" {
                    number(tail[1])?
                } else {
                    0
                };
                peer.edge() + offset - r.shift()
            }
            ("allow" | "deny", [area]) => return self.ensure(&r, area, *action == "allow"),
            ("require", [x, want]) => {
                let value = number(x)?;
                let result = want.parse::<bool>().map_err(|_| err("E_BOOL"))?;
                self.failed_on_original |= r.side(true).contains(value) != result;
                self.assertions += 1;
                self.statements.push(format!(
                    "after @id:{} {}=>{result}",
                    r.id,
                    r.input(&value.to_string())
                ));
                return Ok(());
            }
            _ => return Err(err("E_ARGS local edit")),
        };
        self.set(&r, value)
    }

    pub fn unchanged(&self) -> Result<Value> {
        if self.failed_on_original {
            return Err(err("E_ASSERT unchanged"));
        }
        Ok(json!({"status":"unchanged","skipped":self.skipped,"assertions":self.assertions}))
    }
}
