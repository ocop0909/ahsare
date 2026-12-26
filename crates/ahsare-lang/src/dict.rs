//! The entries inside [`Value::Map`](crate::Value::Map).
//!
//! A map is an array of entries in the order they were added, an open-addressing hash index
//! over it (linear probing, kept at most half full, each key's hash kept beside the entry so
//! a probe compares a number before it compares a text) and, made only
//! when the map is walked, the order of the entries by key. A program still sees a map
//! walked in key order, as before; it just pays for the order once per change of the key set
//! instead of a tree search on every lookup. While new keys arrive in increasing order the
//! array itself is in key order and no order is ever made.

use crate::text::Text;
use crate::value::Value;
use std::cell::Cell;
use std::fmt;
use std::sync::OnceLock;

thread_local! {
    /// A program read by Python's rules walks its maps in the order the keys came in
    /// (docs/DESIGN_V31.md); every other program in key order.
    static INSERTION_ORDER: Cell<bool> = const { Cell::new(false) };
}

/// Sets how the maps of the program running on this thread are walked.
pub(crate) fn set_insertion_order(on: bool) {
    if on {
        EVER.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    INSERTION_ORDER.with(|c| c.set(on));
}

#[inline]
fn insertion_order() -> bool {
    INSERTION_ORDER.with(Cell::get)
}

/// Whether the program running on this thread is read by Python's rules (it set the order
/// of its maps so).
pub(crate) fn python_rules_running() -> bool {
    insertion_order()
}

static EVER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether a program of this process ran by Python's rules: its values may still be shown
/// after it ended, and only there can one hold itself.
pub(crate) fn python_rules_ever() -> bool {
    EVER.load(std::sync::atomic::Ordering::Relaxed)
}

/// Maps of at most this many entries keep no index: a scan is faster.
const SCAN: usize = 8;

/// What a map is to a program read by Python's rules.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Kind {
    #[default]
    Dict,
    /// Its members are the keys.
    Set,
    /// A `frozenset`.
    Frozen,
    /// A `collections.Counter`, shown with its name.
    Counter,
}

/// A map from texts to values, walked in key order (see the module comment).
#[derive(Clone, Default)]
pub struct Dict {
    entries: Vec<(Text, Value)>,
    hashes: Vec<u64>,
    /// Entry number plus one per slot, 0 for an empty slot; empty while `entries.len() <= SCAN`.
    index: Vec<u32>,
    /// `true` while `entries` is in increasing key order.
    sorted: bool,
    /// The entry numbers in key order, made on the first walk after a change.
    order: OnceLock<Box<[u32]>>,
    /// When each entry came in, counted per map; kept beside `entries` once `tracked`.
    seqs: Vec<u64>,
    /// `seqs` is kept. Until the entries first leave the order their keys came in, it is not
    /// needed (and costs an allocation per map): that order is the entries' own.
    tracked: bool,
    next_seq: u64,
    /// `true` once `entries` is no longer in the order the keys came in.
    out_of_seq: bool,
    /// The entry numbers in the order the keys came in, made on the first walk after a change.
    seq_order: OnceLock<Box<[u32]>>,
    /// What Python has this for (docs/DESIGN_V71.md).
    kind: Kind,
    /// The least size of the hash table CPython would have for this set: one made from
    /// other sets starts with room for all of them (0: the usual 8).
    room: usize,
    /// What a `defaultdict` gives for a key it has not (docs/DESIGN_V97.md).
    default: Option<std::sync::Arc<Value>>,
    /// How many members were taken out: their places in CPython's table stay taken.
    gone: usize,
    /// The members of a set of whole numbers in the order CPython walks them.
    walk: OnceLock<Option<Box<[u32]>>>,
    /// The whole numbers taken out of a set, each with when it came in and when it went:
    /// the places they leave behind in CPython's table (docs/DESIGN_V135.md).
    ghosts: Vec<Ghost>,
    /// Where CPython's `set.pop` starts looking next: the place after the member it took.
    finger: usize,
    /// CPython's table of this set of whole numbers, kept once a set operation needed it
    /// and changed in place as members come and go (docs/DESIGN_V139.md).
    tab: OnceLock<Box<SetTab>>,
}

/// CPython's hash table of a set of whole numbers: the entry at each place ([`TAB_EMPTY`]
/// where none ever was, [`TAB_DUMMY`] where a member was taken out), the place of each
/// entry, the places taken (CPython's `fill`), and the size, count of members taken out
/// and next arrival number of the set it is the table of.
#[derive(Clone)]
struct SetTab {
    table: Vec<u32>,
    place: Vec<u32>,
    fill: usize,
    stamp: (usize, usize, u64),
}

const TAB_EMPTY: u32 = u32::MAX;
const TAB_DUMMY: u32 = u32::MAX - 1;

/// CPython's hash of a whole number: the number modulo 2^61 - 1, and -2 for -1.
fn py_int_hash(n: i64) -> i64 {
    const MODULUS: u64 = (1 << 61) - 1;
    let a = n.unsigned_abs();
    let h = if a < MODULUS { a } else { a % MODULUS } as i64;
    let h = if n < 0 { -h } else { h };
    if h == -1 {
        -2
    } else {
        h
    }
}

impl SetTab {
    /// CPython's `set_insert_clean` of entry `e` with hash `h`: into a table that has no
    /// place left by a member taken out.
    fn place_clean(table: &mut [u32], place: &mut [u32], e: u32, h: u64) {
        let mask = table.len() - 1;
        let (mut perturb, mut i) = (h, h as usize & mask);
        loop {
            let row = if i + 9 <= mask { 9 } else { 0 };
            if let Some(k) = (i..=i + row).find(|k| table[*k] == TAB_EMPTY) {
                table[k] = e;
                place[e as usize] = k as u32;
                return;
            }
            perturb >>= 5;
            i = (i
                .wrapping_mul(5)
                .wrapping_add(1)
                .wrapping_add(perturb as usize))
                & mask;
        }
    }

    /// CPython's `set_add_entry` of the new entry `e` with hash `h`, `used` members after it,
    /// `hashes` giving each entry's hash for a table that grows.
    fn add(&mut self, e: u32, h: u64, used: usize, hashes: &dyn Fn(u32) -> u64) {
        let mask = self.table.len() - 1;
        let (mut perturb, mut i) = (h, h as usize & mask);
        let mut free: Option<usize> = None;
        let empty = 'search: loop {
            let row = if i + 9 <= mask { 9 } else { 0 };
            for (k, slot) in self.table[i..=i + row].iter().enumerate() {
                match *slot {
                    TAB_EMPTY => break 'search i + k,
                    TAB_DUMMY => free = Some(i + k),
                    _ => {}
                }
            }
            perturb >>= 5;
            i = (i
                .wrapping_mul(5)
                .wrapping_add(1)
                .wrapping_add(perturb as usize))
                & mask;
        };
        if self.place.len() <= e as usize {
            self.place.resize(e as usize + 1, 0);
        }
        if let Some(k) = free {
            self.table[k] = e;
            self.place[e as usize] = k as u32;
            return;
        }
        self.table[empty] = e;
        self.place[e as usize] = empty as u32;
        self.fill += 1;
        if self.fill * 5 >= mask * 3 {
            let want = if used > 50_000 { used * 2 } else { used * 4 };
            let old = std::mem::replace(&mut self.table, vec![TAB_EMPTY; Dict::table_for(want)]);
            for e in old
                .into_iter()
                .filter(|e| *e != TAB_EMPTY && *e != TAB_DUMMY)
            {
                SetTab::place_clean(&mut self.table, &mut self.place, e, hashes(e));
            }
            self.fill = used;
        }
    }

    /// Entry `at` taken out, entry `last` moved into its number.
    fn remove(&mut self, at: usize, last: usize) {
        let k = self.place[at] as usize;
        self.table[k] = TAB_DUMMY;
        if at != last {
            let moved = self.place[last];
            self.table[moved as usize] = at as u32;
            self.place[at] = moved;
        }
        self.place.truncate(last);
    }
}

/// A member taken out of a set: when it came in, when it went, and the number.
#[derive(Clone, Copy)]
struct Ghost {
    came: u64,
    went: u64,
    n: i64,
}

/// At most this many members taken out are kept for the order of a set; past it the order
/// is worked out as if their places were free.
const GHOSTS: usize = 1 << 16;

/// Whether two keys are the same text. Keys are mostly short (a field name, a word), so
/// up to 16 bytes they are compared as two loads of 8 bytes each that may overlap, with no
/// call to compare memory.
#[inline(always)]
fn same_key(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let n = a.len();
    if n != b.len() {
        return false;
    }
    let word = |s: &[u8], at: usize| u64::from_le_bytes(s[at..at + 8].try_into().unwrap_or([0; 8]));
    let half = |s: &[u8], at: usize| u32::from_le_bytes(s[at..at + 4].try_into().unwrap_or([0; 4]));
    match n {
        0 => true,
        1..=3 => a[0] == b[0] && a[n / 2] == b[n / 2] && a[n - 1] == b[n - 1],
        4..=7 => half(a, 0) == half(b, 0) && half(a, n - 4) == half(b, n - 4),
        8..=16 => word(a, 0) == word(b, 0) && word(a, n - 8) == word(b, n - 8),
        // A whole number's key (18 bytes) among them.
        17..=32 => {
            word(a, 0) == word(b, 0)
                && word(a, 8) == word(b, 8)
                && word(a, n - 16) == word(b, n - 16)
                && word(a, n - 8) == word(b, n - 8)
        }
        _ => a == b,
    }
}

