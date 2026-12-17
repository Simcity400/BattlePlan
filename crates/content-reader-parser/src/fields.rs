
use std::{fmt, io, sync::Arc};

use crate::{
    crt,
    parser::{Item, Value},
};

#[derive(Debug)]
struct ContentError(String);

impl fmt::Display for ContentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ContentError {}

pub fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, ContentError(message.into()))
}

pub fn is_content_error(error: &io::Error) -> bool {
    let mut inner: Option<&(dyn std::error::Error + 'static)> = error
        .get_ref()
        .map(|error| error as &(dyn std::error::Error + 'static));
    while let Some(current) = inner {
        if current.is::<ContentError>() {
            return true;
        }
        inner = if let Some(wrapped) = current.downcast_ref::<io::Error>() {
            wrapped
                .get_ref()
                .map(|error| error as &(dyn std::error::Error + 'static))
        } else if let Some(wrapped) = current.downcast_ref::<Arc<io::Error>>() {
            wrapped
                .get_ref()
                .map(|error| error as &(dyn std::error::Error + 'static))
        } else {
            current.source()
        };
    }
    false
}

pub fn text<'a>(value: &'a Value, what: &str) -> io::Result<&'a str> {
    value
        .scalar_str()
        .ok_or_else(|| invalid(format!("{what} is not a text scalar")))
}

pub fn number(value: &Value, what: &str) -> io::Result<f32> {
    let scalar = text(value, what)?;
    let parsed = crt::scan_f32(scalar.as_bytes())
        .ok_or_else(|| invalid(format!("{what} is not a number: {scalar:?}")))?;
    if !parsed.is_finite() {
        return Err(invalid(format!("{what} is not finite: {scalar:?}")));
    }
    Ok(parsed)
}

pub fn boolean(value: &Value, what: &str) -> io::Result<bool> {
    let scalar = text(value, what)?;
    crate::parser::read_bool(scalar.as_bytes())
        .ok_or_else(|| invalid(format!("{what} is not yes or no: {scalar:?}")))
}

pub fn block<'a>(value: &'a Value, what: &str) -> io::Result<&'a [Item]> {
    value
        .items()
        .ok_or_else(|| invalid(format!("{what} is not a block")))
}

pub fn last<'a>(items: &'a [Item], key: &[u8]) -> Option<&'a Value> {
    items
        .iter()
        .rev()
        .find(|item| item.key.as_deref() == Some(key))
        .map(|item| &item.value)
}

pub fn all<'a>(items: &'a [Item], key: &'a [u8]) -> impl Iterator<Item = &'a Value> {
    items
        .iter()
        .filter(move |item| item.key.as_deref() == Some(key))
        .map(|item| &item.value)
}

pub fn require<'a>(items: &'a [Item], key: &str, what: &str) -> io::Result<&'a Value> {
    last(items, key.as_bytes()).ok_or_else(|| invalid(format!("{what} has no {key}")))
}

pub fn scalar_list(value: &Value, what: &str) -> io::Result<Vec<u32>> {
    let mut list = Vec::new();
    for item in block(value, what)? {
        if item.key.is_some() {
            return Err(invalid(format!("{what} holds a keyed entry")));
        }
        let scalar = item
            .value
            .scalar()
            .ok_or_else(|| invalid(format!("{what} holds a non-scalar entry")))?;
        list.push(crt::scan_i32(scalar).stored().unwrap_or(0) as u32);
    }
    Ok(list)
}

pub fn key_str<'a>(item: &'a Item, what: &str) -> io::Result<&'a str> {
    let key = item
        .key
        .as_deref()
        .ok_or_else(|| invalid(format!("{what} has an unnamed entry")))?;
    std::str::from_utf8(key).map_err(|_| invalid(format!("{what} has a non-UTF-8 key")))
}
