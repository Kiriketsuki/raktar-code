use crate::value::{ErrorKind, ReadError, Value, WriteError};

pub const FORMAT_VERSION: u32 = 1;
pub const MAX_DEPTH: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decoded {
    pub value_version: u64,
    pub value: Value,
}

pub fn write(value: &Value, value_version: u64) -> Result<String, WriteError> {
    let mut out = format!("rkm{FORMAT_VERSION} {value_version} ");
    write_value(value, 0, &mut out)?;
    Ok(out)
}

fn write_value(value: &Value, depth: usize, out: &mut String) -> Result<(), WriteError> {
    match value {
        Value::Bool(flag) => out.push_str(if *flag { "true" } else { "false" }),
        Value::I64(number) => {
            out.push('i');
            out.push_str(&number.to_string());
        }
        Value::U64(number) => {
            out.push('u');
            out.push_str(&number.to_string());
        }
        Value::Text(text) => write_text(text, out),
        Value::List(items) => {
            enter_container(depth)?;
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_value(item, depth.saturating_add(1), out)?;
            }
            out.push(']');
        }
        Value::Record(fields) => {
            enter_container(depth)?;
            out.push('{');
            for (index, (name, field_value)) in fields.iter().enumerate() {
                let duplicate = fields
                    .get(..index)
                    .is_some_and(|prior| prior.iter().any(|(prior_name, _)| prior_name == name));
                if duplicate {
                    return Err(WriteError::new(ErrorKind::DuplicateField));
                }
                if index > 0 {
                    out.push(',');
                }
                write_text(name, out);
                out.push(':');
                write_value(field_value, depth.saturating_add(1), out)?;
            }
            out.push('}');
        }
        Value::Variant { tag, value } => {
            enter_container(depth)?;
            out.push('(');
            write_text(tag, out);
            out.push(':');
            write_value(value, depth.saturating_add(1), out)?;
            out.push(')');
        }
    }
    Ok(())
}

fn enter_container(depth: usize) -> Result<(), WriteError> {
    if depth >= MAX_DEPTH {
        Err(WriteError::new(ErrorKind::NestingTooDeep))
    } else {
        Ok(())
    }
}

fn write_text(text: &str, out: &mut String) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ if needs_unicode_escape(ch) => out.push_str(&format!("\\u{{{:x}}}", u32::from(ch))),
            _ => out.push(ch),
        }
    }
    out.push('"');
}

fn needs_unicode_escape(ch: char) -> bool {
    ch.is_control() || ch == '\u{2028}' || ch == '\u{2029}'
}

pub fn read(text: &str) -> Result<Decoded, ReadError> {
    read_bytes(text.as_bytes())
}

pub fn read_bytes(bytes: &[u8]) -> Result<Decoded, ReadError> {
    if bytes.is_empty() {
        return Err(ReadError::new(ErrorKind::EmptyInput, 0));
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|error| ReadError::new(ErrorKind::InvalidUtf8, error.valid_up_to()))?;
    Reader { text, pos: 0 }.parse()
}

struct Reader<'a> {
    text: &'a str,
    pos: usize,
}

