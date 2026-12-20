//! The decision procedure behind `ahsare prove` (see `docs/DESIGN_V15.md`): satisfiability of
//! formulas over linear integer arithmetic, with no quantifiers.
//!
//! A formula is a tree of `and` / `or` over three kinds of atom: `t <= 0`, `t == 0` and
//! `t != 0`, where `t` is a sum of whole-number multiples of variables plus a constant
//! ([`Lin`]). [`solve`] answers [`Sat::Unsat`] only when no assignment of whole numbers makes
//! every formula true, and a [`Sat::Sat`] answer carries such an assignment, which is checked
//! against the formulas before it is given out. Anything it cannot settle within its budget
//! is [`Sat::Unknown`]. The prover relies on exactly that: a claim is "proved" only on
//! `Unsat`, and a counterexample is shown only after the program itself has been run on it.
//!
//! How: the `or`s are split case by case; in each case equalities are removed by exact
//! substitution (a unimodular change of variables when no coefficient is 1), and the
//! inequalities are decided by the Omega test (W. Pugh, 1991): Fourier-Motzkin elimination
//! that is exact on the integers when one of the two coefficients is 1, and otherwise goes
//! through the "dark shadow" and "splinters".

use std::collections::HashMap;

/// A variable of the solver.
pub(crate) type Var = u32;

/// Largest magnitude a coefficient or constant may reach; past it a term is refused, so no
/// later product can leave `i128`.
const MAGNITUDE: i128 = 1 << 100;

/// `c1*x1 + c2*x2 + ... + k`, with the variables in ascending order and no zero coefficient.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Lin {
    pub terms: Terms,
    pub k: i128,
}

/// The terms of a [`Lin`]: a list whose storage is kept for the next term list when it is
/// dropped. A question builds and drops millions of short term lists, and taking storage
/// from this pool costs far less than asking the allocator each time.
#[derive(Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Terms(Vec<(Var, i128)>);

/// Most term lists the pool keeps, and the largest storage it keeps.
const POOL_LISTS: usize = 4096;
const POOL_ROOM: usize = 64;

thread_local! {
    static POOL: std::cell::RefCell<Vec<Vec<(Var, i128)>>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

impl Terms {
    pub fn with_capacity(n: usize) -> Terms {
        let mut v = POOL
            .try_with(|p| p.borrow_mut().pop())
            .ok()
            .flatten()
            .unwrap_or_default();
        if v.capacity() < n {
            v.reserve_exact(n);
        }
        Terms(v)
    }
}

impl Drop for Terms {
    fn drop(&mut self) {
        let cap = self.0.capacity();
        if cap == 0 || cap > POOL_ROOM {
            return;
        }
        let mut v = std::mem::take(&mut self.0);
        v.clear();
        let _ = POOL.try_with(|p| {
            let mut p = p.borrow_mut();
            if p.len() < POOL_LISTS {
                p.push(v);
            }
        });
    }
}

impl Clone for Terms {
    fn clone(&self) -> Terms {
        let mut out = Terms::with_capacity(self.0.len());
        out.0.extend_from_slice(&self.0);
        out
    }
}

impl std::ops::Deref for Terms {
    type Target = Vec<(Var, i128)>;
    fn deref(&self) -> &Vec<(Var, i128)> {
        &self.0
    }
}

impl std::ops::DerefMut for Terms {
    fn deref_mut(&mut self) -> &mut Vec<(Var, i128)> {
        &mut self.0
    }
}

impl<'a> IntoIterator for &'a Terms {
    type Item = &'a (Var, i128);
    type IntoIter = std::slice::Iter<'a, (Var, i128)>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl<'a> IntoIterator for &'a mut Terms {
    type Item = &'a mut (Var, i128);
    type IntoIter = std::slice::IterMut<'a, (Var, i128)>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter_mut()
    }
}

impl From<Vec<(Var, i128)>> for Terms {
    fn from(v: Vec<(Var, i128)>) -> Terms {
        Terms(v)
    }
}

impl FromIterator<(Var, i128)> for Terms {
    fn from_iter<I: IntoIterator<Item = (Var, i128)>>(iter: I) -> Terms {
        let iter = iter.into_iter();
        let mut out = Terms::with_capacity(iter.size_hint().0);
        out.0.extend(iter);
        out
    }
}

fn within(n: i128) -> Option<i128> {
    (n.abs() <= MAGNITUDE).then_some(n)
}

impl Lin {
    pub fn konst(k: i128) -> Lin {
        Lin {
            terms: Terms::default(),
            k,
        }
    }

    pub fn var(v: Var) -> Lin {
        Lin {
            terms: vec![(v, 1)].into(),
            k: 0,
        }
    }

    /// The value, when the term has no variable.
    pub fn as_const(&self) -> Option<i128> {
        self.terms.is_empty().then_some(self.k)
    }

    /// `self + c * other`; `None` when a number leaves the range the solver works in.
    pub fn add_scaled(&self, other: &Lin, c: i128) -> Option<Lin> {
        let mut terms = Terms::with_capacity(self.terms.len() + other.terms.len());
        let (mut i, mut j) = (0, 0);
        while i < self.terms.len() || j < other.terms.len() {
            let left = self.terms.get(i);
            let right = other.terms.get(j);
            let (v, coef) = match (left, right) {
                (Some(&(lv, lc)), Some(&(rv, rc))) if lv == rv => {
                    i += 1;
                    j += 1;
                    (lv, lc.checked_add(rc.checked_mul(c)?)?)
                }
                (Some(&(lv, lc)), Some(&(rv, _))) if lv < rv => {
                    i += 1;
                    (lv, lc)
                }
                (Some(&(lv, lc)), None) => {
                    i += 1;
                    (lv, lc)
                }
                (_, Some(&(rv, rc))) => {
                    j += 1;
                    (rv, rc.checked_mul(c)?)
                }
                (None, None) => break,
            };
            if coef != 0 {
                terms.push((v, within(coef)?));
            }
        }
        let k = within(self.k.checked_add(other.k.checked_mul(c)?)?)?;
        Some(Lin { terms, k })
    }

