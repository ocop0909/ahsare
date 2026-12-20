//! The text inside [`Value::Str`](crate::Value::Str).
//!
//! A text of up to [`INLINE`] bytes lives inside the value itself: making, copying and
//! dropping it touches no heap memory (the small-string layout of modern runtimes). A longer
//! text lives on the heap as a `String` and remembers how many characters it has once that
//! has been counted, so `len(s)`, `s[i]` and `s[i..j]` of a long text whose characters are all
//! ASCII cost the same at any position instead of a walk from the start. Every change made
//! through `&mut` forgets the count.

use std::borrow::Borrow;
use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::Deref;
use std::sync::atomic::{AtomicU32, Ordering as Mem};

/// The longest text kept inside the value.
pub const INLINE: usize = 30;

/// A UTF-8 text (see the module comment).
pub struct Text(Repr);

enum Repr {
    /// `buf[..len]` holds the text, always valid UTF-8.
    Inline { len: u8, buf: [u8; INLINE] },
    /// `chars` is the number of characters plus one, 0 while not counted (or too many to
    /// count in 32 bits).
    Heap { chars: AtomicU32, s: String },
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

    /// An empty text with room for `cap` bytes.
    pub fn with_capacity(cap: usize) -> Text {
        if cap <= INLINE {
            Text::new()
        } else {
            Text(Repr::Heap {
                chars: AtomicU32::new(0),
                s: String::with_capacity(cap),
            })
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
            Repr::Heap { s, .. } => s.as_str(),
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
                self.0 = Repr::Heap {
                    chars: AtomicU32::new(0),
                    s,
                };
            }
            Repr::Heap { chars, s } => {
                *chars.get_mut() = 0;
                s.push_str(more);
            }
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
            // SAFETY: changing the case of ASCII letters keeps the text UTF-8, and the
            // character count stays what it was.
            Repr::Heap { s, .. } => unsafe { s.as_bytes_mut() },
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
            Repr::Heap { chars, s } => {
                *chars.get_mut() = 0;
                s.clear();
            }
        }
    }

    /// A `String` with the same text.
    pub fn into_string(self) -> String {
        match self.0 {
            Repr::Inline { .. } => self.as_str().to_owned(),
            Repr::Heap { s, .. } => s,
        }
    }

    /// The heap `String` to change in place (an inline text moves to the heap first).
    pub fn make_string(&mut self) -> &mut String {
        if let Repr::Inline { .. } = self.0 {
            let s = self.as_str().to_owned();
            self.0 = Repr::Heap {
                chars: AtomicU32::new(0),
                s,
            };
        }
        match &mut self.0 {
            Repr::Heap { chars, s } => {
                *chars.get_mut() = 0;
                s
            }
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
            Repr::Heap { chars, s } => {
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
            Repr::Heap { s, .. } => self.char_len() == s.len(),
        }
    }

    /// The byte position of character `i` (`i` may equal the character count: the end).
    pub fn byte_at_char(&self, i: usize) -> usize {
        if self.is_ascii_text() {
            return i.min(self.len());
        }
        let s = self.as_str();
        s.char_indices().nth(i).map_or(s.len(), |(at, _)| at)
    }

    /// Characters `from..to` (character positions, `from <= to`, both clamped to the end).
    pub fn char_slice(&self, from: usize, to: usize) -> &str {
        let s = self.as_str();
        if self.is_ascii_text() {
            let end = to.min(s.len());
            return &s[from.min(end)..end];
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
        let (at, c) = s.char_indices().nth(i)?;
        Some(&s[at..at + c.len_utf8()])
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
            Repr::Heap { chars, s } => Text(Repr::Heap {
                chars: AtomicU32::new(chars.load(Mem::Relaxed)),
                s: s.clone(),
            }),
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
            Text(Repr::Heap {
                chars: AtomicU32::new(0),
                s: s.to_owned(),
            })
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
            Text(Repr::Heap {
                chars: AtomicU32::new(0),
                s,
            })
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
}
