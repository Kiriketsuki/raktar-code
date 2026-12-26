//! Minimal parser for rkm1 read-model records stored in state.db.

use serde_json::{Map, Number, Value};

const RKM_PREFIX: &str = "rkm1 ";
const MAX_PARSE_DEPTH: usize = 64;

/// Parse one rkm1 text record into a JSON value for read-only inspection.
pub fn parse_rkm_record(raw: &str) -> Result<Value, String> {
    let rest = raw
        .strip_prefix(RKM_PREFIX)
        .ok_or_else(|| "missing rkm1 prefix".to_string())?;
    let (_, body) = rest
        .split_once(' ')
        .ok_or_else(|| "missing rkm1 version separator".to_string())?;
    let mut parser = Parser {
        bytes: body.as_bytes(),
        pos: 0,
    };
    let value = parser.parse_value(0)?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err(format!("trailing rkm1 bytes at offset {}", parser.pos));
    }
    Ok(value)
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if b.is_ascii_whitespace() {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn expect_byte(&mut self, want: u8) -> Result<(), String> {
        self.skip_ws();
        match self.peek() {
            Some(b) if b == want => {
                self.pos += 1;
                Ok(())
            }
            Some(other) => Err(format!(
                "expected '{}' at {}, got '{}'",
                want as char, self.pos, other as char
            )),
            None => Err(format!("unexpected end before '{}'", want as char)),
        }
    }

    fn parse_value(&mut self, depth: usize) -> Result<Value, String> {
        if depth >= MAX_PARSE_DEPTH {
            return Err("rkm1 nesting too deep".to_string());
        }
        self.skip_ws();
        match self.peek() {
            Some(b'"') => self.parse_string().map(Value::String),
            Some(b'{') => self.parse_record(depth + 1),
            Some(b'[') => self.parse_list(depth + 1),
            Some(b'(') => self.parse_variant(depth + 1),
            Some(b't' | b'f') => self.parse_bool(),
            Some(b'u') => self.parse_unsigned(),
            Some(b'i') => self.parse_signed(),
            Some(other) => Err(format!(
                "unexpected rkm1 token '{}' at {}",
                other as char, self.pos
            )),
            None => Err("unexpected end of rkm1 input".to_string()),
        }
    }

    fn parse_bool(&mut self) -> Result<Value, String> {
        let tail = self.bytes.get(self.pos..).unwrap_or_default();
        if tail.starts_with(b"true") {
            self.pos += 4;
            Ok(Value::Bool(true))
        } else if tail.starts_with(b"false") {
            self.pos += 5;
            Ok(Value::Bool(false))
        } else {
            Err(format!("invalid bool at {}", self.pos))
        }
    }

    fn parse_unsigned(&mut self) -> Result<Value, String> {
        self.pos += 1;
        let start = self.pos;
        while let Some(b) = self.peek() {
            if b.is_ascii_digit() {
                self.pos += 1;
            } else {
                break;
            }
        }
        let slice = std::str::from_utf8(self.bytes.get(start..self.pos).unwrap_or_default())
            .map_err(|_| "invalid utf-8 in unsigned number".to_string())?;
        let num = slice
            .parse::<u64>()
            .map_err(|_| format!("invalid unsigned number '{slice}'"))?;
        Ok(Value::Number(Number::from(num)))
    }

    fn parse_signed(&mut self) -> Result<Value, String> {
        self.pos += 1;
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        while let Some(b) = self.peek() {
            if b.is_ascii_digit() {
                self.pos += 1;
            } else {
                break;
            }
        }
        let slice = std::str::from_utf8(self.bytes.get(start..self.pos).unwrap_or_default())
            .map_err(|_| "invalid utf-8 in signed number".to_string())?;
        let num = slice
            .parse::<i64>()
            .map_err(|_| format!("invalid signed number '{slice}'"))?;
        Ok(Value::Number(Number::from(num)))
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.expect_byte(b'"')?;
        let mut out = String::new();
        while let Some(b) = self.peek() {
            if b == b'"' {
                self.pos += 1;
                return Ok(out);
            }
            if b == b'\\' {
                self.pos += 1;
                self.parse_escape(&mut out)?;
                continue;
            }
            let tail = std::str::from_utf8(self.bytes.get(self.pos..).unwrap_or_default())
                .map_err(|_| "invalid utf-8 in rkm1 string".to_string())?;
            let Some(ch) = tail.chars().next() else {
                return Err("unterminated rkm1 string".to_string());
            };
            out.push(ch);
            self.pos += ch.len_utf8();
        }
        Err("unterminated rkm1 string".to_string())
    }

    fn parse_escape(&mut self, out: &mut String) -> Result<(), String> {
        match self.peek() {
            Some(b'"') => {
                self.pos += 1;
                out.push('"');
            }
            Some(b'\\') => {
                self.pos += 1;
                out.push('\\');
            }
            Some(b'n') => {
                self.pos += 1;
                out.push('\n');
            }
            Some(b'r') => {
                self.pos += 1;
                out.push('\r');
            }
            Some(b't') => {
                self.pos += 1;
                out.push('\t');
            }
            Some(b'u') => {
                self.pos += 1;
                self.parse_unicode_escape(out)?;
            }
            Some(other) => return Err(format!("unknown escape '\\{}'", other as char)),
            None => return Err("unterminated escape".to_string()),
        }
        Ok(())
    }

    fn parse_unicode_escape(&mut self, out: &mut String) -> Result<(), String> {
        self.expect_byte(b'{')?;
        let start = self.pos;
        while let Some(b) = self.peek() {
            if b == b'}' {
                break;
            }
            self.pos += 1;
        }
        let hex = std::str::from_utf8(self.bytes.get(start..self.pos).unwrap_or_default())
            .map_err(|_| "invalid utf-8 in unicode escape".to_string())?;
        self.expect_byte(b'}')?;
        let code =
            u32::from_str_radix(hex, 16).map_err(|_| format!("invalid unicode hex '{hex}'"))?;
        let ch = char::from_u32(code).ok_or_else(|| format!("invalid code point {code}"))?;
        out.push(ch);
        Ok(())
    }

    fn parse_list(&mut self, depth: usize) -> Result<Value, String> {
        self.expect_byte(b'[')?;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Value::Array(items));
        }
        loop {
            items.push(self.parse_value(depth)?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Value::Array(items));
                }
                _ => return Err(format!("expected ',' or ']' at {}", self.pos)),
            }
        }
    }

    fn parse_record(&mut self, depth: usize) -> Result<Value, String> {
        self.expect_byte(b'{')?;
        let mut map = Map::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Value::Object(map));
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.expect_byte(b':')?;
            let value = self.parse_value(depth)?;
            map.insert(key, value);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Value::Object(map));
                }
                _ => return Err(format!("expected ',' or '}}' at {}", self.pos)),
            }
        }
    }

    fn parse_variant(&mut self, depth: usize) -> Result<Value, String> {
        self.expect_byte(b'(')?;
        self.skip_ws();
        let tag = self.parse_string()?;
        self.expect_byte(b':')?;
        let value = self.parse_value(depth)?;
        self.expect_byte(b')')?;
        let mut map = Map::new();
        map.insert("tag".to_string(), Value::String(tag));
        map.insert("value".to_string(), value);
        Ok(Value::Object(map))
    }
}
