
use crate::parser::c_string;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub enum Token {
    Rejected,
    Name(Vec<u8>),
}

impl Token {
    pub fn register(name: &[u8]) -> Self {
        match name.first() {
            None | Some(b'0'..=b'9' | b'-') => Self::Rejected,
            Some(_) => Self::Name(name.to_ascii_lowercase()),
        }
    }

    pub fn c_str(text: &[u8]) -> Self {
        Self::register(c_string(text))
    }

    pub fn existing(name: &[u8], registered: &[Token]) -> Option<Self> {
        match Self::register(c_string(name)) {
            Self::Rejected => Some(Self::Rejected),
            token if registered.contains(&token) => Some(token),
            _ => None,
        }
    }

    pub fn is_rejected(&self) -> bool {
        matches!(self, Self::Rejected)
    }

    pub fn key(&self) -> String {
        match self {
            Self::Rejected => "\0".to_owned(),
            Self::Name(name) => String::from_utf8_lossy(name).into_owned(),
        }
    }
}

pub fn first<'a, T>(entries: impl IntoIterator<Item = (&'a Token, T)>, token: &Token) -> Option<T> {
    entries
        .into_iter()
        .find_map(|(entry, value)| (entry == token).then_some(value))
}