    /// `a * self + c * other`, built in one pass; `None` exactly where `self.scale(a)` and
    /// then `add_scaled(other, c)` would give `None`.
    pub fn scale_add(&self, a: i128, other: &Lin, c: i128) -> Option<Lin> {
        let mut terms = Terms::with_capacity(self.terms.len() + other.terms.len());
        let (mut i, mut j) = (0, 0);
        let scaled = |lc: i128| -> Option<i128> {
            let v = lc.checked_mul(a)?;
            if v == 0 {
                Some(0)
            } else {
                within(v)
            }
        };
        while i < self.terms.len() || j < other.terms.len() {
            let left = self.terms.get(i);
            let right = other.terms.get(j);
            let (v, coef) = match (left, right) {
                (Some(&(lv, lc)), Some(&(rv, rc))) if lv == rv => {
                    i += 1;
                    j += 1;
                    (lv, scaled(lc)?.checked_add(rc.checked_mul(c)?)?)
                }
                (Some(&(lv, lc)), Some(&(rv, _))) if lv < rv => {
                    i += 1;
                    (lv, scaled(lc)?)
                }
                (Some(&(lv, lc)), None) => {
                    i += 1;
                    (lv, scaled(lc)?)
                }
                (_, Some(&(rv, rc))) => {
                    j += 1;
                    (rv, rc.checked_mul(c)?)
                }
                (None, None) => break,
            };
            if coef != 0 {
                terms.push((v, within(coef)?));
            }
        }
        let ak = within(self.k.checked_mul(a)?)?;
        let k = within(ak.checked_add(other.k.checked_mul(c)?)?)?;
        Some(Lin { terms, k })
    }

    pub fn add(&self, other: &Lin) -> Option<Lin> {
        self.add_scaled(other, 1)
    }

    pub fn sub(&self, other: &Lin) -> Option<Lin> {
        self.add_scaled(other, -1)
    }

    pub fn scale(&self, c: i128) -> Option<Lin> {
        Lin::konst(0).add_scaled(self, c)
    }

    pub fn neg(&self) -> Option<Lin> {
        self.scale(-1)
    }

    pub fn add_const(&self, c: i128) -> Option<Lin> {
        let mut out = self.clone();
        out.k = within(out.k.checked_add(c)?)?;
        Some(out)
    }

    pub fn coef(&self, v: Var) -> i128 {
        self.terms
            .binary_search_by_key(&v, |t| t.0)
            .map_or(0, |i| self.terms[i].1)
    }

    /// The value under `model`; a variable the model does not name counts as 0.
    pub fn eval(&self, model: &Model) -> Option<i128> {
        let mut sum = self.k;
        for &(v, c) in &self.terms {
            sum = sum.checked_add(c.checked_mul(model.get(&v).copied().unwrap_or(0))?)?;
        }
        Some(sum)
    }

    /// The term with `x` replaced by `by`.
    fn substitute(&self, x: Var, by: &Lin) -> Option<Lin> {
        let c = self.coef(x);
        if c == 0 {
            return Some(self.clone());
        }
        let mut rest = self.clone();
        rest.terms.retain(|t| t.0 != x);
        rest.add_scaled(by, c)
    }
}

/// A formula in negation normal form.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Form {
    True,
    False,
    /// `t <= 0`
    Le(Lin),
    /// `t == 0`
    Eq(Lin),
    /// `t != 0`
    Ne(Lin),
    And(Vec<Form>),
    Or(Vec<Form>),
}

impl Form {
    /// `a <= b`, or `None` past the solver's number range.
    pub fn le(a: &Lin, b: &Lin) -> Option<Form> {
        Some(Form::Le(a.sub(b)?).simplified())
    }

    /// `a < b`
    pub fn lt(a: &Lin, b: &Lin) -> Option<Form> {
        Some(Form::Le(a.sub(b)?.add_const(1)?).simplified())
    }

    /// `a == b`
    pub fn eq(a: &Lin, b: &Lin) -> Option<Form> {
        Some(Form::Eq(a.sub(b)?).simplified())
    }

    /// The atom decided, when it has no variable.
    fn simplified(self) -> Form {
        let decided = match &self {
            Form::Le(l) => l.as_const().map(|k| k <= 0),
            Form::Eq(l) => l.as_const().map(|k| k == 0),
            Form::Ne(l) => l.as_const().map(|k| k != 0),
            _ => None,
        };
        match decided {
            Some(true) => Form::True,
            Some(false) => Form::False,
            None => self,
        }
    }

    pub fn and(parts: Vec<Form>) -> Form {
        let mut out = Vec::with_capacity(parts.len());
        for p in parts {
            match p.settled() {
                Form::True => {}
                Form::False => return Form::False,
                Form::And(inner) => out.extend(inner),
                other => out.push(other),
            }
        }
        match out.len() {
            0 => Form::True,
            1 => out.pop().unwrap_or(Form::True),
            _ => Form::And(out),
        }
    }

    pub fn or(parts: Vec<Form>) -> Form {
        let mut out = Vec::with_capacity(parts.len());
        for p in parts {
            match p.settled() {
                Form::False => {}
                Form::True => return Form::True,
                Form::Or(inner) => out.extend(inner),
                other => out.push(other),
            }
        }
        match out.len() {
            0 => Form::False,
            1 => out.pop().unwrap_or(Form::False),
            _ => Form::Or(out),
        }
    }

    /// An atom with no unknown in it, as `True` or `False` (`2 != 0` is `True`); anything
    /// else as it is. A fact such as "the positions differ by 1, or the elements are equal"
    /// is then no choice for the solver to make.
    fn settled(self) -> Form {
        let value = match &self {
            Form::Le(l) => l.as_const().map(|k| k <= 0),
            Form::Eq(l) => l.as_const().map(|k| k == 0),
            Form::Ne(l) => l.as_const().map(|k| k != 0),
            _ => None,
        };
        match value {
            Some(true) => Form::True,
            Some(false) => Form::False,
            None => self,
        }
    }