/// `a < b` for two keys: two keys of one length up to 32 bytes (a whole number's key among
/// them) compared 8 bytes at a time, as numbers read most significant byte first.
#[inline]
fn key_before(a: &str, b: &str) -> bool {
    let (x, y) = (a.as_bytes(), b.as_bytes());
    let n = x.len();
    if n != y.len() || !(8..=32).contains(&n) {
        return a < b;
    }
    let word = |s: &[u8], at: usize| u64::from_be_bytes(s[at..at + 8].try_into().unwrap_or([0; 8]));
    let mut at = 0;
    while at + 8 <= n {
        let (p, q) = (word(x, at), word(y, at));
        if p != q {
            return p < q;
        }
        at += 8;
    }
    if at < n {
        // The last bytes, read with the ones before them (already equal).
        let (p, q) = (word(x, n - 8), word(y, n - 8));
        return p < q;
    }
    false
}

/// The hash of a key: 8 bytes at a time, folded multiplications. A whole-number key
/// ([`crate::map_keys::IntKey`]) hashes as its number ([`int_hash`]), so that a number is
/// looked up with no key written, and read back from its hash.
#[inline]
fn hash_of(key: &str) -> u64 {
    if let Some(n) = crate::map_keys::int_key(key) {
        return int_hash(n);
    }
    if key.as_bytes().starts_with(b"\0l") {
        return text_hash(&crate::map_keys::canonical(key));
    }
    text_hash(key)
}

/// A whole number's hash: the last steps of splitmix64, each of which can be undone, so two
/// numbers never share one and [`int_of_hash`] gives the number back.
#[inline]
pub(crate) fn int_hash(n: i64) -> u64 {
    let mut x = n as u64;
    x ^= x >> 30;
    x = x.wrapping_mul(MIX1);
    x ^= x >> 27;
    x = x.wrapping_mul(MIX2);
    x ^ (x >> 31)
}

/// The number whose [`int_hash`] is `h`.
#[inline]
fn int_of_hash(h: u64) -> i64 {
    let mut x = h ^ (h >> 31) ^ (h >> 62);
    x = x.wrapping_mul(MIX2_INV);
    x ^= (x >> 27) ^ (x >> 54);
    x = x.wrapping_mul(MIX1_INV);
    x ^= (x >> 30) ^ (x >> 60);
    x as i64
}

const MIX1: u64 = 0xbf58_476d_1ce4_e5b9;
const MIX2: u64 = 0x94d0_49bb_1331_11eb;
const MIX1_INV: u64 = inverse(MIX1);
const MIX2_INV: u64 = inverse(MIX2);

/// The number that multiplied by the odd `c` gives 1, counting modulo 2^64.
const fn inverse(c: u64) -> u64 {
    let mut x = c;
    let mut i = 0;
    while i < 6 {
        x = x.wrapping_mul(2u64.wrapping_sub(c.wrapping_mul(x)));
        i += 1;
    }
    x
}

/// Whether a key a map holds is written as a whole number (its hash is then the number's).
#[inline(always)]
fn int_shaped(key: &str) -> bool {
    let b = key.as_bytes();
    b.len() == 18 && b[0] == crate::map_keys::MARK as u8 && b[1] == b'i'
}

/// Whether a key is a whole number, or Python's `True`, `False` or a `Float` such as `2.0`
/// kept as the number it equals with a letter after it (docs/DESIGN_V144.md, V145): its hash is
/// the number's, and it is the same key as the number.
#[inline(always)]
fn int_form(key: &str) -> bool {
    let b = key.as_bytes();
    (b.len() == 18 || b.len() == 19 && matches!(b[18], b't' | b'g' | b'm'))
        && b[0] == crate::map_keys::MARK as u8
        && b[1] == b'i'
}

/// Two keys are the same key: the same text, or two forms of one whole number.
#[inline(always)]
fn key_eq(a: &str, b: &str) -> bool {
    same_key(a, b)
        || (a.len() == 19 || b.len() == 19) && int_form(a) && int_form(b) && a[..18] == b[..18]
        || a.as_bytes().starts_with(b"\0l")
            && b.as_bytes().starts_with(b"\0l")
            && (crate::map_keys::first_form(a).is_some()
                || crate::map_keys::first_form(b).is_some())
            && crate::map_keys::canonical(a) == crate::map_keys::canonical(b)
}

/// [`hash_of`] of any key that is no whole number.
#[inline]
fn text_hash(key: &str) -> u64 {
    #[inline]
    fn fold(a: u64, b: u64) -> u64 {
        let m = (a as u128).wrapping_mul(b as u128);
        (m as u64) ^ ((m >> 64) as u64)
    }
    const K0: u64 = 0xa076_1d64_78bd_642f;
    const K1: u64 = 0xe703_7ed1_a0b4_28db;
    let bytes = key.as_bytes();
    let mut h = (bytes.len() as u64) ^ K0;
    let (chunks, rest) = bytes.as_chunks::<8>();
    for chunk in chunks {
        h = fold(h ^ u64::from_le_bytes(*chunk), K1);
    }
    if !rest.is_empty() {
        // The tail as `u64::from_le_bytes` of it padded with zeros, without a call to copy
        // (most keys are short: one letter, a word).
        let mut tail = 0u64;
        for (i, b) in rest.iter().enumerate() {
            tail |= (*b as u64) << (8 * i);
        }
        h = fold(h ^ tail, K1);
    }
    fold(h, K0 ^ K1)
}

impl Dict {
    /// The empty map.
    pub fn new() -> Dict {
        Dict {
            sorted: true,
            ..Dict::default()
        }
    }

    /// An empty one of Python's collections kept as a map.
    pub(crate) fn of_kind(kind: Kind) -> Dict {
        Dict {
            kind,
            ..Dict::new()
        }
    }

    /// The size of the hash table CPython would have for this set.
    fn table_size(&self) -> usize {
        let mut size = self.room.max(8);
        loop {
            // The member with which the table is three fifths full.
            let used = ((size - 1) * 3).div_ceil(5);
            if used > self.len() + self.gone {
                return size;
            }
            size = Dict::table_for(if used > 50_000 { used * 2 } else { used * 4 });
        }
    }

    fn table_for(want: usize) -> usize {
        let mut size = 8;
        while size <= want {
            size *= 2;
        }
        size
    }

    /// Before the members of the set `other` are added to this one: CPython makes room for
    /// all of them at once.
    /// Room for `n` entries in a map that has none yet: its lists and its hash table are
    /// made once at that size, and not grown and filled again on the way.
    pub(crate) fn reserve_empty(&mut self, n: usize) {
        if !self.entries.is_empty() || n <= SCAN {
            return;
        }
        self.entries.reserve(n);
        self.hashes.reserve(n);
        self.index = vec![0u32; (n * 2).next_power_of_two().max(32)];
    }

    /// CPython's copy of the set `self` as a new set of `kind` (`set(s)`, `s.copy()`,
    /// `s | t`): a new table with room for every member. When that table is the size of
    /// `self`'s and no member was ever taken out, CPython copies the table as it is, places
    /// and all, so the copy is `self` again; otherwise the members go into the new table in
    /// the order `self` is walked (docs/DESIGN_V134.md).
    pub(crate) fn set_copy(&self, kind: Kind) -> Dict {
        let mut out = Dict::of_kind(kind);
        out.room_for(self);
        // Only for whole numbers, whose places this map works out; any other member is
        // walked in the order it came, and so is a copy made member by member.
        if self.gone == 0 && out.room.max(8) == self.table_size() && self.all_ints() {
            let mut same = self.clone();
            same.kind = kind;
            same.default = None;
            same.finger = 0;
            return same;
        }
        self.copy_into(out)
    }

    /// Whether every key is a whole number.
    pub(crate) fn all_ints(&self) -> bool {
        self.entries.iter().all(|(k, _)| int_form(k.as_str()))
    }

    /// A copy of the set `self` made member by member, in the order it is walked, into a
    /// table with room for them all: what [`Dict::set_copy`] gives when the table is not
    /// copied as it is. For a copy that members of other kinds are added to next, which
    /// are walked in the order they came (docs/DESIGN_V134.md).
    pub(crate) fn set_copy_walked(&self, kind: Kind) -> Dict {
        let mut out = Dict::of_kind(kind);
        out.room_for(self);
        self.copy_into(out)
    }

    fn copy_into(&self, mut out: Dict) -> Dict {
        if let Some(keys) = self.keys_hashed() {
            out.reserve_empty(self.len());
            out.extend_absent(keys, Value::Bool(true));
        } else {
            self.keys().for_each(|k| out.put(k, Value::Bool(true)));
        }
        out
    }