impl Reader<'_> {
    fn parse(mut self) -> Result<Decoded, ReadError> {
        let value_version = self.parse_header()?;
        if self.peek().is_none() {
            return Err(self.error(ErrorKind::UnexpectedEnd));
        }
        let value = self.parse_value(0)?;
        if self.pos < self.text.len() {
            return Err(self.error(ErrorKind::TrailingInput));
        }
        Ok(Decoded {
            value_version,
            value,
        })
    }

    fn at(&self, kind: ErrorKind, offset: usize) -> ReadError {
        ReadError::new(kind, offset)
    }

    fn error(&self, kind: ErrorKind) -> ReadError {
        self.at(kind, self.pos)
    }

    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.pos).copied()
    }

    fn advance(&mut self) {
        self.pos = self.pos.saturating_add(1);
    }

    fn peek_char(&self) -> Option<char> {
        self.text
            .get(self.pos..)
            .and_then(|rest| rest.chars().next())
    }

    fn advance_char(&mut self, ch: char) {
        self.pos = self.pos.saturating_add(ch.len_utf8());
    }

    fn expect_byte(&mut self, expected: u8) -> Result<(), ReadError> {
        match self.peek() {
            Some(found) if found == expected => {
                self.advance();
                Ok(())
            }
            Some(_) => Err(self.error(ErrorKind::UnexpectedCharacter)),
            None => Err(self.error(ErrorKind::UnexpectedEnd)),
        }
    }

    fn expect_bytes(&mut self, expected: &[u8]) -> Result<(), ReadError> {
        for byte in expected {
            self.expect_byte(*byte)?;
        }
        Ok(())
    }

    fn parse_header(&mut self) -> Result<u64, ReadError> {
        for expected in b"rkm" {
            match self.peek() {
                Some(found) if found == *expected => self.advance(),
                _ => return Err(self.error(ErrorKind::BadHeader)),
            }
        }
        let format_start = self.pos;
        while matches!(self.peek(), Some(byte) if byte.is_ascii_digit()) {
            self.advance();
        }
        if self.pos == format_start {
            return Err(self.error(ErrorKind::BadHeader));
        }
        let format_token = self.text.get(format_start..self.pos).unwrap_or("");
        if self.peek() != Some(b' ') {
            return Err(self.error(ErrorKind::BadHeader));
        }
        self.advance();
        if format_token != "1" {
            return Err(self.at(ErrorKind::UnknownFormatVersion, format_start));
        }
        let version_start = self.pos;
        let value_version = self.parse_unsigned().map_err(|error| {
            if error.kind == ErrorKind::IntegerOverflow {
                error
            } else {
                self.at(ErrorKind::BadHeader, version_start)
            }
        })?;
        if self.peek() != Some(b' ') {
            return Err(self.error(ErrorKind::BadHeader));
        }
        self.advance();
        Ok(value_version)
    }

    fn parse_value(&mut self, depth: usize) -> Result<Value, ReadError> {
        let Some(byte) = self.peek() else {
            return Err(self.error(ErrorKind::UnexpectedEnd));
        };
        match byte {
            b't' => {
                self.expect_bytes(b"true")?;
                Ok(Value::Bool(true))
            }
            b'f' => {
                self.expect_bytes(b"false")?;
                Ok(Value::Bool(false))
            }
            b'i' => self.parse_i64(),
            b'u' => {
                self.advance();
                Ok(Value::U64(self.parse_unsigned()?))
            }
            b'"' => Ok(Value::Text(self.parse_text()?)),
            b'[' => self.parse_list(depth),
            b'{' => self.parse_record(depth),
            b'(' => self.parse_variant(depth),
            _ => Err(self.error(ErrorKind::UnexpectedCharacter)),
        }
    }

    fn enter_container(&self, depth: usize) -> Result<(), ReadError> {
        if depth >= MAX_DEPTH {
            Err(self.error(ErrorKind::NestingTooDeep))
        } else {
            Ok(())
        }
    }

    fn parse_unsigned(&mut self) -> Result<u64, ReadError> {
        let start = self.pos;
        let mut value: u64 = 0;
        while let Some(byte) = self.peek() {
            let Some(digit) = char::from(byte).to_digit(10) else {
                break;
            };
            value = value
                .checked_mul(10)
                .and_then(|current| current.checked_add(u64::from(digit)))
                .ok_or(self.at(ErrorKind::IntegerOverflow, start))?;
            self.advance();
        }
        if self.pos == start {
            return Err(if self.peek().is_none() {
                self.error(ErrorKind::UnexpectedEnd)
            } else {
                self.error(ErrorKind::UnexpectedCharacter)
            });
        }
        Ok(value)
    }

    fn parse_i64(&mut self) -> Result<Value, ReadError> {
        let start = self.pos;
        self.advance();
        let negative = if self.peek() == Some(b'-') {
            self.advance();
            true
        } else {
            false
        };
        let magnitude = self.parse_unsigned()?;
        let value = if negative {
            const MIN_MAGNITUDE: u64 = 9_223_372_036_854_775_808;
            if magnitude > MIN_MAGNITUDE {
                return Err(self.at(ErrorKind::IntegerOverflow, start));
            }
            if magnitude == MIN_MAGNITUDE {
                i64::MIN
            } else {
                i64::try_from(magnitude)
                    .ok()
                    .and_then(i64::checked_neg)
                    .ok_or(self.at(ErrorKind::IntegerOverflow, start))?
            }
        } else {
            i64::try_from(magnitude).map_err(|_| self.at(ErrorKind::IntegerOverflow, start))?
        };
        Ok(Value::I64(value))
    }

    fn parse_text(&mut self) -> Result<String, ReadError> {
        self.expect_byte(b'"')?;
        let mut out = String::new();
        loop {
            let Some(byte) = self.peek() else {
                return Err(self.error(ErrorKind::UnexpectedEnd));
            };
            match byte {
                b'"' => {
                    self.advance();
                    return Ok(out);
                }
                b'\\' => {
                    let escape_start = self.pos;
                    self.advance();
                    let Some(escape) = self.peek() else {
                        return Err(self.error(ErrorKind::UnexpectedEnd));
                    };
                    match escape {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            self.advance();
                            out.push(self.parse_unicode_escape(escape_start)?);
                        }
                        _ => return Err(self.at(ErrorKind::BadEscape, escape_start)),
                    }
                    if escape != b'u' {
                        self.advance();
                    }
                }
                _ => {
                    let Some(ch) = self.peek_char() else {
                        return Err(self.error(ErrorKind::UnexpectedEnd));
                    };
                    if needs_unicode_escape(ch) {
                        return Err(self.error(ErrorKind::UnexpectedCharacter));
                    }
                    out.push(ch);
                    self.advance_char(ch);
                }
            }
        }
    }

    fn parse_unicode_escape(&mut self, escape_start: usize) -> Result<char, ReadError> {
        self.expect_byte(b'{')
            .map_err(|_| self.at(ErrorKind::BadEscape, escape_start))?;
        let mut value: u32 = 0;
        let mut digits: u32 = 0;
        loop {
            let Some(byte) = self.peek() else {
                return Err(self.error(ErrorKind::UnexpectedEnd));
            };
            if byte == b'}' {
                self.advance();
                break;
            }
            let Some(digit) = char::from(byte).to_digit(16) else {
                return Err(self.at(ErrorKind::BadEscape, escape_start));
            };
            if digits >= 6 {
                return Err(self.at(ErrorKind::BadEscape, escape_start));
            }
            value = value
                .checked_mul(16)
                .and_then(|current| current.checked_add(digit))
                .ok_or(self.at(ErrorKind::BadEscape, escape_start))?;
            digits = digits.saturating_add(1);
            self.advance();
        }
        if digits == 0 {
            return Err(self.at(ErrorKind::BadEscape, escape_start));
        }
        char::from_u32(value).ok_or(self.at(ErrorKind::BadEscape, escape_start))
    }

    fn parse_list(&mut self, depth: usize) -> Result<Value, ReadError> {
        self.enter_container(depth)?;
        self.advance();
        let mut items = Vec::new();
        if self.peek() == Some(b']') {
            self.advance();
            return Ok(Value::List(items));
        }
        loop {
            items.push(self.parse_value(depth.saturating_add(1))?);
            if self.next_in_container(b']')? {
                return Ok(Value::List(items));
            }
        }
    }

    fn parse_record(&mut self, depth: usize) -> Result<Value, ReadError> {
        self.enter_container(depth)?;
        self.advance();
        let mut fields: Vec<(String, Value)> = Vec::new();
        if self.peek() == Some(b'}') {
            self.advance();
            return Ok(Value::Record(fields));
        }
        loop {
            let key_start = self.pos;
            let name = self.parse_text()?;
            self.expect_byte(b':')?;
            if fields.iter().any(|(existing, _)| existing == &name) {
                return Err(self.at(ErrorKind::DuplicateField, key_start));
            }
            let field_value = self.parse_value(depth.saturating_add(1))?;
            fields.push((name, field_value));
            if self.next_in_container(b'}')? {
                return Ok(Value::Record(fields));
            }
        }
    }

    fn next_in_container(&mut self, close: u8) -> Result<bool, ReadError> {
        match self.peek() {
            Some(b',') => {
                self.advance();
                if self.peek() == Some(close) {
                    return Err(self.error(ErrorKind::UnexpectedCharacter));
                }
                Ok(false)
            }
            Some(found) if found == close => {
                self.advance();
                Ok(true)
            }
            Some(_) => Err(self.error(ErrorKind::UnexpectedCharacter)),
            None => Err(self.error(ErrorKind::UnexpectedEnd)),
        }
    }

    fn parse_variant(&mut self, depth: usize) -> Result<Value, ReadError> {
        self.enter_container(depth)?;
        self.advance();
        let tag = self.parse_text()?;
        self.expect_byte(b':')?;
        let value = self.parse_value(depth.saturating_add(1))?;
        self.expect_byte(b')')?;
        Ok(Value::Variant {
            tag,
            value: Box::new(value),
        })
    }
}