    /// The negation, pushed down to the atoms.
    pub fn not(&self) -> Form {
        match self {
            Form::True => Form::False,
            Form::False => Form::True,
            // not (t <= 0)  is  t >= 1  is  -t + 1 <= 0. Terms stay within MAGNITUDE, so the
            // negation and the +1 cannot leave i128.
            Form::Le(l) => Form::Le(Lin {
                terms: l.terms.iter().map(|&(v, c)| (v, -c)).collect(),
                k: -l.k + 1,
            }),
            Form::Eq(l) => Form::Ne(l.clone()),
            Form::Ne(l) => Form::Eq(l.clone()),
            Form::And(parts) => Form::or(parts.iter().map(Form::not).collect()),
            Form::Or(parts) => Form::and(parts.iter().map(Form::not).collect()),
        }
    }

    /// Whether the formula holds under `model` (`None`: a number left `i128`).
    pub fn holds(&self, model: &Model) -> Option<bool> {
        Some(match self {
            Form::True => true,
            Form::False => false,
            Form::Le(l) => l.eval(model)? <= 0,
            Form::Eq(l) => l.eval(model)? == 0,
            Form::Ne(l) => l.eval(model)? != 0,
            Form::And(parts) => {
                for p in parts {
                    if !p.holds(model)? {
                        return Some(false);
                    }
                }
                true
            }
            Form::Or(parts) => {
                for p in parts {
                    if p.holds(model)? {
                        return Some(true);
                    }
                }
                false
            }
        })
    }

    /// Every variable of the formula, into `out`.
    pub fn vars(&self, out: &mut Vec<Var>) {
        match self {
            Form::True | Form::False => {}
            Form::Le(l) | Form::Eq(l) | Form::Ne(l) => out.extend(l.terms.iter().map(|t| t.0)),
            Form::And(parts) | Form::Or(parts) => parts.iter().for_each(|p| p.vars(out)),
        }
    }
}

/// The answer of [`solve_counting`].
#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::enum_variant_names)]
pub(crate) enum Sat {
    /// No whole numbers make every formula true.
    Unsat,
    /// These do (a variable that is not named may be 0).
    Sat(Model),
    /// Not settled within the budget, or a number left the range.
    Unknown,
}

fn gcd(a: i128, b: i128) -> i128 {
    let (mut a, mut b) = (a.unsigned_abs(), b.unsigned_abs());
    while b != 0 {
        if a <= u128::from(u64::MAX) && b <= u128::from(u64::MAX) {
            // Numbers that fit 64 bits divide far more cheaply.
            let (mut x, mut y) = (a as u64, b as u64);
            while y != 0 {
                (x, y) = (y, x % y);
            }
            return i128::from(x);
        }
        (a, b) = (b, a % b);
    }
    a as i128
}

/// The gcd of the coefficients of `lin` (0 when it has none).
fn coef_gcd(lin: &Lin) -> i128 {
    let mut g = 0;
    for t in &lin.terms {
        g = gcd(g, t.1);
        if g == 1 {
            break;
        }
    }
    g
}

fn floor_div(a: i128, b: i128) -> i128 {
    a.div_euclid(b) + floor_fix(a, b)
}

/// `floor(a / b) - a.div_euclid(b)` for `b != 0`.
fn floor_fix(a: i128, b: i128) -> i128 {
    // div_euclid rounds so that the remainder is >= 0: for b > 0 that is the floor; for
    // b < 0 it is the ceiling, one above the floor unless the division is exact.
    if b < 0 && a.rem_euclid(b) != 0 {
        -1
    } else {
        0
    }
}

fn ceil_div(a: i128, b: i128) -> i128 {
    -floor_div(-a, b)
}

/// A hasher for the solver's variables: small whole numbers it looks up millions of times,
/// where the standard hasher, made to resist chosen keys, costs more than the lookup.
#[derive(Default, Clone, Copy)]
pub(crate) struct VarHasher(u64);

impl std::hash::Hasher for VarHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.write_u64(u64::from(*b));
        }
    }

    fn write_u32(&mut self, n: u32) {
        self.write_u64(u64::from(n));
    }

    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

/// A map keyed by the solver's variables.
pub(crate) type VarMap<V> = HashMap<Var, V, std::hash::BuildHasherDefault<VarHasher>>;

/// A set of variables, hashed as [`VarMap`] hashes them.
pub(crate) type VarSet = std::collections::HashSet<Var, std::hash::BuildHasherDefault<VarHasher>>;

/// Values of variables that satisfy a question.
pub(crate) type Model = VarMap<i128>;

/// What is left of the budget; every case split and every elimination takes one.
struct Work {
    left: u64,
    /// How far each unknown is from the question (the last formula given): 0 for the
    /// unknowns the question names, 1 for those that share a formula with one of them, and
    /// so on. An `or` near the question is opened before one far from it.
    rank: VarMap<u32>,
}

impl Work {
    fn step(&mut self) -> bool {
        self.spend(1)
    }

    /// How far a list of alternatives is from the question.
    fn rank_of(&self, parts: &[Form]) -> u32 {
        let mut vars = Vec::new();
        for p in parts {
            p.vars(&mut vars);
        }
        vars.iter()
            .map(|v| self.rank.get(v).copied().unwrap_or(u32::MAX))
            .min()
            .unwrap_or(u32::MAX)
    }

    /// Takes `n` from the budget; `false` when it does not have that much.
    fn spend(&mut self, n: u64) -> bool {
        if self.left < n {
            self.left = 0;
            return false;
        }
        self.left -= n;
        true
    }
}

/// Whether whole numbers exist that make every formula in `forms` true. `budget` bounds the
/// work (case splits and eliminations).
#[cfg(test)]
pub(crate) fn solve(forms: &[Form], budget: u64) -> Sat {
    solve_counting(forms, budget).0
}

/// [`solve`], with the work it took.
pub(crate) fn solve_counting(forms: &[Form], budget: u64) -> (Sat, u64) {
    let mut work = Work {
        left: budget,
        rank: ranks(forms),
    };
    let answer = split(two_valued(forms), Vec::new(), Vec::new(), &mut work);
    let used = budget - work.left;
    if let Sat::Sat(model) = &answer {
        // The one place a wrong model could turn into a wrong claim: check it.
        for f in forms {
            if f.holds(model) != Some(true) {
                debug_assert!(false, "the solver gave a model that does not hold");
                return (Sat::Unknown, used);
            }
        }
    }
    (answer, used)
}