    /// Before `more` members of another set are added to this one (CPython's `set_merge`):
    /// when the table would be too full, CPython makes one of room for them all and puts
    /// the members it has into it in the order of its table, which is the order it walks.
    pub(crate) fn merge_room(&mut self, more: usize) {
        // The size of the table and the places taken in it, members and places left by
        // members taken out (CPython's `fill`).
        let (size, fill) = if self.gone == 0 {
            let size = if self.is_empty() {
                8
            } else {
                self.table_size()
            };
            (size, self.len())
        } else {
            match self.tab_mut() {
                Some(tab) => (tab.table.len(), tab.fill),
                None => (self.table_size(), self.len() + self.gone),
            }
        };
        if (fill + more) * 5 < (size - 1) * 3 {
            return;
        }
        let room = Dict::table_for((self.len() + more) * 2);
        if self.is_empty() {
            // A new table drops the places members that were taken out left.
            let mut fresh = Dict::of_kind(self.kind);
            fresh.room = room;
            fresh.default = self.default.take();
            fresh.finger = self.finger;
            *self = fresh;
            return;
        }
        let mut fresh = Dict::of_kind(self.kind);
        fresh.room = room;
        fresh.default = self.default.clone();
        match self.keys_hashed() {
            Some(keys) => {
                fresh.reserve_empty(self.len() + more);
                fresh.extend_absent(keys, Value::Bool(true));
            }
            None => self.keys().for_each(|k| fresh.put(k, Value::Bool(true))),
        }
        fresh.finger = self.finger;
        *self = fresh;
    }

    /// CPython's `set_merge` of the set `other` into this set itself: into an empty one that
    /// no member was taken out of, a copy of `other` ([`Dict::set_copy`]); else one table for all of them first when this
    /// one would be too full ([`Dict::merge_room`]), then each member of `other` this one has
    /// not, in the order `other` is walked.
    pub(crate) fn merge_set(&mut self, other: &Dict) {
        if self.is_empty() && self.gone == 0 {
            let (kind, finger) = (self.kind, self.finger);
            *self = other.set_copy(kind);
            self.finger = finger;
            return;
        }
        self.tab_mut();
        self.merge_room(other.len());
        if self.is_empty()
            && self.gone == 0
            && other.gone == 0
            && other.all_ints()
            && self.room.max(8) == other.table_size()
        {
            // The places left by members taken out are gone with a new table the size of
            // `other`'s, which has none of them: CPython copies `other`'s table as it is.
            let (kind, finger) = (self.kind, self.finger);
            *self = other.clone();
            self.set_kind(kind);
            self.default = None;
            self.finger = finger;
            return;
        }
        match other.keys_hashed() {
            Some(keys) => {
                let absent: Vec<(&Text, u64)> = keys
                    .filter(|&(k, h)| !self.contains_hashed(k.as_str(), h))
                    .collect();
                self.extend_absent(absent.into_iter(), Value::Bool(true));
            }
            None => {
                for k in other.keys() {
                    if self.find(k.as_str()).is_none() {
                        self.put(k, Value::Bool(true));
                    }
                }
            }
        }
    }

    /// CPython's `set_difference_update` of this set with the set `other` (`same` when it is
    /// this set): each member of `other` taken out, then, when more than a quarter of the
    /// table is places members left, a new table without them.
    pub(crate) fn difference_update(&mut self, other: &Dict, same: bool) {
        if same {
            self.clear();
            return;
        }
        // The table is kept from here on, so each member taken out changes it in place.
        self.tab_mut();
        match other.keys_hashed() {
            Some(keys) => keys.for_each(|(k, h)| {
                self.remove_hashed(k.as_str(), h);
            }),
            None => other.keys().for_each(|k| {
                self.remove(k.as_str());
            }),
        }
        if self.gone == 0 {
            return;
        }
        let Some(tab) = self.tab_mut() else {
            return;
        };
        let (fill, mask) = (tab.fill, tab.table.len() - 1);
        if fill - self.len() <= mask / 4 {
            return;
        }
        let used = self.len();
        let want = if used > 50_000 { used * 2 } else { used * 4 };
        let mut fresh = Dict::of_kind(self.kind);
        fresh.room = Dict::table_for(want);
        fresh.default = self.default.clone();
        match self.keys_hashed() {
            Some(keys) => {
                fresh.reserve_empty(used);
                fresh.extend_absent(keys, Value::Bool(true));
            }
            None => self.keys().for_each(|k| fresh.put(k, Value::Bool(true))),
        }
        fresh.finger = self.finger;
        *self = fresh;
    }

    /// CPython's `set_symmetric_difference_update` of this set with the set `other` (`same`
    /// when it is this set, which empties it): each member of `other`, in the order it is
    /// walked, taken out when this set has it, else added.
    pub(crate) fn symmetric_difference_update(&mut self, other: &Dict, same: bool) {
        if same {
            self.clear();
            return;
        }
        self.tab_mut();
        let keys: Vec<(Text, u64)> = match other.keys_hashed() {
            Some(keys) => keys.map(|(k, h)| (k.clone(), h)).collect(),
            None => other
                .keys()
                .map(|k| (k.clone(), hash_of(k.as_str())))
                .collect(),
        };
        for (k, h) in keys {
            if self.remove_hashed(k.as_str(), h).is_none() {
                self.push_absent(&k, h, Value::Bool(true));
            }
        }
    }

    pub(crate) fn room_for(&mut self, other: &Dict) {
        let size = if self.is_empty() {
            8
        } else {
            self.table_size()
        };
        self.room = if (self.len() + other.len()) * 5 >= (size - 1) * 3 {
            Dict::table_for((self.len() + other.len()) * 2)
        } else {
            size
        };
        self.walk.take();
    }

    pub(crate) fn kind(&self) -> Kind {
        self.kind
    }

    /// Takes every entry out, as Python's `clear()`: the map keeps its kind and the value a
    /// `defaultdict` gives, and starts again as a new one would.
    pub(crate) fn clear(&mut self) {
        let mut fresh = Dict::of_kind(self.kind);
        fresh.default = self.default.take();
        fresh.finger = self.finger;
        *self = fresh;
    }

    /// Takes on another set's members and table, keeping its own kind and the place
    /// `pop` looks from (CPython's `set_swap_bodies` leaves `finger` alone).
    pub(crate) fn take_body(&mut self, other: &Dict) {
        let (kind, finger) = (self.kind, self.finger);
        *self = other.clone();
        self.set_kind(kind);
        self.finger = finger;
    }

    pub(crate) fn set_default(&mut self, value: Value) {
        self.default = Some(std::sync::Arc::new(value));
    }

    /// The value a key that is not there has: `0` in a `Counter`, a new one of its own in a
    /// `defaultdict`.
    pub(crate) fn made(&self) -> Option<Value> {
        match &self.default {
            Some(v) => Some(crate::pysys::fresh(v)),
            None if self.kind == Kind::Counter => Some(Value::Int(0)),
            None => None,
        }
    }

    pub(crate) fn set_kind(&mut self, kind: Kind) {
        self.kind = kind;
        self.walk.take();
    }

    /// Whether this is one of Python's sets.
    #[inline]
    pub(crate) fn is_set(&self) -> bool {
        matches!(self.kind, Kind::Set | Kind::Frozen)
    }

    /// The map of `entries`, whose keys are all different; `sorted` when they are in
    /// increasing order.
    pub(crate) fn from_unique(entries: Vec<(Text, Value)>, sorted: bool) -> Dict {
        let n = entries.len();
        let mut map = Dict {
            entries,
            sorted,
            next_seq: n as u64,
            ..Dict::default()
        };
        if n > SCAN {
            map.rebuild_index();
        }
        map
    }

    /// The `i`-th entry as it is kept (not in key order): for a map whose layout its maker
    /// knows, read without a search.
    #[inline]
    pub(crate) fn kept_entry(&self, i: usize) -> Option<(&Text, &Value)> {
        self.entries.get(i).map(|(k, v)| (k, v))
    }

    /// The number of entries.
    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// `true` when there are no entries.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The entry number of `key`.
    #[inline]
    fn find(&self, key: &str) -> Option<usize> {
        if self.index.is_empty() {
            return self
                .entries
                .iter()
                .position(|(k, _)| key_eq(k.as_str(), key));
        }
        self.find_hashed(key, hash_of(key))
    }

    /// The entry number of `key`, whose hash is `h`, in a map with an index.
    #[cfg_attr(debug_assertions, inline)]
    #[cfg_attr(not(debug_assertions), inline(always))]
    fn find_hashed(&self, key: &str, h: u64) -> Option<usize> {
        let mask = self.index.len() - 1;
        let mut slot = (h >> 32) as usize & mask;
        loop {
            let e = self.index[slot];
            if e == 0 {
                return None;
            }
            let at = e as usize - 1;
            if self.hashes[at] == h && key_eq(self.entries[at].0.as_str(), key) {
                return Some(at);
            }
            slot = (slot + 1) & mask;
        }
    }

    /// [`Dict::find`] of a key with no `True`, `False` or whole `Float` in it, such as the
    /// key of a tuple of whole numbers ([`crate::map_keys::with_int_tuple_key`]): its hash is
    /// the text's own, so the key is not looked over for such forms first
    /// (docs/DESIGN_V198.md).
    #[inline]
    pub(crate) fn find_formless(&self, key: &str) -> Option<usize> {
        if self.index.is_empty() {
            return self.find(key);
        }
        self.find_hashed(key, text_hash(key))
    }

    /// The entry number of `key` (as [`Dict::find_formless`] takes it), added with `()` when
    /// it is not there: one search and one hash, and the key copied only when it is new.
    pub(crate) fn place_formless(&mut self, key: &str) -> usize {
        let h = if self.index.is_empty() {
            if let Some(at) = self.find(key) {
                return at;
            }
            None
        } else {
            let h = text_hash(key);
            if let Some(at) = self.find_hashed(key, h) {
                return at;
            }
            Some(h)
        };
        self.push_new_hashed(Text::from(key), Value::Unit, h);
        self.entries.len() - 1
    }

