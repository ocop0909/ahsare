//! The text inside [`Value::Str`](crate::Value::Str).
//!
//! A text of up to [`INLINE`] bytes lives inside the value itself: making, copying and
//! dropping it touches no heap memory (the small-string layout of modern runtimes). A longer
//! text lives on the heap, shared: a copy of the value is one more owner of the same
//! characters, and a change through `&mut` copies them first only when another value still
//! owns them (copy on write). So reading a long text held in a name costs the same whatever
//! its length. A heap text remembers how many characters it has once that has been counted,
//! so `len(s)`, `s[i]` and `s[i..j]` of a long text whose characters are all ASCII cost the
//! same at any position; for other texts it keeps, once asked, where every 64th character
//! starts, so a position is a short walk from the nearest of those. Every change made through
//! `&mut` forgets both.

use std::borrow::Borrow;
use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::Deref;
use std::sync::atomic::{AtomicU32, Ordering as Mem};
use std::sync::{Arc, OnceLock};

/// The longest text kept inside the value.
pub const INLINE: usize = 30;

/// A UTF-8 text (see the module comment).
pub struct Text(Repr);

enum Repr {
    /// `buf[..len]` holds the text, always valid UTF-8.
    Inline { len: u8, buf: [u8; INLINE] },
    /// A text longer than `INLINE` bytes, shared by every copy of the value.
    Heap(Arc<Shared>),
}

/// The characters of a heap text and what is known of them.
struct Shared {
    /// The number of characters plus one, 0 while not counted (or too many to count in 32
    /// bits).
    chars: AtomicU32,
    /// Where character `64 * k` starts, for each `k`: made the first time a position is
    /// looked up in a long text that is not all ASCII.
    marks: OnceLock<Box<[u32]>>,
    s: String,
}

/// Characters between two marks of [`Shared::marks`].
const MARK: usize = 64;

impl Shared {
    fn new(s: String) -> Shared {
        Shared {
            chars: AtomicU32::new(0),
            marks: OnceLock::new(),
            s,
        }
    }

    /// The marks, when the text is long enough to need them and short enough for 32 bits.
    fn marks(&self) -> Option<&[u32]> {
        if self.s.len() < 4 * MARK || self.s.len() >= u32::MAX as usize {
            return None;
        }
        Some(self.marks.get_or_init(|| {
            self.s
                .char_indices()
                .step_by(MARK)
                .map(|(at, _)| at as u32)
                .collect()
        }))
    }

    /// The byte position of character `i`, or the length when there are fewer.
    fn byte_at(&self, i: usize) -> usize {
        let (from, skip) = match self.marks() {
            Some(m) if i / MARK < m.len() => (m[i / MARK] as usize, i % MARK),
            Some(_) => return self.s.len(),
            None => (0, i),
        };
        self.s[from..]
            .char_indices()
            .nth(skip)
            .map_or(self.s.len(), |(at, _)| from + at)
    }
}

/// The heap text to change in place: copied first when another value shares it. What was
/// known of its characters is forgotten.
fn owned(sh: &mut Arc<Shared>) -> &mut Shared {
    if Arc::strong_count(sh) != 1 {
        *sh = Arc::new(Shared::new(sh.s.clone()));
    }
    // What other owners wrote (nothing: they only read) is seen before the change.
    std::sync::atomic::fence(Mem::Acquire);
    // SAFETY: no `Weak` to a `Shared` is ever made, so a count of one means this `Arc` is
    // the only owner, and `&mut` to it keeps any other thread from cloning it meanwhile.
    // `Arc::get_mut` would say the same with a compare-and-swap on the weak count, which
    // costs more than the append it guards.
    let own = unsafe { &mut *Arc::as_ptr(sh).cast_mut() };
    *own.chars.get_mut() = 0;
    if own.marks.get().is_some() {
        own.marks = OnceLock::new();
    }
    own
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<Text>() == 32);