/// `forms` with every `v != 1` and `v != 0` written `v <= 0` and `v >= 1` where the formulas
/// themselves hold `v` between 0 and 1 (the names that say whether a statement holds). A
/// `!=` is a choice of two for the solver, one side of which is impossible here; with
/// statements about every element, those choices were most of the work of a question.
fn two_valued(forms: &[Form]) -> Vec<Form> {
    let mut low = std::collections::HashSet::new();
    let mut high = std::collections::HashSet::new();
    for f in forms {
        if let Form::Le(l) = f {
            match (l.terms.as_slice(), l.k) {
                ([(v, -1)], 0) => {
                    low.insert(*v);
                }
                ([(v, 1)], -1) => {
                    high.insert(*v);
                }
                _ => {}
            }
        }
    }
    let binary: std::collections::HashSet<Var> = low.intersection(&high).copied().collect();
    if binary.is_empty() {
        return forms.to_vec();
    }
    fn rewrite(f: &Form, binary: &std::collections::HashSet<Var>) -> Form {
        match f {
            Form::Ne(l) => match (l.terms.as_slice(), l.k) {
                // v - 1 != 0 (or 1 - v != 0): v <= 0.
                ([(v, 1)], -1) | ([(v, -1)], 1) if binary.contains(v) => Form::Le(Lin::var(*v)),
                // v != 0: 1 - v <= 0.
                ([(v, c)], 0) if c.abs() == 1 && binary.contains(v) => Form::Le(Lin {
                    terms: vec![(*v, -1)].into(),
                    k: 1,
                }),
                _ => f.clone(),
            },
            Form::And(parts) => Form::And(parts.iter().map(|p| rewrite(p, binary)).collect()),
            Form::Or(parts) => Form::Or(parts.iter().map(|p| rewrite(p, binary)).collect()),
            other => other.clone(),
        }
    }
    forms.iter().map(|f| rewrite(f, &binary)).collect()
}

/// How far every unknown is from the last formula of `forms`, counted in formulas.
fn ranks(forms: &[Form]) -> VarMap<u32> {
    let mut rank: VarMap<u32> = VarMap::default();
    let Some((question, rest)) = forms.split_last() else {
        return rank;
    };
    let mut names: Vec<Vec<Var>> = rest
        .iter()
        .map(|f| {
            let mut vars = Vec::new();
            f.vars(&mut vars);
            vars
        })
        .collect();
    let mut frontier = Vec::new();
    question.vars(&mut frontier);
    for v in &frontier {
        rank.insert(*v, 0);
    }
    let mut depth = 0;
    while !frontier.is_empty() && depth < 12 {
        depth += 1;
        let mut next = Vec::new();
        names.retain(|vars| {
            if !vars
                .iter()
                .any(|v| rank.get(v).is_some_and(|r| *r == depth - 1))
            {
                return true;
            }
            for v in vars {
                if !rank.contains_key(v) {
                    rank.insert(*v, depth);
                    next.push(*v);
                }
            }
            false
        });
        frontier = next;
    }
    rank
}

/// One linear constraint: `lin == 0` or `lin <= 0`.
#[derive(Clone, Debug)]
struct Con {
    lin: Lin,
    eq: bool,
}

/// Case analysis over the `or`s of `pending`, on top of the constraints already taken.
fn split(pending: Vec<Form>, mut cons: Vec<Con>, mut nes: Vec<Lin>, work: &mut Work) -> Sat {
    if !work.step() {
        return Sat::Unknown;
    }
    let mut ors: Vec<Vec<Form>> = Vec::new();
    let mut stack = pending;
    while let Some(f) = stack.pop() {
        match f {
            Form::True => {}
            Form::False => return Sat::Unsat,
            Form::Le(lin) => match lin.as_const() {
                Some(k) if k <= 0 => {}
                Some(_) => return Sat::Unsat,
                None => cons.push(Con { lin, eq: false }),
            },
            Form::Eq(lin) => match lin.as_const() {
                Some(0) => {}
                Some(_) => return Sat::Unsat,
                None => cons.push(Con { lin, eq: true }),
            },
            Form::Ne(lin) => match lin.as_const() {
                Some(0) => return Sat::Unsat,
                Some(_) => {}
                None => nes.push(lin),
            },
            Form::And(parts) => stack.extend(parts),
            Form::Or(parts) => ors.push(parts),
        }
    }
    if ors.is_empty() {
        return leaf(&cons, &nes, work);
    }
    // The constraints taken so far may already be impossible: then no case needs a look.
    // Where they are possible, the model found for them says which `or` to open: one the
    // model does not satisfy. An `or` the model satisfies may never need opening, and most
    // of what a path knows has nothing to do with the question asked.
    let mut pick = None;
    match lia(&cons, work, 0) {
        Sat::Unsat => return Sat::Unsat,
        Sat::Sat(model) => {
            let mut failing: Vec<usize> = ors
                .iter()
                .enumerate()
                .filter(|(_, parts)| !parts.iter().any(|p| p.holds(&model) == Some(true)))
                .map(|(i, _)| i)
                .collect();
            failing.sort_by_key(|i| (work.rank_of(&ors[*i]), ors[*i].len()));
            // A `t != 0` the model fails is a choice of two like any other (`t <= -1` or
            // `t >= 1`), and comes first: both sides are often ruled out on the spot.
            let mut at = 0;
            while at < nes.len() {
                if nes[at].eval(&model).is_some_and(|v| v != 0) {
                    at += 1;
                    continue;
                }
                let t = nes.swap_remove(at);
                let (Some(below), Some(above)) =
                    (t.add_const(1), t.neg().and_then(|n| n.add_const(1)))
                else {
                    return Sat::Unknown;
                };
                ors.push(vec![Form::Le(below), Form::Le(above)]);
                failing.insert(0, ors.len() - 1);
            }
            // With several to choose from, look before opening: an alternative that the
            // constraints near it already rule out is dropped, an `or` with none left
            // settles the case, and an `or` with one left is no choice at all. Most
            // questions are settled this way without a real choice ever being made.
            if failing.len() > 1 {
                let mut fewest = usize::MAX;
                let mut forced: Vec<usize> = Vec::new();
                for i in failing.iter().take(LOOK_AHEAD).copied().collect::<Vec<_>>() {
                    let mut left = Vec::new();
                    for alt in std::mem::take(&mut ors[i]) {
                        if ruled_out(&alt, &cons, work) {
                            continue;
                        }
                        left.push(alt);
                    }
                    if left.is_empty() {
                        return match work.left {
                            0 => Sat::Unknown,
                            _ => Sat::Unsat,
                        };
                    }
                    let n = left.len();
                    ors[i] = left;
                    if n == 1 {
                        forced.push(i);
                    } else if n < fewest {
                        fewest = n;
                        pick = Some(i);
                    }
                }
                if !forced.is_empty() {
                    // Everything that is forced is taken at once.
                    forced.sort_unstable_by(|a, b| b.cmp(a));
                    let mut next: Vec<Form> = Vec::new();
                    for i in forced {
                        next.extend(ors.swap_remove(i));
                    }
                    next.extend(ors.into_iter().map(Form::Or));
                    return split(next, cons, nes, work);
                }
            }
            match pick.or(failing.first().copied()) {
                Some(i) => pick = Some(i),
                // A model of the constraints that satisfies the rest settles it.
                None => return Sat::Sat(model),
            }
        }
        Sat::Unknown => {}
    }
    // Without a model to go by, the shortest `or` first.
    let pick = pick.unwrap_or_else(|| {
        ors.iter()
            .enumerate()
            .min_by_key(|(_, parts)| parts.len())
            .map_or(0, |(i, _)| i)
    });
    let chosen = ors.swap_remove(pick);
    let mut rest: Vec<Form> = ors.into_iter().map(Form::Or).collect();
    let mut unknown = false;
    let cases = chosen.len();
    for (i, case) in chosen.into_iter().enumerate() {
        // The last case takes what is left as it is; the others take copies.
        let (mut next, these, others) = if i + 1 == cases {
            (
                std::mem::take(&mut rest),
                std::mem::take(&mut cons),
                std::mem::take(&mut nes),
            )
        } else {
            (rest.clone(), cons.clone(), nes.clone())
        };
        next.push(case);
        match split(next, these, others, work) {
            Sat::Sat(model) => return Sat::Sat(model),
            Sat::Unknown => unknown = true,
            Sat::Unsat => {}
        }
        if work.left == 0 {
            return Sat::Unknown;
        }
    }
    if unknown {
        Sat::Unknown
    } else {
        Sat::Unsat
    }
}