    /// The entry number of the whole-number key `n`: no key is written, and the number's hash,
    /// which no other number shares, settles it.
    #[inline]
    pub(crate) fn find_int(&self, n: i64) -> Option<usize> {
        if self.index.is_empty() {
            let key = crate::map_keys::IntKey::new(n);
            return self
                .entries
                .iter()
                .position(|(k, _)| key_eq(k.as_str(), key.as_str()));
        }
        let h = int_hash(n);
        let mask = self.index.len() - 1;
        let mut slot = (h >> 32) as usize & mask;
        loop {
            let e = self.index[slot];
            if e == 0 {
                return None;
            }
            let at = e as usize - 1;
            if self.hashes[at] == h && int_form(self.entries[at].0.as_str()) {
                return Some(at);
            }
            slot = (slot + 1) & mask;
        }
    }

    /// The value at the whole-number key `n`.
    #[inline]
    pub(crate) fn get_int(&self, n: i64) -> Option<&Value> {
        self.find_int(n).map(|at| &self.entries[at].1)
    }

    /// The value at the whole-number key `n`, to change in place.
    #[inline]
    pub(crate) fn get_int_mut(&mut self, n: i64) -> Option<&mut Value> {
        self.find_int(n).map(move |at| &mut self.entries[at].1)
    }

    /// Puts `value` at the whole-number key `n`; its key is written only when it is new.
    pub(crate) fn put_int(&mut self, n: i64, value: Value) {
        match self.find_int(n) {
            Some(at) => self.entries[at].1 = value,
            None => {
                let key = crate::Text::from(crate::map_keys::IntKey::new(n).as_str());
                let h = int_hash(n);
                self.push_new_hashed(key, value, Some(h));
            }
        }
    }

    /// The whole number the key of entry `at` stands for, if it is one: read from its hash
    /// where the map keeps hashes, with no digits read.
    #[inline]
    pub(crate) fn int_at(&self, at: usize) -> Option<i64> {
        let key = self.entries[at].0.as_str();
        if !int_form(key) {
            return None;
        }
        match self.hashes.get(at) {
            Some(h) if self.hashes.len() == self.entries.len() => Some(int_of_hash(*h)),
            _ => crate::map_keys::int_key(key),
        }
    }

    /// The entry number of `key`, for [`Dict::value_at_mut`].
    #[inline]
    pub(crate) fn position(&self, key: &str) -> Option<usize> {
        self.find(key)
    }

    /// The value of the entry `at` (a number [`Dict::position`] gave).
    #[inline]
    pub(crate) fn value_at(&self, at: usize) -> Option<&Value> {
        self.entries.get(at).map(|(_, v)| v)
    }

    /// The value of the entry `at` (a number [`Dict::position`] gave), to change in place.
    #[inline]
    pub(crate) fn value_at_mut(&mut self, at: usize) -> Option<&mut Value> {
        self.entries.get_mut(at).map(|(_, v)| v)
    }