impl Text {
    /// The empty text.
    pub const fn new() -> Text {
        Text(Repr::Inline {
            len: 0,
            buf: [0; INLINE],
        })
    }

    /// An empty text with room for `cap` bytes. A text that may still fit inside the value
    /// starts there: it moves to the heap only if it grows past `INLINE` bytes.
    pub fn with_capacity(cap: usize) -> Text {
        if cap <= 2 * INLINE {
            Text::new()
        } else {
            Text(Repr::Heap(Arc::new(Shared::new(String::with_capacity(
                cap,
            )))))
        }
    }

    fn inline(s: &str) -> Text {
        let mut buf = [0u8; INLINE];
        buf[..s.len()].copy_from_slice(s.as_bytes());
        Text(Repr::Inline {
            len: s.len() as u8,
            buf,
        })
    }

    /// The text as a `&str`.
    #[inline]
    pub fn as_str(&self) -> &str {
        match &self.0 {
            // SAFETY: `buf[..len]` is valid UTF-8 by construction: only whole `&str`s are
            // ever copied in.
            Repr::Inline { len, buf } => unsafe {
                std::str::from_utf8_unchecked(buf.get_unchecked(..*len as usize))
            },
            Repr::Heap(sh) => sh.s.as_str(),
        }
    }

    /// Appends `more`.
    #[inline]
    pub fn push_str(&mut self, more: &str) {
        if let Repr::Inline { len, buf } = &mut self.0 {
            let at = *len as usize;
            let end = at + more.len();
            if end <= INLINE {
                buf[at..end].copy_from_slice(more.as_bytes());
                *len = end as u8;
                return;
            }
        }
        self.push_str_slow(more);
    }

    #[inline(never)]
    fn push_str_slow(&mut self, more: &str) {
        match &mut self.0 {
            Repr::Inline { len, buf } => {
                let at = *len as usize;
                let end = at + more.len();
                let mut s = String::with_capacity((end * 2).max(64));
                // SAFETY: as in `as_str`.
                s.push_str(unsafe { std::str::from_utf8_unchecked(&buf[..at]) });
                s.push_str(more);
                self.0 = Repr::Heap(Arc::new(Shared::new(s)));
            }
            Repr::Heap(sh) => owned(sh).s.push_str(more),
        }
    }

    /// Appends one character.
    pub fn push(&mut self, c: char) {
        let mut tmp = [0u8; 4];
        self.push_str(c.encode_utf8(&mut tmp));
    }

    /// Appends the decimal digits of `n`.
    #[inline]
    pub fn push_int(&mut self, n: i64) {
        const PAIRS: &[u8; 200] = b"0001020304050607080910111213141516171819\
2021222324252627282930313233343536373839\
4041424344454647484950515253545556575859\
6061626364656667686970717273747576777879\
8081828384858687888990919293949596979899";
        let mut digits = [0u8; 20];
        let mut at = digits.len();
        let mut rest = n.unsigned_abs();
        while rest >= 100 {
            let pair = (rest % 100) as usize * 2;
            rest /= 100;
            at -= 2;
            digits[at..at + 2].copy_from_slice(&PAIRS[pair..pair + 2]);
        }
        if rest >= 10 {
            let pair = rest as usize * 2;
            at -= 2;
            digits[at..at + 2].copy_from_slice(&PAIRS[pair..pair + 2]);
        } else {
            at -= 1;
            digits[at] = b'0' + rest as u8;
        }
        if n < 0 {
            at -= 1;
            digits[at] = b'-';
        }
        // SAFETY: ASCII digits and a minus sign.
        self.push_str(unsafe { std::str::from_utf8_unchecked(&digits[at..]) });
    }

    /// Every ASCII letter to upper case (`upper`) or lower case, in place.
    pub fn ascii_case(&mut self, upper: bool) {
        let bytes: &mut [u8] = match &mut self.0 {
            Repr::Inline { len, buf } => &mut buf[..*len as usize],
            // SAFETY: changing the case of ASCII letters keeps the text UTF-8.
            Repr::Heap(sh) => unsafe { owned(sh).s.as_bytes_mut() },
        };
        if upper {
            bytes.make_ascii_uppercase();
        } else {
            bytes.make_ascii_lowercase();
        }
    }