/// How many of the `or`s a model fails are looked into before one is opened, and how many
/// constraints an alternative is held against.
const LOOK_AHEAD: usize = 32;
const NEAR: usize = 40;

/// Whether the alternative `alt` cannot hold together with the constraints near it (those
/// that share an unknown with it, and those that share one with these), as far as its plain
/// parts say: an `or` or a `!=` inside it is not looked into. `false` when the budget ran
/// out: an alternative is only dropped when it is known to be impossible.
fn ruled_out(alt: &Form, cons: &[Con], work: &mut Work) -> bool {
    let mut with: Vec<Con> = Vec::new();
    let mut stack = vec![alt];
    while let Some(f) = stack.pop() {
        match f {
            Form::False => return true,
            Form::Le(lin) => match lin.as_const() {
                Some(k) if k <= 0 => {}
                Some(_) => return true,
                None => with.push(Con {
                    lin: lin.clone(),
                    eq: false,
                }),
            },
            Form::Eq(lin) => match lin.as_const() {
                Some(0) => {}
                Some(_) => return true,
                None => with.push(Con {
                    lin: lin.clone(),
                    eq: true,
                }),
            },
            Form::Ne(lin) => {
                if lin.as_const() == Some(0) {
                    return true;
                }
            }
            Form::And(parts) => stack.extend(parts),
            Form::True | Form::Or(_) => {}
        }
    }
    if with.is_empty() {
        return false;
    }
    let mut names: Vec<Var> = with
        .iter()
        .flat_map(|c| c.lin.terms.iter().map(|(v, _)| *v))
        .collect();
    let mut taken = vec![false; cons.len()];
    for _ in 0..2 {
        let mut more = Vec::new();
        for (i, c) in cons.iter().enumerate() {
            if with.len() >= NEAR {
                break;
            }
            if !taken[i] && c.lin.terms.iter().any(|(v, _)| names.contains(v)) {
                taken[i] = true;
                more.extend(c.lin.terms.iter().map(|(v, _)| *v));
                with.push(c.clone());
            }
        }
        names.extend(more);
    }
    matches!(lia(&with, work, 0), Sat::Unsat)
}

/// A conjunction of constraints and of `!= 0` atoms.
fn leaf(cons: &[Con], nes: &[Lin], work: &mut Work) -> Sat {
    match lia(cons, work, 0) {
        Sat::Sat(model) => {
            let broken = nes
                .iter()
                .position(|l| l.eval(&model).is_none_or(|v| v == 0));
            let Some(at) = broken else {
                return Sat::Sat(model);
            };
            // `t != 0` is `t <= -1 or t >= 1`.
            let t = &nes[at];
            let (Some(below), Some(above)) = (t.add_const(1), t.neg().and_then(|n| n.add_const(1)))
            else {
                return Sat::Unknown;
            };
            let mut rest = nes.to_vec();
            rest.swap_remove(at);
            let either = Form::Or(vec![Form::Le(below), Form::Le(above)]);
            split(vec![either], cons.to_vec(), rest, work)
        }
        other => other,
    }
}

/// Divides an equality by the gcd of its coefficients. `None`: it has no solution.
fn normal_eq(mut lin: Lin) -> Option<Lin> {
    let g = coef_gcd(&lin);
    if g == 0 {
        return (lin.k == 0).then_some(lin);
    }
    if lin.k % g != 0 {
        return None;
    }
    if g > 1 {
        for t in &mut lin.terms {
            t.1 /= g;
        }
        lin.k /= g;
    }
    Some(lin)
}