    /// The value at `key`.
    #[inline]
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.find(key).map(|at| &self.entries[at].1)
    }

    /// The value at `key`, to change in place.
    #[inline]
    pub fn get_mut(&mut self, key: &str) -> Option<&mut Value> {
        self.find(key).map(move |at| &mut self.entries[at].1)
    }

    /// `true` when `key` is there.
    #[inline]
    pub fn contains_key(&self, key: &str) -> bool {
        self.find(key).is_some()
    }

    fn put_in_index(index: &mut [u32], h: u64, entry: usize) {
        let mask = index.len() - 1;
        let mut slot = (h >> 32) as usize & mask;
        while index[slot] != 0 {
            slot = (slot + 1) & mask;
        }
        index[slot] = entry as u32 + 1;
    }

    fn rebuild_index(&mut self) {
        let n = self.entries.len();
        if n <= SCAN {
            self.index = Vec::new();
            self.hashes.clear();
            return;
        }
        let size = (n * 2).next_power_of_two().max(32);
        let mut index = vec![0u32; size];
        self.hashes.clear();
        for (at, (k, _)) in self.entries.iter().enumerate() {
            let h = hash_of(k);
            self.hashes.push(h);
            Dict::put_in_index(&mut index, h, at);
        }
        self.index = index;
    }

    /// Puts `value` at `key`; the value that was there, if any.
    pub fn insert(&mut self, key: impl Into<Text>, value: Value) -> Option<Value> {
        let key = key.into();
        if self.index.is_empty() {
            if let Some(at) = self.find(&key) {
                return Some(std::mem::replace(&mut self.entries[at].1, value));
            }
            self.push_new(key, value);
            return None;
        }
        // The hash is worked out once, for the search and for a new entry.
        let h = hash_of(&key);
        if let Some(at) = self.find_hashed(&key, h) {
            return Some(std::mem::replace(&mut self.entries[at].1, value));
        }
        self.push_new_hashed(key, value, Some(h));
        None
    }

    /// Puts `value` at `key` (a copy of `key` when it is new), working out its hash once.
    pub(crate) fn put(&mut self, key: &Text, value: Value) {
        if self.index.is_empty() {
            match self
                .entries
                .iter()
                .position(|(k, _)| key_eq(k.as_str(), key.as_str()))
            {
                Some(at) => self.entries[at].1 = value,
                None => self.push_new(key.clone(), value),
            }
            return;
        }
        let h = hash_of(key);
        match self.find_hashed(key, h) {
            Some(at) => self.entries[at].1 = value,
            None => self.push_new_hashed(key.clone(), value, Some(h)),
        }
    }

    /// Adds an entry whose key is not there yet.
    fn push_new(&mut self, key: Text, value: Value) {
        self.push_new_hashed(key, value, None)
    }

    /// [`Dict::push_new`], with the key's hash when it is known.
    fn push_new_hashed(&mut self, key: Text, value: Value, known: Option<u64>) {
        if self.tab.get().is_some() {
            self.push_new_tabbed(key, value, known);
            return;
        }
        self.push_new_plain(key, value, known);
    }

    /// [`Dict::push_new_hashed`] of a set whose table is kept: the new member placed in it.
    #[cold]
    #[inline(never)]
    fn push_new_tabbed(&mut self, key: Text, value: Value, known: Option<u64>) {
        let tab = self.take_kept_tab();
        let at = self.entries.len();
        self.push_new_plain(key, value, known);
        if let Some(mut tab) = tab {
            if self.tab_add(&mut tab, at) {
                tab.stamp = self.stamp();
                self.tab = OnceLock::from(tab);
            }
        }
    }

    #[inline]
    fn push_new_plain(&mut self, key: Text, value: Value, known: Option<u64>) {
        if self.sorted {
            if let Some((last, _)) = self.entries.last() {
                if !key_before(last.as_str(), key.as_str()) {
                    self.sorted = false;
                }
            }
        }
        // The walks made since the last change are let go; most maps that grow have none.
        if self.order.get().is_some() {
            self.order.take();
        }
        let at = self.entries.len();
        let h = (!self.index.is_empty() || at + 1 > SCAN)
            .then(|| known.unwrap_or_else(|| hash_of(&key)));
        self.entries.push((key, value));
        if self.tracked {
            self.seqs.push(self.next_seq);
        }
        self.next_seq += 1;
        if self.seq_order.get().is_some() {
            self.seq_order.take();
        }
        if self.walk.get().is_some() {
            self.walk.take();
        }
        match h {
            None => {}
            // A larger table, from the hashes already worked out.
            Some(h)
                if !self.index.is_empty()
                    && self.hashes.len() == at
                    && (at + 1) * 2 > self.index.len() =>
            {
                self.hashes.push(h);
                let mut index = vec![0u32; ((at + 1) * 2).next_power_of_two().max(32)];
                for (at, h) in self.hashes.iter().enumerate() {
                    Dict::put_in_index(&mut index, *h, at);
                }
                self.index = index;
            }
            Some(_) if self.index.is_empty() || (at + 1) * 2 > self.index.len() => {
                self.rebuild_index()
            }
            Some(h) => {
                self.hashes.push(h);
                Dict::put_in_index(&mut self.index, h, at);
            }
        }
    }

    /// Python's `s.pop()` of a set: the member at the first place taken from where the last
    /// `pop` stopped, as CPython looks for it, going round the table. A set of more than
    /// 4,096 members, or of members that are not whole numbers, gives the first member its
    /// walk meets, without working out the table at every `pop`.
    pub(crate) fn set_pop(&mut self) -> Option<Text> {
        let n = self.entries.len();
        if n == 0 {
            return None;
        }
        let finger = self.finger;
        let found = self.tab_mut().map(|tab| {
            let mask = tab.table.len() - 1;
            let mut i = finger & mask;
            while tab.table[i] as usize >= n {
                i = (i + 1) & mask;
            }
            (i, tab.table[i] as usize)
        });
        let at = match found {
            Some((i, at)) => {
                self.finger = i + 1;
                at
            }
            None => {
                // A member that is not a whole number: the first one walked.
                let key = self.keys().next()?.clone();
                self.find(key.as_str())?
            }
        };
        let key = self.entries[at].0.clone();
        self.remove_at(at);
        Some(key)
    }

    /// The first key walked: for a set whose table is kept, the first taken place of it,
    /// with no walk made (docs/DESIGN_V141.md).
    pub(crate) fn first_walked(&self) -> Option<&Text> {
        let n = self.entries.len();
        if self.is_set() && self.tab.get().is_none() {
            if let Some(tab) = self.tab_made() {
                let _ = self.tab.set(Box::new(tab));
            }
        }
        if let Some(tab) = self.tab.get().filter(|t| t.stamp == self.stamp()) {
            let at = tab.table.iter().find(|e| (**e as usize) < n)?;
            return Some(&self.entries[*at as usize].0);
        }
        self.keys().next()
    }

    /// [`Dict::remove`] of the key of the whole number `n`, found by its number.
    pub(crate) fn remove_int(&mut self, n: i64) -> Option<Value> {
        let at = self.find_int(n)?;
        Some(self.remove_at(at))
    }

    /// Takes `key` out; its value, if it was there.
    pub fn remove(&mut self, key: &str) -> Option<Value> {
        let at = self.find(key)?;
        Some(self.remove_at(at))
    }

    /// [`Dict::remove`] of a key whose hash is `h`.
    pub(crate) fn remove_hashed(&mut self, key: &str, h: u64) -> Option<Value> {
        let at = if self.index.is_empty() {
            self.find(key)?
        } else {
            self.find_hashed(key, h)?
        };
        Some(self.remove_at(at))
    }

    /// Takes out entry `at`; its value.
    fn remove_at(&mut self, at: usize) -> Value {
        if self.tab.get().is_some() {
            return self.remove_tabbed(at);
        }
        self.remove_entry(at)
    }

    /// [`Dict::remove_at`] in a set whose table is kept: the member's place left taken.
    #[cold]
    #[inline(never)]
    fn remove_tabbed(&mut self, at: usize) -> Value {
        let tab = self.take_kept_tab();
        let last = self.entries.len() - 1;
        let value = self.remove_entry(at);
        if let Some(mut tab) = tab {
            tab.remove(at, last);
            tab.stamp = self.stamp();
            self.tab = OnceLock::from(tab);
        }
        value
    }

    /// The set's size, count of members taken out and next arrival number: these change
    /// with every member that comes or goes, so a table made for one of them is the set's
    /// while they are the same.
    fn stamp(&self) -> (usize, usize, u64) {
        (self.entries.len(), self.gone, self.next_seq)
    }

    /// The kept table, taken out, when it is this set's as it stands.
    fn take_kept_tab(&mut self) -> Option<Box<SetTab>> {
        let stamp = self.stamp();
        self.tab.take().filter(|t| t.stamp == stamp)
    }

    /// Entry `at`, the last one, placed in `tab`: `false` when it is not a whole number.
    fn tab_add(&self, tab: &mut SetTab, at: usize) -> bool {
        let Some(n) = self.int_at(at) else {
            return false;
        };
        let hashes = |e: u32| self.int_at(e as usize).map_or(0, py_int_hash) as u64;
        tab.add(at as u32, py_int_hash(n) as u64, at + 1, &hashes);
        true
    }

    /// CPython's table of this set of whole numbers, kept with it from now on: made from
    /// what the set went through when none is kept. `None` for a member of another kind.
    fn tab_mut(&mut self) -> Option<&mut SetTab> {
        let stamp = self.stamp();
        if !self.tab.get().is_some_and(|t| t.stamp == stamp) {
            self.tab.take();
            let tab = self.tab_made()?;
            self.tab = OnceLock::from(Box::new(tab));
        }
        self.tab.get_mut().map(|t| &mut **t)
    }

    /// CPython's table of this set of whole numbers as it stands, worked out from what the
    /// set went through. `None` for a member of another kind.
    fn tab_made(&self) -> Option<SetTab> {
        if self
            .entries
            .first()
            .is_some_and(|(k, _)| !int_form(k.as_str()))
        {
            return None;
        }
        let mut table = self.set_table_worked()?;
        let n = self.entries.len();
        let mut place = vec![0u32; n];
        let mut fill = 0;
        for (k, e) in table.iter_mut().enumerate() {
            if *e == u32::MAX {
                continue;
            }
            fill += 1;
            if (*e as usize) < n {
                place[*e as usize] = k as u32;
            } else {
                *e = TAB_DUMMY;
            }
        }
        Some(SetTab {
            table,
            place,
            fill,
            stamp: self.stamp(),
        })
    }

    fn remove_entry(&mut self, at: usize) -> Value {
        self.order.take();
        let last = self.entries.len() - 1;
        if self.is_set() {
            // The place the member leaves stays taken in CPython's table until it grows.
            if self.gone == self.ghosts.len() && self.ghosts.len() < GHOSTS {
                let n = self.int_at(at);
                if let Some(n) = n {
                    self.track();
                    self.ghosts.push(Ghost {
                        came: self.seqs[at],
                        went: self.next_seq,
                        n,
                    });
                    self.next_seq += 1;
                }
            }
            self.gone += 1;
        }
        self.seq_order.take();
        self.walk.take();
        if at != last {
            self.track();
            self.sorted = false;
            self.out_of_seq = true;
        }
        if self.tracked {
            self.seqs.swap_remove(at);
        }
        if self.index.is_empty() || last <= SCAN {
            let (_, value) = self.entries.swap_remove(at);
            self.index = Vec::new();
            self.hashes.clear();
            return value;
        }
        // Take the slot out of the index (backward-shift deletion keeps every probe chain
        // whole), then point the slot of the entry that moves into `at` at its new place.
        let mask = self.index.len() - 1;
        let home = |h: u64| (h >> 32) as usize & mask;
        let mut hole = self.slot_of(at);
        let mut next = (hole + 1) & mask;
        loop {
            let e = self.index[next];
            if e == 0 {
                break;
            }
            let h = home(self.hashes[e as usize - 1]);
            // `e` may move back into the hole unless its home lies after the hole.
            if (hole.wrapping_sub(h) & mask) <= (next.wrapping_sub(h) & mask) {
                self.index[hole] = e;
                hole = next;
            }
            next = (next + 1) & mask;
        }
        self.index[hole] = 0;
        if at != last {
            let moved = self.slot_of(last);
            self.index[moved] = at as u32 + 1;
        }
        self.hashes.swap_remove(at);
        let (_, value) = self.entries.swap_remove(at);
        value
    }

    /// The index slot of entry `at`.
    fn slot_of(&self, at: usize) -> usize {
        let mask = self.index.len() - 1;
        let mut slot = (self.hashes[at] >> 32) as usize & mask;
        while self.index[slot] != at as u32 + 1 {
            slot = (slot + 1) & mask;
        }
        slot
    }

    /// The entry numbers in key order.
    fn order(&self) -> &[u32] {
        self.order.get_or_init(|| {
            let mut order: Vec<u32> = (0..self.entries.len() as u32).collect();
            order.sort_unstable_by(|&a, &b| {
                self.entries[a as usize]
                    .0
                    .as_str()
                    .cmp(self.entries[b as usize].0.as_str())
            });
            order.into_boxed_slice()
        })
    }

    /// The entries in key order.
    pub fn iter(&self) -> Iter<'_> {
        if insertion_order() {
            if self.is_set() {
                if let Some(order) = self.walk.get_or_init(|| self.set_walk()) {
                    return Iter::Ordered(&self.entries, order.iter());
                }
            }
            return if self.out_of_seq {
                Iter::Ordered(&self.entries, self.seq_order().iter())
            } else {
                Iter::Direct(self.entries.iter())
            };
        }
        if self.sorted {
            Iter::Direct(self.entries.iter())
        } else {
            Iter::Ordered(&self.entries, self.order().iter())
        }
    }

    /// The entry numbers in the order [`Dict::iter`] walks them; `None` when that is the
    /// entries' own order.
    fn walk_ids(&self) -> Option<&[u32]> {
        if insertion_order() {
            if self.is_set() {
                if let Some(order) = self.walk.get_or_init(|| self.set_walk()) {
                    return Some(order);
                }
            }
            return self.out_of_seq.then(|| self.seq_order());
        }
        (!self.sorted).then(|| self.order())
    }

    /// The keys in order with the hashes already worked out for them, so that another map
    /// can be asked, or given them, without working them out again; `None` for a small map,
    /// which keeps no hashes.
    pub(crate) fn keys_hashed(&self) -> Option<impl Iterator<Item = (&Text, u64)> + '_> {
        if self.index.is_empty() || self.hashes.len() != self.entries.len() {
            return None;
        }
        let ids = self.walk_ids();
        Some((0..self.entries.len()).map(move |i| {
            let at = ids.map_or(i, |o| o[i] as usize);
            (&self.entries[at].0, self.hashes[at])
        }))
    }

    /// The keys as whole numbers, in the order they are kept (not the order a walk gives),
    /// when every key is one: for an answer the order cannot change, such as the largest
    /// key, a sum or a sorted list, with no walk made.
    pub(crate) fn int_keys_kept(&self) -> Option<Vec<i64>> {
        if self.hashes.len() == self.entries.len() {
            // Each number read back from the hash the map keeps for it.
            return self
                .entries
                .iter()
                .zip(&self.hashes)
                .map(|((key, _), h)| int_shaped(key.as_str()).then(|| int_of_hash(*h)))
                .collect();
        }
        (0..self.entries.len())
            .map(|at| {
                int_shaped(self.entries[at].0.as_str())
                    .then(|| self.int_at(at))
                    .flatten()
            })
            .collect()
    }

    /// Whether `key`, whose hash is `h`, is there.
    pub(crate) fn contains_hashed(&self, key: &str, h: u64) -> bool {
        if self.index.is_empty() {
            return self.find(key).is_some();
        }
        self.find_hashed(key, h).is_some()
    }

    /// Adds `key`, which a search just found is not there, and gives its entry number: no
    /// second search is made.
    pub(crate) fn push_known_absent(&mut self, key: Text, value: Value) -> usize {
        debug_assert!(self.find(&key).is_none());
        self.push_new_hashed(key, value, None);
        self.entries.len() - 1
    }

    /// Adds `key`, whose hash is `h` and which is not there: no search is made.
    pub(crate) fn push_absent(&mut self, key: &Text, h: u64, value: Value) {
        debug_assert!(self.find(key).is_none());
        self.push_new_hashed(key.clone(), value, Some(h));
    }

    /// [`Dict::push_absent`] of each key in turn, every one with `value`, in one pass: the
    /// walks made before are let go once, and the table is built once at the end when it
    /// has to grow (or the map had no entries).
    pub(crate) fn extend_absent<'a>(
        &mut self,
        keys: impl Iterator<Item = (&'a Text, u64)>,
        value: Value,
    ) {
        if self.tab.get().is_none() {
            self.extend_absent_plain(keys, value);
            return;
        }
        let tab = self.take_kept_tab();
        let before = self.entries.len();
        self.extend_absent_plain(keys, value);
        if let Some(mut tab) = tab {
            for at in before..self.entries.len() {
                if !self.tab_add(&mut tab, at) {
                    return;
                }
            }
            tab.stamp = self.stamp();
            self.tab = OnceLock::from(tab);
        }
    }

    fn extend_absent_plain<'a>(
        &mut self,
        keys: impl Iterator<Item = (&'a Text, u64)>,
        value: Value,
    ) {
        if self.tracked || !self.entries.is_empty() && self.hashes.len() != self.entries.len() {
            keys.for_each(|(k, h)| self.push_absent(k, h, value.clone()));
            return;
        }
        let before = self.entries.len();
        if before == 0 {
            self.hashes.clear();
        }
        for (k, h) in keys {
            debug_assert!(self.find(k).is_none());
            if self.sorted {
                if let Some((last, _)) = self.entries.last() {
                    if !key_before(last.as_str(), k.as_str()) {
                        self.sorted = false;
                    }
                }
            }
            self.entries.push((k.clone(), value.clone()));
            self.hashes.push(h);
        }
        let n = self.entries.len();
        self.next_seq += (n - before) as u64;
        self.order.take();
        self.seq_order.take();
        self.walk.take();
        if n <= SCAN {
            self.hashes.clear();
            self.index = Vec::new();
            return;
        }
        if before == 0 || n * 2 > self.index.len() {
            // A new table, from all the hashes.
            if before > 0 {
                self.index = Vec::new();
            }
            self.index_all(n);
            return;
        }
        for at in before..n {
            Dict::put_in_index(&mut self.index, self.hashes[at], at);
        }
    }

    /// The table for the `n` entries a map with no entries before was just given, from
    /// their hashes. A table [`Dict::reserve_empty`] made is used as it is: no entry was in
    /// it, so every slot is still empty.
    fn index_all(&mut self, n: usize) {
        let size = (n * 2).next_power_of_two().max(32);
        if self.index.len() < size {
            self.index = vec![0u32; size];
        }
        debug_assert!(self.index.iter().all(|slot| *slot == 0));
        for (at, h) in self.hashes.iter().enumerate() {
            Dict::put_in_index(&mut self.index, *h, at);
        }
    }

    /// Whole numbers, no two the same, as keys of a map with no entries yet, every one with
    /// `value`: in one pass, the table built once at the end.
    pub(crate) fn extend_new_ints(&mut self, ns: &[i64], value: Value) {
        // Not kept through a change in one pass: made again when it is next needed.
        self.tab.take();
        if !self.entries.is_empty() || self.tracked {
            ns.iter().for_each(|n| self.put_int(*n, value.clone()));
            return;
        }
        self.hashes.clear();
        self.entries.reserve(ns.len());
        self.hashes.reserve(ns.len());
        for &n in ns {
            let key = crate::Text::from(crate::map_keys::IntKey::new(n).as_str());
            if self.sorted {
                if let Some((last, _)) = self.entries.last() {
                    if !key_before(last.as_str(), key.as_str()) {
                        self.sorted = false;
                    }
                }
            }
            self.entries.push((key, value.clone()));
            self.hashes.push(int_hash(n));
        }
        let n = self.entries.len();
        self.next_seq += n as u64;
        self.order.take();
        self.seq_order.take();
        self.walk.take();
        if n <= SCAN {
            self.hashes.clear();
            self.index = Vec::new();
            return;
        }
        self.index_all(n);
    }

    /// The keys in order.
    pub fn keys(&self) -> impl DoubleEndedIterator<Item = &Text> + ExactSizeIterator + '_ {
        self.iter().map(|(k, _)| k)
    }

    /// The values in key order.
    pub fn values(&self) -> impl DoubleEndedIterator<Item = &Value> + ExactSizeIterator + '_ {
        self.iter().map(|(_, v)| v)
    }

    /// The values in key order, to change in place.
    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut Value> + '_ {
        self.iter_mut().map(|(_, v)| v)
    }

    /// The entries in key order, values to change in place.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&Text, &mut Value)> + '_ {
        if insertion_order() {
            if self.out_of_seq {
                self.seq_entries();
            }
        } else if !self.sorted {
            self.sort_entries();
        }
        self.entries.iter_mut().map(|(k, v)| (&*k, v))
    }

    /// The order CPython walks a set whose members are all whole numbers: that of its hash
    /// table, filled one by one. `None` when the members came in that order, or are of
    /// another kind (the order of texts differs from run to run there).
    fn set_walk(&self) -> Option<Box<[u32]>> {
        let n = self.entries.len();
        let came: Vec<u32> = self
            .set_table()?
            .into_iter()
            .filter(|e| (*e as usize) < n)
            .collect();
        let same = !self.out_of_seq && came.iter().enumerate().all(|(at, e)| at as u32 == *e);
        (!same).then(|| came.into_boxed_slice())
    }

    /// CPython's hash table of a set whose members are all whole numbers: the entry number
    /// at each place, `u32::MAX` where it is empty, and more than the number of entries
    /// where a member was taken out. `None` for a member of another kind.
    fn set_table(&self) -> Option<Vec<u32>> {
        match self.tab.get().filter(|t| t.stamp == self.stamp()) {
            Some(tab) => Some(tab.table.clone()),
            None => self.set_table_worked(),
        }
    }

    /// [`Dict::set_table`] worked out from the order the members came and went in.
    fn set_table_worked(&self) -> Option<Vec<u32>> {
        let came: Vec<u32> = if self.out_of_seq {
            self.seq_order().to_vec()
        } else {
            (0..self.entries.len() as u32).collect()
        };
        let mut hashes: Vec<i64> = Vec::with_capacity(came.len());
        // The hash of a whole number is the number modulo 2^61 - 1, and -2 for -1.
        let python_hash = |n: i64| {
            const MODULUS: u64 = (1 << 61) - 1;
            let a = n.unsigned_abs();
            let h = if a < MODULUS { a } else { a % MODULUS } as i64;
            let h = if n < 0 { -h } else { h };
            if h == -1 {
                -2
            } else {
                h
            }
        };
        if self.hashes.len() == self.entries.len() {
            // Each number read back from the hash the map keeps for it.
            for ((key, _), h) in self.entries.iter().zip(&self.hashes) {
                if !int_form(key.as_str()) {
                    return None;
                }
                hashes.push(python_hash(int_of_hash(*h)));
            }
        } else {
            for at in 0..self.entries.len() {
                hashes.push(python_hash(self.int_at(at)?));
            }
        }
        // After a removal the table is the size it had grown to.
        let start = if self.gone > 0 {
            self.table_size()
        } else {
            self.room.max(8)
        };
        // The size the table ends at hangs only on how many members came in. When no two
        // members have the same home place in that last table, each sits at its home however
        // the tables before it were filled: the walk is the members in the order of their
        // homes, found without placing them in every table on the way.
        if self.gone == 0 {
            // The table grows when the members that came reach three fifths of it: only
            // those counts are visited.
            let mut size = start;
            let mut used = 1;
            while used <= came.len() {
                let full = ((size - 1) * 3).div_ceil(5).max(1);
                if used < full {
                    used = full;
                    continue;
                }
                let want = if used > 50_000 { used * 2 } else { used * 4 };
                size = (want + 1).next_power_of_two().max(8);
                used += 1;
            }
            let mask = size - 1;
            let mut table: Vec<u32> = vec![u32::MAX; size];
            let mut clash = false;
            for &e in &came {
                let home = hashes[e as usize] as u64 as usize & mask;
                if table[home] != u32::MAX {
                    clash = true;
                    break;
                }
                table[home] = e;
            }
            if !clash {
                return Some(table);
            }
        }
        if self.gone > 0 && self.gone == self.ghosts.len() {
            return self.set_walk_with_ghosts(&came, &hashes);
        }
        let mut table: Vec<u32> = vec![u32::MAX; start];
        let place = |table: &mut Vec<u32>, e: u32| {
            let mask = table.len() - 1;
            let h = hashes[e as usize] as u64;
            let (mut perturb, mut i) = (h, h as usize & mask);
            loop {
                // Nine places in a row, when they fit, before a jump.
                let row = if i + 9 <= mask { 9 } else { 0 };
                if let Some(free) = table[i..=i + row].iter_mut().find(|t| **t == u32::MAX) {
                    *free = e;
                    return;
                }
                perturb >>= 5;
                i = (i
                    .wrapping_mul(5)
                    .wrapping_add(1)
                    .wrapping_add(perturb as usize))
                    & mask;
            }
        };
        for (used, &e) in came.iter().enumerate() {
            place(&mut table, e);
            let used = used + 1;
            if used * 5 >= (table.len() - 1) * 3 {
                let want = if used > 50_000 { used * 2 } else { used * 4 };
                let mut size = 8;
                while size <= want {
                    size *= 2;
                }
                let old = std::mem::replace(&mut table, vec![u32::MAX; size]);
                for e in old.into_iter().filter(|e| *e != u32::MAX) {
                    place(&mut table, e);
                }
            }
        }
        Some(table)
    }

    /// [`Dict::set_table`] of a set some of whose members were taken out, every one of them
    /// kept in `ghosts`: CPython's table worked out step by step, members coming in and
    /// going in the order they did, a member that went leaving a place that the search skips
    /// and that a later member takes (the last such place on its way), until the table
    /// grows and drops those places.
    /// `came` are the entries in the order they came in, `hashes` CPython's hashes of them.
    fn set_walk_with_ghosts(&self, came: &[u32], hashes: &[i64]) -> Option<Vec<u32>> {
        const EMPTY: u32 = u32::MAX;
        const DUMMY: u32 = u32::MAX - 1;
        let n = self.entries.len();
        let python_hash = |v: i64| {
            const MODULUS: u64 = (1 << 61) - 1;
            let a = v.unsigned_abs();
            let h = if a < MODULUS { a } else { a % MODULUS } as i64;
            let h = if v < 0 { -h } else { h };
            if h == -1 {
                -2
            } else {
                h
            }
        };
        // Who: entries are 0..n, members taken out n.. ; when: (time, came in or went). The
        // entries come in `came` order, the members taken out went in the order they are
        // kept: only when those came in is sorted, and the three are merged.
        let mut hash_of: Vec<u64> = hashes.iter().map(|h| *h as u64).collect();
        let when = |at: u32| {
            if self.tracked {
                self.seqs[at as usize]
            } else {
                u64::from(at)
            }
        };
        let mut ghost_came: Vec<(u64, u32)> = Vec::with_capacity(self.ghosts.len());
        for (g, ghost) in self.ghosts.iter().enumerate() {
            hash_of.push(python_hash(ghost.n) as u64);
            ghost_came.push((ghost.came, (n + g) as u32));
        }
        ghost_came.sort_unstable_by_key(|e| e.0);
        let mut events: Vec<(u64, bool, u32)> = Vec::with_capacity(n + 2 * self.ghosts.len());
        let (mut a, mut b, mut c) = (0, 0, 0);
        loop {
            let ta = came.get(a).map(|&e| when(e));
            let tb = ghost_came.get(b).map(|e| e.0);
            let tc = self.ghosts.get(c).map(|g| g.went);
            let least = [ta, tb, tc].into_iter().flatten().min();
            match least {
                None => break,
                Some(t) if Some(t) == ta => {
                    events.push((t, true, came[a]));
                    a += 1;
                }
                Some(t) if Some(t) == tb => {
                    events.push((t, true, ghost_came[b].1));
                    b += 1;
                }
                Some(t) => {
                    events.push((t, false, (n + c) as u32));
                    c += 1;
                }
            }
        }
        let mut table: Vec<u32> = vec![EMPTY; self.room.max(8)];
        let mut place_of: Vec<usize> = vec![0; hash_of.len()];
        let (mut fill, mut used) = (0usize, 0usize);
        // CPython's `set_insert_clean`: into a table with no member taken out.
        let clean = |table: &mut Vec<u32>, place_of: &mut Vec<usize>, id: u32| {
            let mask = table.len() - 1;
            let h = hash_of[id as usize];
            let (mut perturb, mut i) = (h, h as usize & mask);
            loop {
                let row = if i + 9 <= mask { 9 } else { 0 };
                if let Some(k) = (i..=i + row).find(|k| table[*k] == EMPTY) {
                    table[k] = id;
                    place_of[id as usize] = k;
                    return;
                }
                perturb >>= 5;
                i = (i
                    .wrapping_mul(5)
                    .wrapping_add(1)
                    .wrapping_add(perturb as usize))
                    & mask;
            }
        };
        for (_, comes, id) in events {
            if !comes {
                table[place_of[id as usize]] = DUMMY;
                used -= 1;
                continue;
            }
            // CPython's `set_add_entry`: the last place taken out on the way, if any, else
            // the empty place that ends the search.
            let mask = table.len() - 1;
            let h = hash_of[id as usize];
            let (mut perturb, mut i) = (h, h as usize & mask);
            let mut free: Option<usize> = None;
            let empty = 'search: loop {
                let row = if i + 9 <= mask { 9 } else { 0 };
                for (k, slot) in table[i..=i + row].iter().enumerate() {
                    match *slot {
                        EMPTY => break 'search i + k,
                        DUMMY => free = Some(i + k),
                        _ => {}
                    }
                }
                perturb >>= 5;
                i = (i
                    .wrapping_mul(5)
                    .wrapping_add(1)
                    .wrapping_add(perturb as usize))
                    & mask;
            };
            used += 1;
            if let Some(k) = free {
                table[k] = id;
                place_of[id as usize] = k;
                continue;
            }
            table[empty] = id;
            place_of[id as usize] = empty;
            fill += 1;
            if fill * 5 >= mask * 3 {
                let want = if used > 50_000 { used * 2 } else { used * 4 };
                let old = std::mem::replace(&mut table, vec![EMPTY; Dict::table_for(want)]);
                for e in old.into_iter().filter(|e| *e != EMPTY && *e != DUMMY) {
                    clean(&mut table, &mut place_of, e);
                }
                fill = used;
            }
        }
        Some(table)
    }

    /// Starts keeping `seqs`: until now the entries were in the order their keys came in.
    fn track(&mut self) {
        if !self.tracked {
            self.seqs = (0..self.entries.len() as u64).collect();
            self.next_seq = self.next_seq.max(self.entries.len() as u64);
            self.tracked = true;
        }
    }

    /// Puts the entries themselves in key order.
    fn sort_entries(&mut self) {
        self.track();
        // Entries get new numbers: what was kept by number is made again.
        self.tab.take();
        self.walk.take();
        let mut both: Vec<((Text, Value), u64)> = std::mem::take(&mut self.entries)
            .into_iter()
            .zip(std::mem::take(&mut self.seqs))
            .collect();
        both.sort_unstable_by(|a, b| a.0 .0.as_str().cmp(b.0 .0.as_str()));
        let in_seq = both.windows(2).all(|w| w[0].1 < w[1].1);
        (self.entries, self.seqs) = both.into_iter().unzip();
        self.sorted = true;
        self.out_of_seq = !in_seq;
        self.order.take();
        self.seq_order.take();
        self.rebuild_index();
    }

    /// Puts the entries themselves in the order the keys came in.
    fn seq_entries(&mut self) {
        self.track();
        // Entries get new numbers: what was kept by number is made again.
        self.tab.take();
        self.walk.take();
        let mut both: Vec<((Text, Value), u64)> = std::mem::take(&mut self.entries)
            .into_iter()
            .zip(std::mem::take(&mut self.seqs))
            .collect();
        both.sort_unstable_by_key(|e| e.1);
        let sorted = both
            .windows(2)
            .all(|w| w[0].0 .0.as_str() < w[1].0 .0.as_str());
        (self.entries, self.seqs) = both.into_iter().unzip();
        self.sorted = sorted;
        self.out_of_seq = false;
        self.order.take();
        self.seq_order.take();
        self.rebuild_index();
    }

    /// The entry numbers in the order the keys came in.
    fn seq_order(&self) -> &[u32] {
        self.seq_order.get_or_init(|| {
            let mut order: Vec<u32> = (0..self.entries.len() as u32).collect();
            if self.tracked {
                order.sort_unstable_by_key(|&a| self.seqs[a as usize]);
            }
            order.into_boxed_slice()
        })
    }

    /// The first entry in key order.
    pub fn first_key_value(&self) -> Option<(&Text, &Value)> {
        self.iter().next()
    }

    /// The last entry in key order.
    pub fn last_key_value(&self) -> Option<(&Text, &Value)> {
        self.iter().next_back()
    }
}

