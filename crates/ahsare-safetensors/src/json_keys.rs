//! Duplicate-key detection for JSON documents.
//!
//! `serde_json::Value` silently keeps the last value when an object repeats a key, which would
//! let a crafted `.safetensors` header, `.ahsq` manifest or sharded index hide a tensor.
//! [`find_duplicate_key`] walks the raw text once, in order, and reports the first object that
//! repeats a key (after decoding JSON escape sequences, so `"a"` and `"\u0061"` collide).

use std::collections::HashSet;

/// Maximum object/array nesting the scanner follows before giving up (matches the
/// recursion limit of `serde_json`, which has already accepted the document).
const MAX_DEPTH: usize = 128;

/// First repeated object key found in a JSON document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DuplicateKey {
    /// Human readable location of the object that repeats the key.
    pub(crate) context: String,
    /// The decoded key that appears more than once.
    pub(crate) key: String,
}

enum Stop {
    Duplicate(DuplicateKey),
    Malformed,
}

struct Scanner<'a> {
    bytes: &'a [u8],
    pos: usize,
}

/// Returns the first duplicated object key in the JSON document `bytes`, if any.
///
/// The document is expected to be valid JSON already (callers parse it with `serde_json` first);
/// malformed input never panics and simply yields `None`.
pub(crate) fn find_duplicate_key(bytes: &[u8]) -> Option<DuplicateKey> {
    let mut scanner = Scanner { bytes, pos: 0 };
    let mut path = Vec::new();
    match scanner.value(&mut path, 0) {
        Err(Stop::Duplicate(dup)) => Some(dup),
        Ok(()) | Err(Stop::Malformed) => None,
    }
}

fn describe(path: &[String]) -> String {
    if path.is_empty() {
        return "the top-level object".to_string();
    }
    let joined = path
        .iter()
        .map(|p| format!("'{p}'"))
        .collect::<Vec<_>>()
        .join(" > ");
    format!("the object at {joined}")
}

impl Scanner<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    /// Consumes a string literal starting at the opening quote and returns the byte range of
    /// its content (without quotes).
    fn string_range(&mut self) -> Result<(usize, usize), Stop> {
        if self.peek() != Some(b'"') {
            return Err(Stop::Malformed);
        }
        let start = self.pos + 1;
        let mut i = start;
        loop {
            match self.bytes.get(i) {
                None => return Err(Stop::Malformed),
                Some(b'\\') => i += 2,
                Some(b'"') => break,
                Some(_) => i += 1,
            }
        }
        self.pos = i + 1;
        Ok((start, i))
    }

    fn key(&mut self) -> Result<String, Stop> {
        let (start, end) = self.string_range()?;
        let raw = &self.bytes[start..end];
        if raw.contains(&b'\\') {
            serde_json::from_slice::<String>(&self.bytes[start - 1..=end])
                .map_err(|_| Stop::Malformed)
        } else {
            std::str::from_utf8(raw)
                .map(str::to_string)
                .map_err(|_| Stop::Malformed)
        }
    }

    fn value(&mut self, path: &mut Vec<String>, depth: usize) -> Result<(), Stop> {
        if depth > MAX_DEPTH {
            return Err(Stop::Malformed);
        }
        self.skip_ws();
        match self.peek() {
            Some(b'{') => {
                self.pos += 1;
                self.skip_ws();
                if self.peek() == Some(b'}') {
                    self.pos += 1;
                    return Ok(());
                }
                let mut seen = HashSet::new();
                loop {
                    self.skip_ws();
                    let key = self.key()?;
                    if !seen.insert(key.clone()) {
                        return Err(Stop::Duplicate(DuplicateKey {
                            context: describe(path),
                            key,
                        }));
                    }
                    self.skip_ws();
                    if self.peek() != Some(b':') {
                        return Err(Stop::Malformed);
                    }
                    self.pos += 1;
                    path.push(key);
                    self.value(path, depth + 1)?;
                    path.pop();
                    self.skip_ws();
                    match self.peek() {
                        Some(b',') => self.pos += 1,
                        Some(b'}') => {
                            self.pos += 1;
                            return Ok(());
                        }
                        _ => return Err(Stop::Malformed),
                    }
                }
            }
            Some(b'[') => {
                self.pos += 1;
                self.skip_ws();
                if self.peek() == Some(b']') {
                    self.pos += 1;
                    return Ok(());
                }
                loop {
                    self.value(path, depth + 1)?;
                    self.skip_ws();
                    match self.peek() {
                        Some(b',') => self.pos += 1,
                        Some(b']') => {
                            self.pos += 1;
                            return Ok(());
                        }
                        _ => return Err(Stop::Malformed),
                    }
                }
            }
            Some(b'"') => self.string_range().map(|_| ()),
            Some(_) => {
                let start = self.pos;
                while !matches!(
                    self.peek(),
                    None | Some(b',' | b'}' | b']' | b' ' | b'\t' | b'\n' | b'\r')
                ) {
                    self.pos += 1;
                }
                if self.pos == start {
                    Err(Stop::Malformed)
                } else {
                    Ok(())
                }
            }
            None => Err(Stop::Malformed),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_duplicates_at_every_nesting_level() {
        assert_eq!(find_duplicate_key(br#"{"a":1,"b":2}"#), None);
        assert_eq!(find_duplicate_key(br#"{}"#), None);
        assert_eq!(find_duplicate_key(br#"[]"#), None);
        let top = find_duplicate_key(br#"{"a":1,"b":2,"a":3}"#).unwrap();
        assert_eq!(top.key, "a");
        assert_eq!(top.context, "the top-level object");
        let nested = find_duplicate_key(br#"{"t":{"x":[1,{"y":1,"y":2}],"z":1}}"#).unwrap();
        assert_eq!(nested.key, "y");
        assert_eq!(nested.context, "the object at 't' > 'x'");
        // Same key in sibling objects is fine.
        assert_eq!(
            find_duplicate_key(br#"{"p":{"k":1},"q":{"k":2},"r":[{"k":1},{"k":2}]}"#),
            None
        );
    }

    #[test]
    fn compares_keys_after_unescaping_and_never_panics_on_garbage() {
        let esc = find_duplicate_key(br#"{"a":1,"\u0061":2}"#).unwrap();
        assert_eq!(esc.key, "a");
        assert_eq!(
            find_duplicate_key(br#"{"q\"uote":1,"q\"uote":2}"#)
                .unwrap()
                .key,
            "q\"uote"
        );
        assert_eq!(find_duplicate_key(br#"{"a\\":1,"a":2}"#), None);
        for junk in [
            &b""[..],
            b"{",
            b"{\"a\"",
            b"{\"a\":",
            b"{\"a\":1,",
            b"[1,",
            b"\"abc",
            b"\"abc\\",
            b"{\"\\u12\":1}",
            b"}{",
            b"{1:2}",
        ] {
            assert_eq!(find_duplicate_key(junk), None);
        }
        let deep = "[".repeat(10_000);
        assert_eq!(find_duplicate_key(deep.as_bytes()), None);
    }
}