/// Divides `lin <= 0` by the gcd of its coefficients and rounds the constant, which is exact
/// on the integers.
fn normal_le(mut lin: Lin) -> Lin {
    let g = coef_gcd(&lin);
    if g <= 1 {
        return lin;
    }
    for t in &mut lin.terms {
        t.1 /= g;
    }
    lin.k = ceil_div(lin.k, g);
    lin
}

/// Satisfiability of a conjunction of linear constraints over the integers.
fn lia(cons: &[Con], work: &mut Work, depth: u32) -> Sat {
    if !work.step() {
        return Sat::Unknown;
    }
    // Reading the constraints is work too, where there are many.
    if !work.spend(cons.len() as u64 / 16) {
        return Sat::Unknown;
    }
    let mut eqs: Vec<Lin> = Vec::new();
    let mut ineqs: Vec<Lin> = Vec::new();
    let mut fresh: Var = 0;
    for c in cons {
        if let Some(&(v, _)) = c.lin.terms.last() {
            fresh = fresh.max(v + 1);
        }
        if c.eq {
            eqs.push(c.lin.clone());
        } else {
            ineqs.push(c.lin.clone());
        }
    }
    // `x := lin`, in the order they were made; a later one may mention variables that an
    // earlier one replaced only if those were introduced afterwards, so the model is rebuilt
    // from the last to the first.
    let mut substs: Vec<(Var, Lin)> = Vec::new();
    while let Some(eq) = eqs.pop() {
        let Some(mut eq) = normal_eq(eq) else {
            return Sat::Unsat;
        };
        loop {
            if eq.terms.is_empty() {
                if eq.k != 0 {
                    return Sat::Unsat;
                }
                break;
            }
            if !work.step() {
                return Sat::Unknown;
            }
            let (x, by) = if let Some(&(x, c)) = eq.terms.iter().find(|t| t.1.abs() == 1) {
                // c*x + rest == 0, so x == -c * rest.
                let mut rest = eq.clone();
                rest.terms.retain(|t| t.0 != x);
                let Some(by) = rest.scale(-c) else {
                    return Sat::Unknown;
                };
                (x, by)
            } else {
                // No coefficient is 1: replace the variable with the smallest coefficient `a`
                // by `x' - sum(q_j * y_j)`, where every other coefficient is `q_j*a + r_j`.
                // The equality then has `a*x' + sum(r_j * y_j)`, with smaller numbers.
                let Some(&(x, a)) = eq.terms.iter().min_by_key(|t| t.1.abs()) else {
                    break;
                };
                let mut by = Lin::var(fresh);
                fresh += 1;
                for &(y, b) in &eq.terms {
                    if y == x {
                        continue;
                    }
                    let q = b.div_euclid(a);
                    let Some(next) = by.add_scaled(&Lin::var(y), -q) else {
                        return Sat::Unknown;
                    };
                    by = next;
                }
                (x, by)
            };
            let unit = by.terms.iter().all(|t| t.0 != x);
            debug_assert!(unit);
            let mut touched = 0u64;
            for other in eqs.iter_mut().chain(ineqs.iter_mut()) {
                if other.coef(x) == 0 {
                    continue;
                }
                touched += 1;
                let Some(next) = other.substitute(x, &by) else {
                    return Sat::Unknown;
                };
                *other = next;
            }
            // A replacement costs what it rewrites.
            if !work.spend(touched / 2) {
                return Sat::Unknown;
            }
            let Some(next) = eq.substitute(x, &by) else {
                return Sat::Unknown;
            };
            substs.push((x, by));
            let Some(next) = normal_eq(next) else {
                return Sat::Unsat;
            };
            eq = next;
        }
    }
    let mut model = match omega(ineqs, work, depth) {
        Sat::Sat(model) => model,
        other => return other,
    };
    for (x, by) in substs.iter().rev() {
        let Some(value) = by.eval(&model) else {
            return Sat::Unknown;
        };
        model.insert(*x, value);
    }
    Sat::Sat(model)
}