/// The entries of a [`Dict`] in key order.
pub enum Iter<'a> {
    Direct(std::slice::Iter<'a, (Text, Value)>),
    Ordered(&'a [(Text, Value)], std::slice::Iter<'a, u32>),
}

impl<'a> Iterator for Iter<'a> {
    type Item = (&'a Text, &'a Value);
    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Iter::Direct(it) => it.next().map(|(k, v)| (k, v)),
            Iter::Ordered(entries, it) => it.next().map(|&at| {
                let (k, v) = &entries[at as usize];
                (k, v)
            }),
        }
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        match self {
            Iter::Direct(it) => it.size_hint(),
            Iter::Ordered(_, it) => it.size_hint(),
        }
    }
}

impl DoubleEndedIterator for Iter<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        match self {
            Iter::Direct(it) => it.next_back().map(|(k, v)| (k, v)),
            Iter::Ordered(entries, it) => it.next_back().map(|&at| {
                let (k, v) = &entries[at as usize];
                (k, v)
            }),
        }
    }
}

impl ExactSizeIterator for Iter<'_> {}

impl<'a> IntoIterator for &'a Dict {
    type Item = (&'a Text, &'a Value);
    type IntoIter = Iter<'a>;
    fn into_iter(self) -> Iter<'a> {
        self.iter()
    }
}

