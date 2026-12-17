use crate::invalid;
use replay_data::{
    rows::{LexicalTokenRow, TableId, TableRows, TableSchema, column, mask, tables},
    scope::CaptureMode,
};
use replay_frame::frame::{HourFrame, Rowset, TableView};
use std::{collections::BTreeMap, io};

pub enum Available<'a, T: TableSchema> {
    Complete(&'a [T::Row]),
    Truncated { rows: &'a [T::Row], missing: u32 },
    Unavailable { reason: &'a str },
    NotRecorded { mode: CaptureMode },
}

impl<'a, T: TableSchema> Available<'a, T> {
    pub fn rows(&self) -> &'a [T::Row] {
        match self {
            Available::Complete(rows) | Available::Truncated { rows, .. } => rows,
            Available::Unavailable { .. } | Available::NotRecorded { .. } => &[],
        }
    }

    pub fn is_complete(&self) -> bool {
        matches!(self, Available::Complete(_))
    }
}

pub fn country_slot(
    links: &Available<'_, tables::CountryLinks>,
    country: u32,
) -> Result<Option<u32>, String> {
    if country == 0 {
        return Ok(None);
    }
    if let Some(link) = links.rows().iter().find(|link| link.id == country) {
        return Ok(Some(link.canonical_slot));
    }
    Err(match links {
        Available::Complete(_) => format!("country {country} has no country links row"),
        Available::Truncated { missing, .. } => format!(
            "the country links table is truncated this hour ({missing} rows not reached) and holds no row for country {country}"
        ),
        Available::Unavailable { reason } => format!(
            "the country links table is unavailable this hour ({reason}), so country {country} is unresolved"
        ),
        Available::NotRecorded { mode } => format!(
            "the country links table is not recorded in a {mode} recording, so country {country} is unresolved"
        ),
    })
}

pub fn rows<T: TableSchema>(
    frame: &dyn replay_frame::frame::DecodedSource,
) -> io::Result<Available<'_, T>> {
    match frame.view(T::ID.index()) {
        TableView::Complete(rows) => Ok(Available::Complete(typed::<T>(rows)?)),
        TableView::Truncated { rows, missing } => Ok(Available::Truncated {
            rows: typed::<T>(rows)?,
            missing: *missing,
        }),
        TableView::Unavailable { reason } => Ok(Available::Unavailable { reason }),
        TableView::NotRecorded { mode } => Ok(Available::NotRecorded { mode: *mode }),
    }
}

pub fn rows_fields<T: TableSchema>(
    frame: &dyn replay_frame::frame::DecodedSource,
    fields: u64,
) -> io::Result<Available<'_, T>> {
    replay_frame::frame::reading(fields, || rows::<T>(frame))
}

#[derive(Clone, Copy)]
pub struct TokenNames<'a> {
    rows: Rowset<'a, LexicalTokenRow>,
    complete: bool,
}

impl std::fmt::Debug for TokenNames<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenNames")
            .field("rows", &self.rows.len())
            .field("complete", &self.complete)
            .finish()
    }
}

const LITERAL: u64 = mask::<LexicalTokenRow>(&["literal"]);
const LITERAL_COLUMN: usize = column::<LexicalTokenRow>("literal");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenError {
    Rejected,
    Absent(u32),
    Missing(u32),
    NotText(u32),
}

impl std::fmt::Display for TokenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Rejected => write!(f, "token 0 stands for every key the lexer rejects"),
            Self::Absent(token) => write!(f, "token {token} is not in lexical tokens"),
            Self::Missing(token) => {
                write!(f, "token {token} is among lexical tokens' missing rows")
            }
            Self::NotText(token) => write!(f, "token {token} is not spelled as text"),
        }
    }
}

impl<'a> TokenNames<'a> {
    pub fn new(frame: &'a dyn replay_frame::frame::RecordedSource) -> io::Result<Self> {
        if matches!(
            frame.lexical_status(),
            replay_frame::frame::OperandStatus::WrongLayout
                | replay_frame::frame::OperandStatus::TruncatedWrongLayout(_)
        ) {
            return Err(invalid(format!("{} holds rows of another kind", TableId::LexicalTokens.words())));
        }
        let rows = frame.lexical_rows();
        if !rows.is_sorted_by(|a, b| a.token < b.token) {
            return Err(invalid(format!("{} are not in order", TableId::LexicalTokens.words())));
        }
        Ok(Self {
            rows: Rowset::Decoded(rows.as_slice()),
            complete: frame.lexical_status().is_complete(),
        })
    }

    pub fn new_in(frame: HourFrame<'a>) -> io::Result<Self> {
        if let Some(decoded) = frame.decoded() {
            return Self::new(decoded.decoded_frame());
        }
        Ok(Self {
            rows: frame.held::<tables::LexicalTokens>(LITERAL),
            complete: frame.status(TableId::LexicalTokens).is_complete(),
        })
    }