/// Satisfiability of a conjunction of `lin <= 0` over the integers (the Omega test).
fn omega(ineqs: Vec<Lin>, work: &mut Work, depth: u32) -> Sat {
    if !work.step() {
        return Sat::Unknown;
    }
    // Tighten, drop what always holds, and keep the strictest of the constraints that differ
    // only in the constant.
    let mut all: Vec<Lin> = Vec::with_capacity(ineqs.len());
    for lin in ineqs {
        let lin = normal_le(lin);
        if lin.terms.is_empty() {
            if lin.k > 0 {
                return Sat::Unsat;
            }
            continue;
        }
        all.push(lin);
    }
    // Sorted, the constraints with the same terms sit together, the strictest last.
    all.sort_unstable();
    let mut ineqs: Vec<Lin> = Vec::with_capacity(all.len());
    for lin in all {
        match ineqs.last_mut() {
            Some(last) if last.terms == lin.terms => last.k = lin.k,
            _ => ineqs.push(lin),
        }
    }
    if ineqs.is_empty() {
        return Sat::Sat(Model::default());
    }
    // An elimination costs what it reads; a system that has grown this large is given up.
    if ineqs.len() > 600 || !work.spend(ineqs.len() as u64) {
        return Sat::Unknown;
    }
    // Which variable to remove: one bounded on one side only costs nothing; otherwise one
    // whose removal is exact; otherwise the cheapest.
    #[derive(Default, Clone)]
    struct Use {
        uppers: usize,
        lowers: usize,
        upper_unit: bool,
        lower_unit: bool,
        seen: bool,
    }
    let mut order: VarMap<Use> = VarMap::default();
    for lin in &ineqs {
        for &(v, c) in &lin.terms {
            let u = order.entry(v).or_insert(Use {
                upper_unit: true,
                lower_unit: true,
                ..Use::default()
            });
            u.seen = true;
            if c > 0 {
                u.uppers += 1;
                u.upper_unit &= c == 1;
            } else {
                u.lowers += 1;
                u.lower_unit &= c == -1;
            }
        }
    }
    let key = |u: &Use| {
        let one_sided = u.uppers == 0 || u.lowers == 0;
        let exact = u.upper_unit || u.lower_unit;
        (u8::from(!one_sided), u8::from(!exact), u.uppers * u.lowers)
    };
    // The cheapest; among equals the lowest variable, so the choice does not depend on the
    // map's order.
    let Some((x, usage)) = order.into_iter().min_by_key(|(v, u)| (key(u), *v)) else {
        return Sat::Sat(Model::default());
    };
    let exact = usage.upper_unit || usage.lower_unit;
    // An inexact elimination may need the constraints as they are, for its splinters.
    let splinters = !exact && usage.uppers > 0 && usage.lowers > 0;
    let kept: Vec<Lin> = if splinters { ineqs.clone() } else { Vec::new() };
    let mut rest: Vec<Lin> = Vec::new();
    // `a*x + L <= 0` with a > 0, kept as (a, L); `-b*x + M <= 0` with b > 0, kept as (b, M).
    let mut uppers: Vec<(i128, Lin)> = Vec::new();
    let mut lowers: Vec<(i128, Lin)> = Vec::new();
    for mut lin in ineqs {
        let c = lin.coef(x);
        if c == 0 {
            rest.push(lin);
            continue;
        }
        lin.terms.retain(|t| t.0 != x);
        if c > 0 {
            uppers.push((c, lin));
        } else {
            lowers.push((-c, lin));
        }
    }
    // A value of `x` within its bounds, once the other variables have values.
    let place = |model: &mut Model| -> bool {
        let mut lo: Option<i128> = None;
        let mut hi: Option<i128> = None;
        for (b, m) in &lowers {
            let Some(value) = m.eval(model) else {
                return false;
            };
            let bound = ceil_div(value, *b);
            lo = Some(lo.map_or(bound, |l| l.max(bound)));
        }
        for (a, l) in &uppers {
            let Some(value) = l.eval(model) else {
                return false;
            };
            let bound = floor_div(-value, *a);
            hi = Some(hi.map_or(bound, |h| h.min(bound)));
        }
        let value = match (lo, hi) {
            (Some(l), Some(h)) if l > h => return false,
            (Some(l), Some(h)) => 0.clamp(l, h),
            (Some(l), None) => l.max(0),
            (None, Some(h)) => h.min(0),
            (None, None) => 0,
        };
        model.insert(x, value);
        true
    };
    if uppers.is_empty() || lowers.is_empty() {
        return match omega(rest, work, depth) {
            Sat::Sat(mut model) => {
                if place(&mut model) {
                    Sat::Sat(model)
                } else {
                    Sat::Unknown
                }
            }
            other => other,
        };
    }
    if uppers.len() * lowers.len() > 900 || !work.spend((uppers.len() * lowers.len()) as u64) {
        return Sat::Unknown;
    }
    // b*(a*x + L) + a*(-b*x + M) = b*L + a*M <= 0: what every real solution satisfies. An
    // exact elimination needs nothing more, so its dark shadow is not made.
    let mut dark = if exact { Vec::new() } else { rest.clone() };
    let mut real = rest;
    for (a, l) in &uppers {
        for (b, m) in &lowers {
            let Some(sum) = l.scale_add(*b, m, *a) else {
                return Sat::Unknown;
            };
            if !exact {
                // With (a-1)*(b-1) added, a solution leaves room for an integer `x`.
                let Some(darker) = (a - 1)
                    .checked_mul(b - 1)
                    .and_then(|gap| sum.add_const(gap))
                else {
                    return Sat::Unknown;
                };
                dark.push(darker);
            }
            real.push(sum);
        }
    }
    if exact {
        return match omega(real, work, depth) {
            Sat::Sat(mut model) => {
                if place(&mut model) {
                    Sat::Sat(model)
                } else {
                    debug_assert!(false, "an exact elimination left no value");
                    Sat::Unknown
                }
            }
            other => other,
        };
    }
    match omega(real, work, depth) {
        Sat::Unsat => return Sat::Unsat,
        Sat::Unknown => return Sat::Unknown,
        Sat::Sat(_) => {}
    }
    match omega(dark, work, depth) {
        Sat::Sat(mut model) => {
            if place(&mut model) {
                return Sat::Sat(model);
            }
            debug_assert!(false, "the dark shadow left no value");
            return Sat::Unknown;
        }
        Sat::Unknown => return Sat::Unknown,
        Sat::Unsat => {}
    }
    // Real solutions exist, the dark shadow has none: an integer solution, if there is one,
    // sits close above a lower bound. Try each such place as an equality.
    if depth >= 8 {
        return Sat::Unknown;
    }
    let a_max = uppers.iter().map(|u| u.0).max().unwrap_or(1);
    let base: Vec<Con> = kept.into_iter().map(|lin| Con { lin, eq: false }).collect();
    let mut unknown = false;
    for (b, m) in &lowers {
        let Some(top) = a_max
            .checked_mul(*b)
            .map(|ab| (ab - a_max - b).div_euclid(a_max))
        else {
            return Sat::Unknown;
        };
        if top > 64 {
            return Sat::Unknown;
        }
        for i in 0..=top.max(0) {
            // b*x == M + i, written as  M + i - b*x == 0.
            let Some(eq) = m
                .add_const(i)
                .and_then(|mi| mi.add_scaled(&Lin::var(x), -b))
            else {
                return Sat::Unknown;
            };
            let mut cons = base.clone();
            cons.push(Con { lin: eq, eq: true });
            match lia(&cons, work, depth + 1) {
                Sat::Sat(model) => return Sat::Sat(model),
                Sat::Unknown => unknown = true,
                Sat::Unsat => {}
            }
        }
    }
    if unknown {
        Sat::Unknown
    } else {
        Sat::Unsat
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lin(terms: &[(Var, i128)], k: i128) -> Lin {
        let mut out = Lin::konst(k);
        for &(v, c) in terms {
            out = out.add_scaled(&Lin::var(v), c).unwrap();
        }
        out
    }

    #[test]
    fn divisions_round_the_right_way() {
        for a in -20i128..=20 {
            for b in [-7i128, -3, -2, -1, 1, 2, 3, 7] {
                let exact = a as f64 / b as f64;
                assert_eq!(floor_div(a, b), exact.floor() as i128, "floor {a}/{b}");
                assert_eq!(ceil_div(a, b), exact.ceil() as i128, "ceil {a}/{b}");
            }
        }
    }

    #[test]
    fn simple_cases() {
        // x <= 3 and x >= 5
        let f = [Form::Le(lin(&[(0, 1)], -3)), Form::Le(lin(&[(0, -1)], 5))];
        assert_eq!(solve(&f, 10_000), Sat::Unsat);
        // 2x == 2y + 1 has no whole-number solution
        let f = [Form::Eq(lin(&[(0, 2), (1, -2)], -1))];
        assert_eq!(solve(&f, 10_000), Sat::Unsat);
        // 3 <= 2x <= 3 has a real solution and no whole one
        let f = [Form::Le(lin(&[(0, -2)], 3)), Form::Le(lin(&[(0, 2)], -3))];
        assert_eq!(solve(&f, 10_000), Sat::Unsat);
        // 6x + 10y + 15z == 1 has one (the gcd of all three is 1)
        let f = [Form::Eq(lin(&[(0, 6), (1, 10), (2, 15)], -1))];
        assert!(matches!(solve(&f, 10_000), Sat::Sat(_)));
        // x != 0 and 0 <= x <= 0
        let f = [
            Form::Ne(lin(&[(0, 1)], 0)),
            Form::Le(lin(&[(0, 1)], 0)),
            Form::Le(lin(&[(0, -1)], 0)),
        ];
        assert_eq!(solve(&f, 10_000), Sat::Unsat);
    }

    /// A small deterministic generator (xorshift), so the test needs no crate and repeats.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
        fn between(&mut self, lo: i128, hi: i128) -> i128 {
            lo + (self.below((hi - lo + 1) as u64) as i128)
        }
    }

    fn random_lin(rng: &mut Rng, vars: u32, big: bool) -> Lin {
        let mut terms = Vec::new();
        for v in 0..vars {
            if rng.below(3) != 0 {
                let c = if big {
                    rng.between(-7, 7)
                } else {
                    rng.between(-2, 2)
                };
                terms.push((v, c));
            }
        }
        lin(&terms, rng.between(-9, 9))
    }

    fn random_form(rng: &mut Rng, vars: u32, depth: u32, big: bool) -> Form {
        if depth == 0 || rng.below(3) == 0 {
            let l = random_lin(rng, vars, big);
            return match rng.below(4) {
                0 => Form::Eq(l),
                1 => Form::Ne(l),
                _ => Form::Le(l),
            }
            .simplified();
        }
        let n = 2 + rng.below(2) as usize;
        let parts = (0..n)
            .map(|_| random_form(rng, vars, depth - 1, big))
            .collect();
        if rng.below(2) == 0 {
            Form::and(parts)
        } else {
            Form::or(parts)
        }
    }

    /// Every answer of the solver against plain enumeration, on formulas whose variables are
    /// boxed into a small range (so enumeration is complete).
    #[test]
    fn agrees_with_enumeration() {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        let (mut sat, mut unsat) = (0, 0);
        for round in 0..6000 {
            let vars = 1 + (round % 4) as u32;
            let big = round % 3 == 0;
            let (lo, hi) = (-4i128, 4i128);
            let mut forms = Vec::new();
            for v in 0..vars {
                forms.push(Form::Le(lin(&[(v, 1)], -hi)));
                forms.push(Form::Le(lin(&[(v, -1)], lo)));
            }
            let extra = 1 + rng.below(4);
            for _ in 0..extra {
                forms.push(random_form(&mut rng, vars, 2, big));
            }
            // Enumerate the box.
            let mut found = false;
            let width = (hi - lo + 1) as u64;
            let total = width.pow(vars);
            for code in 0..total {
                let mut model = Model::default();
                let mut rest = code;
                for v in 0..vars {
                    model.insert(v, lo + (rest % width) as i128);
                    rest /= width;
                }
                if forms.iter().all(|f| f.holds(&model) == Some(true)) {
                    found = true;
                    break;
                }
            }
            match solve(&forms, 2_000_000) {
                Sat::Sat(model) => {
                    assert!(
                        found,
                        "round {round}: solver found {model:?}, enumeration none"
                    );
                    assert!(forms.iter().all(|f| f.holds(&model) == Some(true)));
                    sat += 1;
                }
                Sat::Unsat => {
                    assert!(
                        !found,
                        "round {round}: solver says none, enumeration found one: {forms:?}"
                    );
                    unsat += 1;
                }
                Sat::Unknown => panic!("round {round}: not settled: {forms:?}"),
            }
        }
        assert!(sat > 500 && unsat > 500, "sat {sat}, unsat {unsat}");
    }

    /// Unbounded problems: a model, when given, must hold; `Unsat` is checked against a wide
    /// box (a solution inside the box refutes it).
    #[test]
    fn unbounded_answers_hold() {
        let mut rng = Rng(0xD1B5_4A32_D192_ED03);
        for round in 0..3000 {
            let vars = 1 + (round % 3) as u32;
            let n = 1 + rng.below(4);
            let forms: Vec<Form> = (0..n)
                .map(|_| random_form(&mut rng, vars, 2, round % 2 == 0))
                .collect();
            match solve(&forms, 2_000_000) {
                Sat::Sat(model) => {
                    assert!(forms.iter().all(|f| f.holds(&model) == Some(true)));
                }
                Sat::Unsat => {
                    let width = 25u64;
                    for code in 0..width.pow(vars) {
                        let mut model = Model::default();
                        let mut rest = code;
                        for v in 0..vars {
                            model.insert(v, -12 + (rest % width) as i128);
                            rest /= width;
                        }
                        assert!(
                            !forms.iter().all(|f| f.holds(&model) == Some(true)),
                            "round {round}: `Unsat`, but {model:?} satisfies {forms:?}"
                        );
                    }
                }
                Sat::Unknown => {}
            }
        }
    }
}
