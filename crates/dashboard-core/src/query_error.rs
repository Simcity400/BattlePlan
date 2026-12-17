use std::{fmt, io};

#[derive(Debug)]
struct Refusal(String);

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refusal {}

pub fn refused(text: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::Other, Refusal(text.into()))
}

pub fn duplicate(error: &io::Error) -> io::Error {
    match refusal(error) {
        Some(text) => refused(text),
        None => io::Error::new(error.kind(), error.to_string()),
    }
}

pub fn refusal(error: &io::Error) -> Option<&str> {
    let mut inner: &(dyn std::error::Error + 'static) = error.get_ref()?;
    loop {
        if let Some(refusal) = inner.downcast_ref::<Refusal>() {
            return Some(&refusal.0);
        }
        inner = if let Some(error) = inner.downcast_ref::<io::Error>() {
            error.get_ref()?
        } else if let Some(error) = inner.downcast_ref::<std::sync::Arc<io::Error>>() {
            error.get_ref()?
        } else {
            inner.source()?
        };
    }
}