    /// Empties the text, keeping heap room.
    pub fn clear(&mut self) {
        match &mut self.0 {
            Repr::Inline { len, .. } => *len = 0,
            Repr::Heap(sh) => match Arc::get_mut(sh) {
                Some(own) => {
                    *own.chars.get_mut() = 0;
                    own.marks = OnceLock::new();
                    own.s.clear();
                }
                None => *self = Text::new(),
            },
        }
    }

    /// A `String` with the same text.
    pub fn into_string(self) -> String {
        match self.0 {
            Repr::Inline { .. } => self.as_str().to_owned(),
            Repr::Heap(sh) => match Arc::try_unwrap(sh) {
                Ok(own) => own.s,
                Err(sh) => sh.s.clone(),
            },
        }
    }

    /// The heap `String` to change in place (an inline text moves to the heap first).
    pub fn make_string(&mut self) -> &mut String {
        if let Repr::Inline { .. } = self.0 {
            let s = self.as_str().to_owned();
            self.0 = Repr::Heap(Arc::new(Shared::new(s)));
        }
        match &mut self.0 {
            Repr::Heap(sh) => &mut owned(sh).s,
            Repr::Inline { .. } => unreachable!("moved to the heap above"),
        }
    }

    /// The number of characters (not bytes). Counted once for a heap text.
    pub fn char_len(&self) -> usize {
        match &self.0 {
            Repr::Inline { len, buf } => {
                let bytes = &buf[..*len as usize];
                if bytes.is_ascii() {
                    bytes.len()
                } else {
                    self.as_str().chars().count()
                }
            }
            Repr::Heap(sh) => {
                let (chars, s) = (&sh.chars, &sh.s);
                let known = chars.load(Mem::Relaxed);
                if known != 0 {
                    return known as usize - 1;
                }
                let n = if s.is_ascii() {
                    s.len()
                } else {
                    s.chars().count()
                };
                if n < u32::MAX as usize {
                    chars.store(n as u32 + 1, Mem::Relaxed);
                }
                n
            }
        }
    }

    /// `true` when every character is ASCII (one byte each), so character positions are
    /// byte positions.
    #[inline]
    pub fn is_ascii_text(&self) -> bool {
        match &self.0 {
            Repr::Inline { len, buf } => buf[..*len as usize].is_ascii(),
            Repr::Heap(sh) => self.char_len() == sh.s.len(),
        }
    }

    /// The byte position of character `i` (`i` may equal the character count: the end).
    pub fn byte_at_char(&self, i: usize) -> usize {
        if self.is_ascii_text() {
            return i.min(self.len());
        }
        match &self.0 {
            Repr::Heap(sh) => sh.byte_at(i),
            Repr::Inline { .. } => {
                let s = self.as_str();
                s.char_indices().nth(i).map_or(s.len(), |(at, _)| at)
            }
        }
    }

    /// Characters `from..to` (character positions, `from <= to`, both clamped to the end).
    pub fn char_slice(&self, from: usize, to: usize) -> &str {
        let s = self.as_str();
        if self.is_ascii_text() {
            let end = to.min(s.len());
            return &s[from.min(end)..end];
        }
        if let Repr::Heap(sh) = &self.0 {
            let start = sh.byte_at(from);
            let end = if to <= from {
                start
            } else {
                start
                    + s[start..]
                        .char_indices()
                        .nth(to - from)
                        .map_or(s.len() - start, |(at, _)| at)
            };
            return &s[start.min(end)..end];
        }
        let mut start = s.len();
        let mut end = s.len();
        for (n, (at, _)) in s.char_indices().enumerate() {
            if n == from {
                start = at;
            }
            if n == to {
                end = at;
                break;
            }
        }
        &s[start.min(end)..end]
    }