impl IntoIterator for Dict {
    type Item = (Text, Value);
    type IntoIter = std::vec::IntoIter<(Text, Value)>;
    fn into_iter(mut self) -> Self::IntoIter {
        if !self.sorted {
            self.entries
                .sort_unstable_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
        }
        self.entries.into_iter()
    }
}

impl<K: Into<Text>> FromIterator<(K, Value)> for Dict {
    fn from_iter<I: IntoIterator<Item = (K, Value)>>(iter: I) -> Dict {
        let mut map = Dict::new();
        map.extend(iter);
        map
    }
}

impl<K: Into<Text>> Extend<(K, Value)> for Dict {
    fn extend<I: IntoIterator<Item = (K, Value)>>(&mut self, iter: I) {
        for (k, v) in iter {
            self.insert(k, v);
        }
    }
}

impl<K: Into<Text>> From<Vec<(K, Value)>> for Dict {
    fn from(entries: Vec<(K, Value)>) -> Dict {
        entries.into_iter().collect()
    }
}

impl From<std::collections::BTreeMap<String, Value>> for Dict {
    fn from(map: std::collections::BTreeMap<String, Value>) -> Dict {
        map.into_iter().collect()
    }
}

impl PartialEq for Dict {
    fn eq(&self, other: &Dict) -> bool {
        self.len() == other.len()
            && self.is_set() == other.is_set()
            && self
                .entries
                .iter()
                .all(|(k, v)| other.get(k).is_some_and(|w| w == v))
    }
}

