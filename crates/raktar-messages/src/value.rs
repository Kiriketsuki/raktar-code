#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Bool(bool),
    I64(i64),
    U64(u64),
    Text(String),
    List(Vec<Value>),
    Record(Vec<(String, Value)>),
    Variant { tag: String, value: Box<Value> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    EmptyInput,
    BadHeader,
    UnknownFormatVersion,
    InvalidUtf8,
    UnexpectedEnd,
    UnexpectedCharacter,
    BadEscape,
    IntegerOverflow,
    TrailingInput,
    NestingTooDeep,
    DuplicateField,
    WrongKind,
    MissingField,
    UnknownTag,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WriteError {
    pub kind: ErrorKind,
}

impl WriteError {
    pub(crate) fn new(kind: ErrorKind) -> Self {
        Self { kind }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadError {
    pub kind: ErrorKind,
    pub offset: usize,
}

impl ReadError {
    pub(crate) fn new(kind: ErrorKind, offset: usize) -> Self {
        Self { kind, offset }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValueError {
    pub kind: ErrorKind,
}

impl ValueError {
    pub(crate) fn new(kind: ErrorKind) -> Self {
        Self { kind }
    }
}

fn wrong_kind() -> ValueError {
    ValueError::new(ErrorKind::WrongKind)
}

pub trait ToValue {
    fn to_value(&self) -> Value;
}

pub trait FromValue: Sized {
    fn from_value(value: Value) -> Result<Self, ValueError>;
}

macro_rules! scalar_value {
    ($type:ty, $variant:ident) => {
        impl ToValue for $type {
            fn to_value(&self) -> Value {
                Value::$variant(*self)
            }
        }

        impl FromValue for $type {
            fn from_value(value: Value) -> Result<Self, ValueError> {
                match value {
                    Value::$variant(inner) => Ok(inner),
                    _ => Err(wrong_kind()),
                }
            }
        }
    };
}

scalar_value!(bool, Bool);
scalar_value!(i64, I64);
scalar_value!(u64, U64);

impl ToValue for String {
    fn to_value(&self) -> Value {
        Value::Text(self.clone())
    }
}

impl FromValue for String {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        match value {
            Value::Text(text) => Ok(text),
            _ => Err(wrong_kind()),
        }
    }
}

pub fn record_field<'a>(value: &'a Value, name: &str) -> Result<&'a Value, ValueError> {
    match value {
        Value::Record(fields) => fields
            .iter()
            .find(|(field_name, _)| field_name == name)
            .map(|(_, field_value)| field_value)
            .ok_or(ValueError::new(ErrorKind::MissingField)),
        _ => Err(wrong_kind()),
    }
}

pub fn variant_payload<'a>(value: &'a Value, tag: &str) -> Result<&'a Value, ValueError> {
    match value {
        Value::Variant {
            tag: value_tag,
            value: payload,
        } => {
            if value_tag == tag {
                Ok(payload.as_ref())
            } else {
                Err(ValueError::new(ErrorKind::UnknownTag))
            }
        }
        _ => Err(wrong_kind()),
    }
}