    /// Character `i`, if there is one.
    pub fn char_at(&self, i: usize) -> Option<&str> {
        let s = self.as_str();
        if self.is_ascii_text() {
            return s.get(i..i + 1);
        }
        let from = match &self.0 {
            Repr::Heap(sh) => sh.byte_at(i),
            Repr::Inline { .. } => s.char_indices().nth(i).map_or(s.len(), |(at, _)| at),
        };
        let c = s[from..].chars().next()?;
        Some(&s[from..from + c.len_utf8()])
    }
}

impl Default for Text {
    fn default() -> Text {
        Text::new()
    }
}

impl Clone for Text {
    fn clone(&self) -> Text {
        match &self.0 {
            Repr::Inline { len, buf } => Text(Repr::Inline {
                len: *len,
                buf: *buf,
            }),
            Repr::Heap(sh) => Text(Repr::Heap(Arc::clone(sh))),
        }
    }
}

impl Deref for Text {
    type Target = str;
    #[inline]
    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl AsRef<str> for Text {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl Borrow<str> for Text {
    fn borrow(&self) -> &str {
        self.as_str()
    }
}

impl From<&str> for Text {
    fn from(s: &str) -> Text {
        if s.len() <= INLINE {
            Text::inline(s)
        } else {
            Text(Repr::Heap(Arc::new(Shared::new(s.to_owned()))))
        }
    }
}

impl From<&String> for Text {
    fn from(s: &String) -> Text {
        Text::from(s.as_str())
    }
}

impl From<String> for Text {
    fn from(s: String) -> Text {
        if s.len() <= INLINE {
            Text::inline(&s)
        } else {
            Text(Repr::Heap(Arc::new(Shared::new(s))))
        }
    }
}

impl From<char> for Text {
    fn from(c: char) -> Text {
        let mut tmp = [0u8; 4];
        Text::inline(c.encode_utf8(&mut tmp))
    }
}

impl From<&Text> for Text {
    fn from(t: &Text) -> Text {
        t.clone()
    }
}

impl From<Text> for String {
    fn from(t: Text) -> String {
        t.into_string()
    }
}

impl From<std::borrow::Cow<'_, str>> for Text {
    fn from(s: std::borrow::Cow<'_, str>) -> Text {
        match s {
            std::borrow::Cow::Borrowed(s) => Text::from(s),
            std::borrow::Cow::Owned(s) => Text::from(s),
        }
    }
}

impl FromIterator<char> for Text {
    fn from_iter<I: IntoIterator<Item = char>>(iter: I) -> Text {
        let mut t = Text::new();
        for c in iter {
            t.push(c);
        }
        t
    }
}

impl<'a> FromIterator<&'a str> for Text {
    fn from_iter<I: IntoIterator<Item = &'a str>>(iter: I) -> Text {
        let mut t = Text::new();
        for s in iter {
            t.push_str(s);
        }
        t
    }
}

impl<'a> FromIterator<&'a char> for Text {
    fn from_iter<I: IntoIterator<Item = &'a char>>(iter: I) -> Text {
        iter.into_iter().copied().collect()
    }
}

impl fmt::Write for Text {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.push_str(s);
        Ok(())
    }
}

impl std::ops::AddAssign<&str> for Text {
    fn add_assign(&mut self, s: &str) {
        self.push_str(s);
    }
}

impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self.as_str(), f)
    }
}

