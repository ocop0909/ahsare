//! Minimal, spec-compliant recursive JSON parser and string escaper for `.safetensors` headers.

use std::fmt::Write as _;

const MAX_JSON_DEPTH: usize = 128;

/// Numeric value parsed from JSON, preserving exact integer precision where possible.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum JsonNumber {
    /// Non-negative 64-bit integer.
    UInt(u64),
    /// Signed 64-bit integer.
    Int(i64),
    /// IEEE-754 64-bit floating-point number.
    Float(f64),
}

impl JsonNumber {
    /// Returns the exact integer as `u64` if non-negative and representable.
    pub fn as_u64(self) -> Option<u64> {
        match self {
            Self::UInt(v) => Some(v),
            Self::Int(v) => u64::try_from(v).ok(),
            Self::Float(_) => None,
        }
    }

    /// Returns the exact integer as `usize` if non-negative and representable.
    pub fn as_usize(self) -> Option<usize> {
        self.as_u64().and_then(|v| usize::try_from(v).ok())
    }
}

/// Dynamic JSON value representation.
#[derive(Debug, Clone, PartialEq)]
pub enum JsonValue {
    /// JSON `null`.
    Null,
    /// JSON `true` / `false`.
    Bool(bool),
    /// JSON number.
    Number(JsonNumber),
    /// JSON string (unescaped UTF-8).
    String(String),
    /// JSON array.
    Array(Vec<JsonValue>),
    /// JSON object preserving key order.
    Object(Vec<(String, JsonValue)>),
}

impl JsonValue {
    /// Returns object entries if this value is a JSON object.
    pub fn as_object(&self) -> Option<&[(String, JsonValue)]> {
        match self {
            Self::Object(entries) => Some(entries),
            _ => None,
        }
    }

    /// Returns array elements if this value is a JSON array.
    pub fn as_array(&self) -> Option<&[JsonValue]> {
        match self {
            Self::Array(items) => Some(items),
            _ => None,
        }
    }

    /// Returns string slice if this value is a JSON string.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s),
            _ => None,
        }
    }

    /// Returns `JsonNumber` if this value is a JSON number.
    pub fn as_number(&self) -> Option<JsonNumber> {
        match self {
            Self::Number(n) => Some(*n),
            _ => None,
        }
    }

    /// Looks up a field in a JSON object by key (last occurrence if duplicated).
    pub fn get(&self, key: &str) -> Option<&JsonValue> {
        self.as_object()?
            .iter()
            .rev()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    }
}

/// Parses a complete UTF-8 JSON document into a [`JsonValue`].
pub fn parse_json(input: &str) -> Result<JsonValue, String> {
    let mut parser = Parser {
        bytes: input.as_bytes(),
        pos: 0,
    };
    parser.skip_ws();
    let val = parser.parse_value(0)?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err(format!(
            "unexpected trailing character at byte {}",
            parser.pos
        ));
    }
    Ok(val)
}