impl fmt::Debug for Dict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(d: &Dict) -> Vec<String> {
        d.keys().map(|k| k.to_string()).collect()
    }

    #[test]
    fn a_whole_number_comes_back_from_its_hash_and_is_found_by_it() {
        for n in [
            0i64,
            1,
            -1,
            2,
            -2,
            255,
            1 << 40,
            i64::MAX,
            i64::MIN,
            -123_456_789,
        ] {
            assert_eq!(int_of_hash(int_hash(n)), n);
        }
        let mut m = Dict::new();
        for n in -50i64..50 {
            m.put_int(n * 7, Value::Int(n));
            m.insert("t".to_string() + &n.to_string(), Value::Int(-n));
        }
        for n in -50i64..50 {
            let key = crate::map_keys::IntKey::new(n * 7);
            let at = m.find_int(n * 7).unwrap();
            assert_eq!(m.find(key.as_str()), Some(at));
            assert_eq!(m.int_at(at), Some(n * 7));
            assert_eq!(m.get_int(n * 7), Some(&Value::Int(n)));
            assert!(m.find_int(n * 7 + 1).is_none() || (n * 7 + 1) % 7 == 0);
        }
        // A map too small for a table finds them as well.
        let mut small = Dict::new();
        small.put_int(5, Value::Int(1));
        small.insert("x", Value::Int(2));
        assert_eq!(small.get_int(5), Some(&Value::Int(1)));
        assert!(small.get_int(6).is_none());
        assert_eq!(small.int_at(0), Some(5));
        assert_eq!(small.int_at(1), None);
    }

    #[test]
    fn with_insertion_order_a_dict_walks_as_pythons_does() {
        set_insertion_order(true);
        let mut d = Dict::new();
        // Python's dict: a new key goes last, a changed key keeps its place.
        let mut model: Vec<(String, Value)> = Vec::new();
        let mut seed = 777u64;
        for step in 0..20000 {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let k = format!("k{}", (seed >> 33) % 200);
            let at = model.iter().position(|(m, _)| *m == k);
            match (seed >> 20) % 6 {
                0..=2 => {
                    let old = match at {
                        Some(i) => Some(std::mem::replace(&mut model[i].1, Value::Int(step))),
                        None => {
                            model.push((k.clone(), Value::Int(step)));
                            None
                        }
                    };
                    assert_eq!(d.insert(k.as_str(), Value::Int(step)), old);
                }
                3 => assert_eq!(d.remove(&k), at.map(|i| model.remove(i).1)),
                4 if step % 50 == 0 => {
                    // Changing the values in place keeps the order.
                    for v in d.values_mut() {
                        if let Value::Int(n) = v {
                            *n += 1;
                        }
                    }
                    for (_, v) in model.iter_mut() {
                        if let Value::Int(n) = v {
                            *n += 1;
                        }
                    }
                }
                _ => assert_eq!(d.get(&k), at.map(|i| &model[i].1)),
            }
            assert_eq!(d.len(), model.len());
            if step % 89 == 0 {
                let want: Vec<String> = model.iter().map(|(k, _)| k.clone()).collect();
                assert_eq!(keys(&d), want, "step {step}");
                let back: Vec<String> = d.keys().rev().map(|k| k.to_string()).collect();
                let mut want_back = want.clone();
                want_back.reverse();
                assert_eq!(back, want_back);
            }
        }
        set_insertion_order(false);
    }

    #[test]
    fn a_dict_acts_as_an_ordered_map() {
        let mut d = Dict::new();
        let mut model = std::collections::BTreeMap::new();
        let mut seed = 12345u64;
        for step in 0..20000 {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let k = format!("k{}", (seed >> 33) % 300);
            match (seed >> 20) % 5 {
                0..=2 => {
                    assert_eq!(
                        d.insert(k.as_str(), Value::Int(step)),
                        model.insert(k.clone(), Value::Int(step))
                    );
                }
                3 => assert_eq!(d.remove(&k), model.remove(&k)),
                _ => assert_eq!(d.get(&k), model.get(&k)),
            }
            assert_eq!(d.len(), model.len());
            if step % 997 == 0 {
                let want: Vec<String> = model.keys().cloned().collect();
                assert_eq!(keys(&d), want);
                for (k, v) in &model {
                    assert_eq!(d.get(k), Some(v));
                }
                let back: Vec<String> = d.keys().rev().map(|k| k.to_string()).collect();
                let mut want_back = want.clone();
                want_back.reverse();
                assert_eq!(back, want_back);
            }
        }
        let mut sorted = Dict::new();
        for i in 0..100 {
            sorted.insert(format!("{i:03}"), Value::Int(i));
        }
        assert!(sorted.sorted);
        assert_eq!(sorted.get("042"), Some(&Value::Int(42)));
        for v in sorted.values_mut() {
            *v = Value::Int(0);
        }
        assert_eq!(sorted.get("099"), Some(&Value::Int(0)));
    }
}

#[cfg(test)]
mod same_key_tests {
    #[test]
    fn key_before_is_text_order() {
        let words = [
            "abcdefgh",
            "abcdefgi",
            "abcdefgg",
            "\0i8000000000000001",
            "\0i8000000000000002",
            "\0i7fffffffffffffff",
            "\0i8000000000000100",
            "abcdefghijklmnopq",
            "abcdefghijklmnopr",
            "Abcdefghijklmnopq",
            "abcdefghijklmnopqrstuvwxyz012345",
            "abcdefghijklmnopqrstuvwxyz012344",
            "a\u{e9}bcdefgh",
            "a\u{e8}bcdefgh",
            "short",
            "shorter",
            "",
        ];
        for a in words {
            for b in words {
                assert_eq!(super::key_before(a, b), a < b, "{a:?} {b:?}");
            }
        }
    }

    #[test]
    fn same_key_is_text_equality() {
        let words = [
            "",
            "a",
            "b",
            "ab",
            "ba",
            "abc",
            "abd",
            "xbc",
            "abcd",
            "abce",
            "age",
            "agf",
            "name",
            "nam",
            "names",
            "city",
            "cities",
            "a\u{e9}",
            "\u{e9}a",
            "abcdefg",
            "abcdefh",
            "abcdefgh",
            "abcdefgi",
            "bbcdefgh",
            "abcdefghijklmnop",
            "abcdefghijklmnoq",
            "bbcdefghijklmnop",
            "abcdefghXjklmnop",
            "abcdefghijklmnopq",
            "abcdefghijklmnopr",
            "\0i8000000000000001",
            "\0i8000000000000002",
            "\0i7000000000000001",
            "abcdefghijklmnopqrstuvwxyz012345",
            "abcdefghijklmnopqrstuvwxyz012346",
            "Xbcdefghijklmnopqrstuvwxyz012345",
            "abcdefghijklmnopqrstuvwxyz0123456",
            "abcdefghijklmnopqrstuvwxyz0123457",
        ];
        for a in words {
            for b in words {
                assert_eq!(super::same_key(a, b), a == b, "{a:?} {b:?}");
            }
        }
    }
}