impl PartialEq for Text {
    #[inline]
    fn eq(&self, other: &Text) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Eq for Text {}

impl PartialEq<str> for Text {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for Text {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl PartialEq<String> for Text {
    fn eq(&self, other: &String) -> bool {
        self.as_str() == other.as_str()
    }
}

impl PartialEq<Text> for str {
    fn eq(&self, other: &Text) -> bool {
        self == other.as_str()
    }
}

impl PartialEq<Text> for &str {
    fn eq(&self, other: &Text) -> bool {
        *self == other.as_str()
    }
}

impl PartialEq<Text> for String {
    fn eq(&self, other: &Text) -> bool {
        self.as_str() == other.as_str()
    }
}

impl PartialOrd for Text {
    fn partial_cmp(&self, other: &Text) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Text {
    fn cmp(&self, other: &Text) -> Ordering {
        self.as_str().cmp(other.as_str())
    }
}

impl Hash for Text {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_str().hash(state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_and_heap_texts_behave_alike() {
        let mut t = Text::from("abc");
        t.push_str("def");
        assert_eq!(t, "abcdef");
        t.push_int(-120);
        assert_eq!(t.as_str(), "abcdef-120");
        for _ in 0..10 {
            t.push_str("xyz");
        }
        assert_eq!(t.len(), 40);
        assert_eq!(t.char_len(), 40);
        assert!(t.is_ascii_text());
        t.push('ğ');
        assert_eq!(t.char_len(), 41);
        assert!(!t.is_ascii_text());
        assert_eq!(t.char_slice(38, 41), "yzğ");
        assert_eq!(t.char_at(40), Some("ğ"));
        assert_eq!(t.char_at(41), None);
        let u = Text::from("şiş kebap");
        assert_eq!(u.char_len(), 9);
        assert_eq!(u.char_slice(1, 3), "iş");
        assert_eq!(u.char_slice(4, 99), "kebap");
        assert_eq!(u.byte_at_char(2), 3);
        assert_eq!(format!("{u:?}"), "\"şiş kebap\"");
        assert_eq!(Text::from(String::from("x")).into_string(), "x");
        let big: String = "é".repeat(20);
        let b = Text::from(big.clone());
        assert_eq!(b.char_len(), 20);
        assert_eq!(b.clone().into_string(), big);
    }

    #[test]
    fn a_copy_shares_a_long_text_until_one_side_changes() {
        let a = Text::from("x".repeat(100));
        let mut b = a.clone();
        assert_eq!(a.as_ptr(), b.as_ptr());
        b.push_str("y");
        assert_ne!(a.as_ptr(), b.as_ptr());
        assert_eq!(a.len(), 100);
        assert_eq!(b.len(), 101);
        let mut c = b.clone();
        c.ascii_case(true);
        assert_eq!(&b[99..], "xy");
        assert_eq!(&c[99..], "XY");
        let mut d = c.clone();
        d.clear();
        assert_eq!(d, "");
        assert_eq!(c.len(), 101);
        assert_eq!(c.clone().into_string().len(), 101);
        d.make_string().push('z');
        assert_eq!(d, "z");
    }

    #[test]
    fn positions_in_a_long_text_agree_with_a_walk_from_the_start() {
        let mut s = String::new();
        for i in 0..1000 {
            s.push(['a', 'é', 'ğ', '😀', ' '][i % 5]);
            if i % 7 == 0 {
                s.push('ß');
            }
        }
        let t = Text::from(s.clone());
        let chars: Vec<char> = s.chars().collect();
        let n = chars.len();
        assert_eq!(t.char_len(), n);
        for i in [0, 1, 63, 64, 65, 127, 128, 500, n - 1, n, n + 5] {
            let walk = s.char_indices().nth(i).map_or(s.len(), |(at, _)| at);
            assert_eq!(t.byte_at_char(i), walk, "byte of {i}");
            let one: Option<String> = chars.get(i).map(|c| c.to_string());
            assert_eq!(t.char_at(i).map(str::to_string), one, "char {i}");
            for j in [i, i + 1, i + 64, i + 200, n, n + 3] {
                let want: String = chars.iter().skip(i).take(j.saturating_sub(i)).collect();
                assert_eq!(t.char_slice(i, j), want, "slice {i}..{j}");
            }
        }
        // A change forgets the marks.
        let mut u = t.clone();
        u.make_string().insert(0, 'ç');
        assert_eq!(u.char_at(1), t.char_at(0));
        assert_eq!(u.char_slice(65, 66), t.char_slice(64, 65));
    }
}