/// Escapes and quotes a UTF-8 string into a valid JSON string literal (`"..."`).
pub fn escape_json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.pos += 1;
        Some(b)
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if matches!(b, b' ' | b'\t' | b'\n' | b'\r') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_value(&mut self, depth: usize) -> Result<JsonValue, String> {
        if depth > MAX_JSON_DEPTH {
            return Err("maximum JSON nesting depth exceeded".into());
        }
        self.skip_ws();
        let b = self
            .peek()
            .ok_or_else(|| "unexpected end of JSON input".to_string())?;
        match b {
            b'n' => self.parse_null(),
            b't' | b'f' => self.parse_bool(),
            b'"' => self.parse_string().map(JsonValue::String),
            b'[' => self.parse_array(depth + 1),
            b'{' => self.parse_object(depth + 1),
            b'-' | b'0'..=b'9' => self.parse_number(),
            other => Err(format!(
                "unexpected byte 0x{other:02x} at position {}",
                self.pos
            )),
        }
    }

    fn parse_null(&mut self) -> Result<JsonValue, String> {
        if self.bytes[self.pos..].starts_with(b"null") {
            self.pos += 4;
            Ok(JsonValue::Null)
        } else {
            Err(format!("invalid literal at position {}", self.pos))
        }
    }

    fn parse_bool(&mut self) -> Result<JsonValue, String> {
        if self.bytes[self.pos..].starts_with(b"true") {
            self.pos += 4;
            Ok(JsonValue::Bool(true))
        } else if self.bytes[self.pos..].starts_with(b"false") {
            self.pos += 5;
            Ok(JsonValue::Bool(false))
        } else {
            Err(format!("invalid boolean literal at position {}", self.pos))
        }
    }

    fn parse_string(&mut self) -> Result<String, String> {
        if self.bump() != Some(b'"') {
            return Err("expected '\"'".into());
        }
        let mut out = String::new();
        loop {
            let start = self.pos;
            while let Some(b) = self.peek() {
                if b == b'"' || b == b'\\' || b < 0x20 {
                    break;
                }
                self.pos += 1;
            }
            if self.pos > start {
                let chunk = std::str::from_utf8(&self.bytes[start..self.pos])
                    .map_err(|e| format!("invalid UTF-8 in JSON string: {e}"))?;
                out.push_str(chunk);
            }
            let b = self
                .bump()
                .ok_or_else(|| "unterminated JSON string".to_string())?;
            match b {
                b'"' => return Ok(out),
                b'\\' => {
                    let esc = self
                        .bump()
                        .ok_or_else(|| "unterminated JSON escape".to_string())?;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let code = self.parse_hex4()?;
                            if (0xD800..=0xDBFF).contains(&code) {
                                if self.bump() != Some(b'\\') || self.bump() != Some(b'u') {
                                    return Err("unpaired high UTF-16 surrogate in JSON".into());
                                }
                                let low = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return Err("invalid low UTF-16 surrogate in JSON".into());
                                }
                                let cp = 0x10000
                                    + (((u32::from(code) - 0xD800) << 10)
                                        | (u32::from(low) - 0xDC00));
                                let ch = char::from_u32(cp)
                                    .ok_or_else(|| "invalid Unicode scalar value".to_string())?;
                                out.push(ch);
                            } else if (0xDC00..=0xDFFF).contains(&code) {
                                return Err("unexpected low UTF-16 surrogate in JSON".into());
                            } else {
                                let ch = char::from_u32(u32::from(code))
                                    .ok_or_else(|| "invalid Unicode scalar value".to_string())?;
                                out.push(ch);
                            }
                        }
                        other => {
                            return Err(format!("invalid JSON escape '\\{}'", other as char));
                        }
                    }
                }
                ctrl => {
                    return Err(format!(
                        "unescaped control character 0x{ctrl:02x} in JSON string"
                    ));
                }
            }
        }
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        let mut val = 0u16;
        for _ in 0..4 {
            let b = self
                .bump()
                .ok_or_else(|| "truncated \\uXXXX escape".to_string())?;
            let digit = match b {
                b'0'..=b'9' => b - b'0',
                b'a'..=b'f' => b - b'a' + 10,
                b'A'..=b'F' => b - b'A' + 10,
                _ => return Err(format!("invalid hex digit '{}' in \\u escape", b as char)),
            };
            val = (val << 4) | u16::from(digit);
        }
        Ok(val)
    }

    fn parse_number(&mut self) -> Result<JsonValue, String> {
        let start = self.pos;
        let is_negative = if self.peek() == Some(b'-') {
            self.pos += 1;
            true
        } else {
            false
        };

        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
                if matches!(self.peek(), Some(b'0'..=b'9')) {
                    return Err("leading zeros are not allowed in JSON numbers".into());
                }
            }
            Some(b'1'..=b'9') => {
                self.pos += 1;
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(format!("invalid number at position {start}")),
        }

        let mut is_float = false;
        if self.peek() == Some(b'.') {
            is_float = true;
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(format!("expected digit after '.' at position {}", self.pos));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }

        if matches!(self.peek(), Some(b'e' | b'E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(format!("expected exponent digit at position {}", self.pos));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }

        let raw = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|e| format!("invalid UTF-8 in number: {e}"))?;

        if !is_float {
            if !is_negative {
                if let Ok(u) = raw.parse::<u64>() {
                    return Ok(JsonValue::Number(JsonNumber::UInt(u)));
                }
            } else if let Ok(i) = raw.parse::<i64>() {
                return Ok(JsonValue::Number(JsonNumber::Int(i)));
            }
        }

        let f = raw
            .parse::<f64>()
            .map_err(|e| format!("invalid float '{raw}': {e}"))?;
        if !f.is_finite() {
            return Err(format!("non-finite JSON number '{raw}'"));
        }
        Ok(JsonValue::Number(JsonNumber::Float(f)))
    }

    fn parse_array(&mut self, depth: usize) -> Result<JsonValue, String> {
        self.bump(); // '['
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonValue::Array(items));
        }
        loop {
            let val = self.parse_value(depth)?;
            items.push(val);
            self.skip_ws();
            match self.bump() {
                Some(b',') => {}
                Some(b']') => return Ok(JsonValue::Array(items)),
                Some(other) => {
                    return Err(format!(
                        "expected ',' or ']' in array, found '{}' at {}",
                        other as char,
                        self.pos - 1
                    ));
                }
                None => return Err("unterminated JSON array".into()),
            }
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<JsonValue, String> {
        self.bump(); // '{'
        let mut entries = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonValue::Object(entries));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(format!("expected string key at position {}", self.pos));
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.bump() != Some(b':') {
                return Err(format!("expected ':' after object key at {}", self.pos));
            }
            let val = self.parse_value(depth)?;
            entries.push((key, val));
            self.skip_ws();
            match self.bump() {
                Some(b',') => {}
                Some(b'}') => return Ok(JsonValue::Object(entries)),
                Some(other) => {
                    return Err(format!(
                        "expected ',' or '}}' in object, found '{}' at {}",
                        other as char,
                        self.pos - 1
                    ));
                }
                None => return Err("unterminated JSON object".into()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_complex_safetensors_like_json() {
        let raw = r#"{
            "__metadata__": {"format": "pt", "note": "line1\nline2\t\"quoted\"\\slash"},
            "model.layers.0.weight": {
                "dtype": "F16",
                "shape": [128, 256],
                "data_offsets": [0, 65536]
            },
            "flag": true,
            "empty": [],
            "nothing": null,
            "unicode": "\u0041\uD83D\uDE80"
        }"#;
        let val = parse_json(raw).expect("valid JSON must parse");
        let meta = val.get("__metadata__").unwrap();
        assert_eq!(meta.get("format").unwrap().as_str(), Some("pt"));
        assert_eq!(
            meta.get("note").unwrap().as_str(),
            Some("line1\nline2\t\"quoted\"\\slash")
        );
        let w = val.get("model.layers.0.weight").unwrap();
        assert_eq!(w.get("dtype").unwrap().as_str(), Some("F16"));
        let offsets = w.get("data_offsets").unwrap().as_array().unwrap();
        assert_eq!(offsets[0].as_number().unwrap().as_usize(), Some(0));
        assert_eq!(offsets[1].as_number().unwrap().as_usize(), Some(65536));
        assert_eq!(val.get("unicode").unwrap().as_str(), Some("A🚀"));
    }

    #[test]
    fn escapes_and_roundtrips_strings() {
        let original = "hello \"world\" \\ \n \r \t \x08 \x0c \x01 🚀";
        let escaped = escape_json_string(original);
        let parsed = parse_json(&escaped).expect("escaped string must re-parse");
        assert_eq!(parsed.as_str(), Some(original));
    }

    #[test]
    fn rejects_malformed_json() {
        assert!(parse_json("").is_err());
        assert!(parse_json("{\"a\": 1,}").is_err());
        assert!(parse_json("[1, 2,]").is_err());
        assert!(parse_json("01").is_err());
        assert!(parse_json("{\"a\": 1} trailing").is_err());
        assert!(parse_json("\"unescaped\nnewline\"").is_err());
        assert!(parse_json("\"\\uD800\"").is_err());
        assert!(parse_json("{\"a\":").is_err());
    }
}