    pub fn from_rows(rows: &'a [LexicalTokenRow], complete: bool) -> Self {
        Self {
            rows: Rowset::Decoded(rows),
            complete,
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (u32, &'a str)> + '_ {
        self.rows
            .keys()
            .zip(self.rows.texts(|row| &row.literal, LITERAL_COLUMN))
            .filter_map(|(token, literal)| {
                let token = token as u32;
                let name = std::str::from_utf8(literal.ok()?).ok()?;
                (token != 0 && !name.contains('\0')).then_some((token, name))
            })
    }

    pub fn iter_matching<'s>(&'s self, keys: &'s TokenKeys) -> impl Iterator<Item = (u32, &'a str)> + 's {
        self.rows
            .keys()
            .zip(self.rows.texts(|row| &row.literal, LITERAL_COLUMN))
            .filter_map(|(token, literal)| {
                let token = token as u32;
                if token == 0 {
                    return None;
                }
                let bytes = literal.ok()?;
                if !keys.may_match_bytes(bytes) {
                    return None;
                }
                let name = std::str::from_utf8(bytes).ok()?;
                (!name.contains('\0')).then_some((token, name))
            })
    }
    pub fn tokens_of<const N: usize>(&self, keys: [&str; N]) -> [Result<Option<u32>, String>; N] {
        #[derive(Clone, Copy)]
        enum Found {
            None,
            One(u32),
            Two(u32, u32),
        }
        let mut found = [Found::None; N];
        for (token, name) in self.iter() {
            for (key, found) in keys.iter().zip(&mut found) {
                if name.eq_ignore_ascii_case(key) {
                    *found = match *found {
                        Found::None => Found::One(token),
                        Found::One(first) => Found::Two(first, token),
                        two => two,
                    };
                }
            }
        }
        std::array::from_fn(|index| match found[index] {
            Found::None => Ok(None),
            Found::One(token) => Ok(Some(token)),
            Found::Two(first, second) => Err(format!(
                "{} folds to several tokens: {first}, {second} and perhaps more",
                keys[index]
            )),
        })
    }

    pub fn name(&self, token: u32) -> Result<&'a str, TokenError> {
        if token == 0 {
            return Err(TokenError::Rejected);
        }
        let literal = match self
            .rows
            .text(u128::from(token), |row| &row.literal, LITERAL_COLUMN)
        {
            Ok(Some(literal)) => literal,
            Ok(None) => {
                return Err(if self.complete {
                    TokenError::Absent(token)
                } else {
                    TokenError::Missing(token)
                });
            }
            Err(_) => return Err(TokenError::NotText(token)),
        };
        std::str::from_utf8(literal)
            .ok()
            .filter(|name| !name.contains('\0'))
            .ok_or(TokenError::NotText(token))
    }
}

pub type Refusals = BTreeMap<String, usize>;

pub fn refuse(refusals: &mut Refusals, reason: String) {
    *refusals.entry(reason).or_default() += 1;
}

pub use crate::triggers::fold_token;

#[derive(Clone, Debug)]
pub struct TokenKeys {
    folded: BTreeMap<String, Vec<String>>,
    min_len: usize,
    max_len: usize,
    len_mask: u128,
    first_lower: [bool; 256],
}

impl Default for TokenKeys {
    fn default() -> Self {
        Self {
            folded: BTreeMap::new(),
            min_len: usize::MAX,
            max_len: 0,
            len_mask: 0,
            first_lower: [false; 256],
        }
    }
}

impl TokenKeys {
    pub fn new<'k>(keys: impl IntoIterator<Item = &'k String>) -> Self {
        let mut folded = BTreeMap::<String, Vec<String>>::new();
        let mut min_len = usize::MAX;
        let mut max_len = 0usize;
        let mut len_mask = 0u128;
        let mut first_lower = [false; 256];
        for key in keys {
            let low = fold_token(key);
            let bytes = low.as_bytes();
            let len = bytes.len();
            if len < min_len {
                min_len = len;
            }
            if len > max_len {
                max_len = len;
            }
            if len < 128 {
                len_mask |= 1u128 << len;
            }
            if let Some(&b) = bytes.first() {
                first_lower[b as usize] = true;
            }
            folded.entry(low).or_default().push(key.clone());
        }
        Self {
            folded,
            min_len,
            max_len,
            len_mask,
            first_lower,
        }
    }

    pub fn resolve(&self, spelling: &str) -> Result<Option<&str>, String> {
        match self.keys(spelling) {
            [] => Ok(None),
            [key] => Ok(Some(key)),
            keys => Err(format!(
                "token {spelling} names several content keys: {}",
                keys.join(", ")
            )),
        }
    }

    pub fn ambiguous(&self) -> impl Iterator<Item = &[String]> {
        self.folded
            .values()
            .map(Vec::as_slice)
            .filter(|keys| keys.len() > 1)
    }

    #[inline]
    pub fn may_match_bytes(&self, bytes: &[u8]) -> bool {
        let len = bytes.len();
        if len < self.min_len
            || len > self.max_len
            || (len < 128 && (self.len_mask & (1u128 << len)) == 0)
        {
            return false;
        }
        bytes.first().is_none_or(|&b| self.first_lower[b.to_ascii_lowercase() as usize])
    }

    pub fn keys(&self, spelling: &str) -> &[String] {
        let bytes = spelling.as_bytes();
        let len = bytes.len();
        if !self.may_match_bytes(bytes) {
            return &[];
        }
        if !bytes.iter().any(u8::is_ascii_uppercase) {
            return self.folded.get(spelling).map_or(&[], Vec::as_slice);
        }
        if len <= 128 {
            let mut buf = [0u8; 128];
            for (dst, &src) in buf[..len].iter_mut().zip(bytes) {
                *dst = src.to_ascii_lowercase();
            }
            if let Ok(lowered) = std::str::from_utf8(&buf[..len]) {
                return self.folded.get(lowered).map_or(&[], Vec::as_slice);
            }
        }
        self.folded
            .get(&fold_token(spelling))
            .map_or(&[], Vec::as_slice)
    }
}

fn typed<T: TableSchema>(rows: &TableRows) -> io::Result<&[T::Row]> {
    rows.rows::<T>().ok_or_else(|| {
        invalid(format!("{} holds rows of another kind", T::ID.words()))
    })
}
