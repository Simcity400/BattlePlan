
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

use crate::{ResolvedLayers, content::normalize_path};

fn invalid(message: impl Into<String>) -> io::Error {
    content_reader_parser::fields::invalid(message)
}

const STORED: [(char, char); 5] = [
    ('§', '\u{11}'),
    ('@', '\u{12}'),
    ('£', '\u{13}'),
    ('¤', '\u{14}'),
    ('{', '\u{1a}'),
];

fn store(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        match STORED.iter().find(|(from, _)| *from == character) {
            Some(_) if characters.peek() == Some(&character) => {
                characters.next();
                out.push(character);
            }
            Some((_, control)) => out.push(*control),
            None => out.push(character),
        }
    }
    out
}

pub const WITHHELD_TEXT: &str = "\u{2039}withheld\u{203a}";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Localisation {
    pub language: String,
    entries: Entries,
    pub logged: Vec<String>,
    pub refused: Vec<String>,
    pub duplicates: Vec<String>,
    withheld: Vec<(String, String)>,
}

#[derive(Clone)]
enum Entries {
    Read(BTreeMap<String, String>),
    Sorted(Vec<(String, String)>),
    Kept(content_reader_layers::kept::Table),
    Compressed(content_reader_layers::kept::CompressedTable),
}

impl Default for Entries {
    fn default() -> Self {
        Self::Read(BTreeMap::new())
    }
}

impl FromIterator<(String, String)> for Entries {
    fn from_iter<I: IntoIterator<Item = (String, String)>>(entries: I) -> Self {
        Self::Read(entries.into_iter().collect())
    }
}

impl PartialEq for Entries {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().eq(other.iter())
    }
}

impl Eq for Entries {}

impl std::fmt::Debug for Entries {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_map().entries(self.iter()).finish()
    }
}

impl Entries {
    fn get(&self, key: &str) -> Option<&str> {
        match self {
            Self::Read(entries) => entries.get(key).map(String::as_str),
            Self::Sorted(entries) => entries
                .binary_search_by(|(candidate, _)| candidate.as_str().cmp(key))
                .ok()
                .map(|index| entries[index].1.as_str()),
            Self::Kept(table) => table
                .find(key.as_bytes())
                .and_then(|index| table.value(index))
                .and_then(|value| std::str::from_utf8(value).ok()),
            Self::Compressed(table) => table
                .get(key.as_bytes())
                .and_then(|value| std::str::from_utf8(value).ok()),
        }
    }

    fn len(&self) -> usize {
        match self {
            Self::Read(entries) => entries.len(),
            Self::Sorted(entries) => entries.len(),
            Self::Kept(table) => table.len(),
            Self::Compressed(table) => table.len(),
        }
    }

    fn iter(&self) -> Box<dyn Iterator<Item = (&str, &str)> + '_> {
        match self {
            Self::Read(entries) => Box::new(
                entries
                    .iter()
                    .map(|(key, value)| (key.as_str(), value.as_str())),
            ),
            Self::Sorted(entries) => Box::new(
                entries
                    .iter()
                    .map(|(key, value)| (key.as_str(), value.as_str())),
            ),
            Self::Kept(table) => Box::new((0..table.len()).filter_map(move |index| {
                Some((
                    std::str::from_utf8(table.key(index)?).ok()?,
                    std::str::from_utf8(table.value(index)?).ok()?,
                ))
            })),
            Self::Compressed(table) => Box::new(table.iter().filter_map(|(key, value)| {
                Some((
                    std::str::from_utf8(key).ok()?,
                    std::str::from_utf8(value).ok()?,
                ))
            })),
        }
    }

    fn for_each_uncached(&self, mut visit: impl FnMut(&str, &str)) {
        match self {
            Self::Compressed(table) => table.for_each_uncached(|key, value| {
                if let (Ok(key), Ok(value)) = (std::str::from_utf8(key), std::str::from_utf8(value)) {
                    visit(key, value);
                }
            }),
            _ => {
                for (key, value) in self.iter() {
                    visit(key, value);
                }
            }
        }
    }
}

impl Localisation {
    pub fn packed(mut self) -> io::Result<Self> {
        let compressed = match self.entries {
            Entries::Read(entries) => content_reader_layers::kept::CompressedTable::pack(entries.into_iter())?,
            Entries::Sorted(entries) => content_reader_layers::kept::CompressedTable::pack(entries.into_iter())?,
            Entries::Kept(_) | Entries::Compressed(_) => return Ok(self),
        };
        self.entries = Entries::Compressed(compressed);
        Ok(self)
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries.get(key).or_else(|| self.withheld(key).map(|_| WITHHELD_TEXT))
    }

    pub fn withholding(mut self, key: &str, reason: &str) -> Self {
        self.withheld.retain(|(held, _)| held != key);
        self.withheld.push((key.to_owned(), reason.to_owned()));
        self.withheld.sort();
        self
    }

    pub fn withholds_any(&self) -> bool {
        !self.withheld.is_empty()
    }

    pub fn defines(&self, key: &str) -> bool {
        self.entries.get(key).is_some() || (!key.is_empty() && self.withheld.binary_search_by(|(held, _)| held.as_str().cmp(key)).is_ok())
    }

    pub fn reaches_withheld(&self, key: &str) -> bool {
        matches!(self.localise(key.as_bytes()), Err(Unlocalised { cause: Cause::Withheld(_), .. }))
    }

    pub fn withheld(&self, key: &str) -> Option<&str> {
        if key.is_empty() {
            return None;
        }
        if let Ok(at) = self.withheld.binary_search_by(|(held, _)| held.as_str().cmp(key)) {
            return Some(self.withheld[at].1.as_str());
        }
        match self.withheld.first() {
            Some((missed, why)) if missed.is_empty() && self.entries.get(key).is_none() => Some(why.as_str()),
            _ => None,
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.len() == 0 && self.withheld.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.entries.iter()
    }

    pub fn for_each_uncached(&self, visit: impl FnMut(&str, &str)) {
        self.entries.for_each_uncached(visit);
    }

    pub(crate) fn keep_compressed(&self, out: &mut Vec<u8>) -> io::Result<()> {
        use content_reader_layers::kept::{CompressedTable, put_bytes, put_texts};
        put_bytes(out, self.language.as_bytes());
        put_texts(out, &self.logged);
        put_texts(out, &self.refused);
        put_texts(out, &self.duplicates);
        put_withheld(out, &self.withheld);
        match &self.entries {
            Entries::Compressed(table) => table.write(out),
            _ => {
                let entries: Vec<(&str, &str)> = self.iter().collect();
                let table = CompressedTable::pack(
                    entries
                        .into_iter()
                        .map(|(key, value)| (key.as_bytes(), value.as_bytes())),
                )?;
                table.write(out);
            }
        }
        Ok(())
    }

    pub(crate) fn from_kept_compressed(bytes: &[u8], at: usize) -> io::Result<(Self, usize)> {
        let shared = std::sync::Arc::new(bytes[at..].to_vec());
        let mut input = content_reader_layers::kept::Input::new(&shared, 0);
        let language = input.text()?;
        let logged = input.texts()?;
        let refused = input.texts()?;
        let duplicates = input.texts()?;
        let withheld = take_withheld(&mut input)?;
        let (table, end) = content_reader_layers::kept::CompressedTable::read(&shared, input.at())?;
        Ok((
            Self {
                language,
                entries: Entries::Compressed(table),
                logged,
                refused,
                duplicates,
                withheld,
            },
            at + end,
        ))
    }

    pub fn keep(&self, out: &mut Vec<u8>) {
        use content_reader_layers::kept::{Table, put_bytes, put_texts};
        put_bytes(out, self.language.as_bytes());
        put_texts(out, &self.logged);
        put_texts(out, &self.refused);
        put_texts(out, &self.duplicates);
        put_withheld(out, &self.withheld);
        let entries: Vec<(&str, &str)> = self.iter().collect();
        Table::write(
            out,
            entries
                .into_iter()
                .map(|(key, value)| (key.as_bytes(), value.as_bytes())),
        );
    }

    pub fn from_kept(bytes: &std::sync::Arc<Vec<u8>>, at: usize) -> io::Result<(Self, usize)> {
        let mut input = content_reader_layers::kept::Input::new(bytes, at);
        let language = input.text()?;
        let logged = input.texts()?;
        let refused = input.texts()?;
        let duplicates = input.texts()?;
        let withheld = take_withheld(&mut input)?;
        let (table, end) = content_reader_layers::kept::Table::read(bytes, input.at())?;
        Ok((
            Self {
                language,
                entries: Entries::Kept(table),
                logged,
                refused,
                duplicates,
                withheld,
            },
            end,
        ))
    }

    pub fn localise(&self, key: &[u8]) -> Result<String, Unlocalised> {
        self.localise_with(key, &[])
    }

    pub fn localise_with(
        &self,
        key: &[u8],
        arguments: &[(&str, Argument<'_>)],
    ) -> Result<String, Unlocalised> {
        self.localised(key, arguments, false).0
    }

    pub fn localise_with_fallbacks(
        &self,
        key: &[u8],
        arguments: &[(&str, Argument<'_>)],
    ) -> (Result<String, Unlocalised>, Vec<String>) {
        self.localised(key, arguments, true)
    }

    fn localised(
        &self,
        key: &[u8],
        arguments: &[(&str, Argument<'_>)],
        collect_fallbacks: bool,
    ) -> (Result<String, Unlocalised>, Vec<String>) {
        let key = crate::parser::c_string(key);
        if key.is_empty() {
            return (Ok(String::new()), Vec::new());
        }
        let mut output = self.output(key, arguments, collect_fallbacks);
        let mut notes = output.fallbacks.take().unwrap_or_default();
        if collect_fallbacks && !output.cuts.is_empty() {
            notes.insert(format!(
                "localisation {} was cut at the game's output buffer limit",
                String::from_utf8_lossy(key)
            ));
        }
        let text = output.finish().map_err(|cause| Unlocalised {
            key: String::from_utf8_lossy(key).into_owned(),
            cause,
        });
        (text, notes.into_iter().collect())
    }

    pub fn localise_bytes(
        &self,
        key: &[u8],
        arguments: &[(&str, Argument<'_>)],
    ) -> Result<Vec<u8>, Unlocalised> {
        let key = crate::parser::c_string(key);
        let output = self.output(key, arguments, false);
        match output.cause {
            Some(cause) => Err(Unlocalised {
                key: String::from_utf8_lossy(key).into_owned(),
                cause,
            }),
            None => Ok(output.bytes),
        }
    }


    pub fn localise_with_deferred(
        &self,
        key: &[u8],
        arguments: &[(&str, Argument<'_>)],
        deferred: &[&str],
    ) -> Result<Result<String, Unlocalised>, usize> {
        let key = crate::parser::c_string(key);
        if key.is_empty() {
            return Ok(Ok(String::new()));
        }
        let mut out = Output::default();
        self.substitute(key, arguments, 0, &mut out, deferred);
        if let Some(index) = out.required {
            return Err(index);
        }
        Ok(out.finish().map_err(|cause| Unlocalised {
            key: String::from_utf8_lossy(key).into_owned(),
            cause,
        }))
    }

    fn output(
        &self,
        key: &[u8],
        arguments: &[(&str, Argument<'_>)],
        collect_fallbacks: bool,
    ) -> Output {
        let mut out = Output {
            fallbacks: collect_fallbacks.then(BTreeSet::new),
            ..Output::default()
        };
        self.substitute(key, arguments, 0, &mut out, &[]);
        out
    }

    fn substitute(
        &self,
        key: &[u8],
        arguments: &[(&str, Argument<'_>)],
        depth: u32,
        out: &mut Output,
        required_arguments: &[&str],
    ) {
        if depth >= SUBSTITUTION_DEPTH {
            if let Some(fallbacks) = &mut out.fallbacks {
                fallbacks.insert(format!(
                    "localisation {} reached the game's substitution depth limit; text was omitted",
                    String::from_utf8_lossy(key)
                ));
            }
            return;
        }
        if out
            .silent
            .get(key)
            .is_some_and(|&depths| depths & (1 << depth) != 0)
        {
            return;
        }
        let written = out.bytes.len();
        self.expand(key, arguments, depth, out, required_arguments);
        if out.bytes.len() == written && out.required.is_none() {
            *out.silent.entry(key.to_vec()).or_default() |= 1 << depth;
        }
    }

    fn expand(
        &self,
        key: &[u8],
        arguments: &[(&str, Argument<'_>)],
        depth: u32,
        out: &mut Output,
        required_arguments: &[&str],
    ) {
        if let Some(why) = std::str::from_utf8(key).ok().and_then(|key| self.withheld(key)) {
            out.cause.get_or_insert_with(|| Cause::Withheld(why.to_owned()));
            return;
        }
        let Some(text) = std::str::from_utf8(key)
            .ok()
            .and_then(|key| self.get(key))
        else {
            if let Some(fallbacks) = &mut out.fallbacks {
                fallbacks.insert(format!(
                    "localisation {} is missing; {}",
                    String::from_utf8_lossy(key),
                    if depth == 0 {
                        "the key is shown"
                    } else {
                        "the reference is omitted"
                    }
                ));
            }
            if depth == 0 {
                out.copy(key);
            }
            return;
        };
        let text = crate::parser::c_string(text.as_bytes());
        let mut rest = text;
        while !rest.is_empty() {
            let Some(open) = rest.iter().position(|&byte| byte == b'$') else {
                out.copy(rest);
                return;
            };
            let Some(close) = rest[open + 1..]
                .iter()
                .position(|&byte| byte == b'$')
                .map(|at| open + 1 + at)
            else {
                out.copy(rest);
                return;
            };
            if close == open + 1 {
                out.copy(&rest[..close]);
            } else {
                if open != 0 {
                    out.copy(&rest[..open]);
                    if out.full() {
                        return;
                    }
                }
                let operand = &rest[open + 1..close];
                let name = operand.split(|&byte| byte == b'|').next().unwrap();
                if !out.full()
                    && let Some(index) = required_arguments
                        .iter()
                        .position(|required| required.as_bytes() == name)
                {
                    out.required = Some(index);
                    return;
                }
                if !argument(operand, arguments, out) {
                    self.substitute(operand, arguments, depth + 1, out, required_arguments);
                }
            }
            if out.full() {
                return;
            }
            rest = &rest[close + 1..];
        }
    }
}

const SUBSTITUTION_BYTES: usize = 0x1800;
const SUBSTITUTION_DEPTH: u32 = 0x20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Argument<'a> {
    Text(&'a str),
    Int32(i32),
    Float32(u32),
    Fixed5(i64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unlocalised {
    pub key: String,
    pub cause: Cause,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cause {
    CutInsideCharacter,
    NotText,
    Float32Precision { precision: u8 },
    Withheld(String),
}

impl std::fmt::Display for Unlocalised {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "localisation {}", self.key)?;
        match &self.cause {
            Cause::CutInsideCharacter => {
                f.write_str(": the game's 0x1800-byte buffer ends inside a multi-byte character")
            }
            Cause::NotText => f.write_str(": its text is not UTF-8"),
            Cause::Withheld(why) => write!(f, ": {why}"),
            Cause::Float32Precision { precision } => write!(
                f,
                ": Float32 precision {precision} selects an uninitialized native format"
            ),
        }
    }
}

impl std::error::Error for Unlocalised {}

#[derive(Default)]
struct Output {
    bytes: Vec<u8>,
    required: Option<usize>,
    capacity: Option<usize>,
    fallbacks: Option<BTreeSet<String>>,
    silent: BTreeMap<Vec<u8>, u32>,
    cuts: Vec<usize>,
    cause: Option<Cause>,
}

impl Output {
    fn room(&self) -> usize {
        self.capacity.unwrap_or(SUBSTITUTION_BYTES) - self.bytes.len()
    }

    fn full(&self) -> bool {
        self.required.is_some() || self.room() == 0
    }

    fn copy(&mut self, bytes: &[u8]) {
        let taken = bytes.len().min(self.room());
        self.bytes.extend_from_slice(&bytes[..taken]);
        if taken < bytes.len() {
            self.cuts.push(self.bytes.len());
        }
    }

    fn byte(&mut self, byte: u8) {
        self.bytes.push(byte);
    }

    fn snprintf(&mut self, text: &[u8]) -> bool {
        let room = self.room();
        if text.len() < room {
            self.bytes.extend_from_slice(text);
            return true;
        }
        self.bytes.extend_from_slice(&text[..room - 1]);
        self.cuts.push(self.bytes.len());
        self.bytes.push(b' ');
        false
    }

    fn finish(self) -> Result<String, Cause> {
        if let Some(cause) = self.cause {
            return Err(cause);
        }
        String::from_utf8(self.bytes).map_err(|error| {
            let bytes = error.as_bytes();
            let start = error.utf8_error().valid_up_to();
            let cut = self.cuts.iter().any(|&cut| {
                cut > start
                    && std::str::from_utf8(&bytes[start..cut])
                        .is_err_and(|error| error.valid_up_to() == 0 && error.error_len().is_none())
            });
            if cut {
                Cause::CutInsideCharacter
            } else {
                Cause::NotText
            }
        })
    }
}

pub fn format_scripted_variable(value: i64, format: Option<&[u8]>) -> String {
    if let Some(format) = format {
        let mut out = Output {
            capacity: Some(0x3f),
            ..Output::default()
        };
        formatted(Argument::Fixed5(value), format, &mut out);
        if !out.bytes.is_empty() {
            return out.finish().expect("fixed5 formatter writes only ASCII");
        }
    }
    game_base::fixed5::fixed5_to_string(value, -1)
}

pub fn format_argument(value: Argument<'_>, format: &[u8]) -> Result<String, Cause> {
    let mut out = Output::default();
    formatted(value, format, &mut out);
    out.finish()
}

pub fn argument_format<'t>(template: &'t str, name: &str) -> Option<&'t str> {
    let mut rest = template;
    loop {
        let open = rest.find('$')?;
        let close = open + 1 + rest[open + 1..].find('$')?;
        let operand = &rest[open + 1..close];
        let (operand_name, format) = operand.split_once('|').unwrap_or((operand, ""));
        if close > open + 1 && operand_name == name {
            return Some(format);
        }
        rest = &rest[close + 1..];
    }
}

fn argument(operand: &[u8], arguments: &[(&str, Argument<'_>)], out: &mut Output) -> bool {
    if out.full() {
        return false;
    }
    let end = operand
        .iter()
        .position(|&byte| byte == b'|')
        .unwrap_or(operand.len());
    let Some((_, value)) = arguments
        .iter()
        .find(|(name, _)| name.as_bytes() == &operand[..end])
    else {
        return false;
    };
    let format = operand.get(end + 1..).unwrap_or_default();
    formatted(*value, format, out);
    true
}

#[derive(Default)]
struct Directives {
    colour: Option<u8>,
    percent: bool,
    no_multiply: bool,
    metric: bool,
    compact: bool,
    sign: bool,
    minus: bool,
    precision: u8,
    plus: bool,
    upper: bool,
    lower: bool,
    hide_zero: bool,
    trim: bool,
}

impl Directives {
    fn read(format: &[u8]) -> Self {
        let mut read = Self {
            precision: 2,
            ..Self::default()
        };
        for (index, &byte) in format.iter().enumerate() {
            match byte {
                b'%' => {
                    if read.percent && format[index - 1] == b'%' {
                        read.no_multiply = true;
                    }
                    read.percent = true;
                }
                b'*' => read.metric = true,
                b'+' => (read.sign, read.minus) = (true, false),
                b'-' => (read.sign, read.minus) = (true, true),
                b'0'..=b'9' => read.precision = byte - b'0',
                b'=' => read.plus = true,
                b'U' => read.upper = true,
                b'^' => read.compact = true,
                b'_' => read.hide_zero = true,
                b'l' => read.lower = true,
                b'~' => read.trim = true,
                byte if byte.is_ascii_alphabetic() => read.colour = Some(byte),
                _ => (),
            }
        }
        read
    }
}

pub(crate) fn crt_case(byte: u8, upper: bool) -> u8 {
    if upper {
        byte.to_ascii_uppercase()
    } else {
        byte.to_ascii_lowercase()
    }
}

pub fn crt_case_text(text: &str, upper: bool, first_only: bool) -> String {
    let end = text.find('\0').unwrap_or(text.len());
    let changed = if first_only { end.min(1) } else { end };
    let mut bytes = text.as_bytes().to_vec();
    for byte in &mut bytes[..changed] {
        *byte = crt_case(*byte, upper);
    }
    String::from_utf8(bytes).expect("only ASCII bytes change")
}

fn formatted(value: Argument<'_>, format: &[u8], out: &mut Output) {
    let read = Directives::read(format);
    if let Some(colour) = read.colour {
        for byte in [0x11, colour] {
            out.byte(byte);
            if out.full() {
                return;
            }
        }
    }
    let multiplier = if read.no_multiply { 1 } else { 100 };
    let suffixes = if read.metric {
        Some(METRIC)
    } else if read.compact {
        Some(COMPACT)
    } else {
        None
    };
    let (number, positive, negative) = match value {
        Argument::Text(text) => {
            let text = text.split('\0').next().unwrap_or_default();
            if !text.is_empty() {
                let first =
                    (read.upper || read.lower).then(|| crt_case(text.as_bytes()[0], read.upper));
                let start = out.bytes.len();
                out.copy(text.as_bytes());
                if let (Some(first), Some(slot)) = (first, out.bytes.get_mut(start)) {
                    *slot = first;
                }
                if out.full() {
                    return;
                }
            }
            (None, false, false)
        }
        Argument::Int32(value) => {
            let shown = match suffixes {
                Some(suffixes) => scaled(value, suffixes, read.precision),
                None if read.percent => value.wrapping_mul(multiplier).to_string(),
                None => value.to_string(),
            };
            (Some(shown), value > 0, value < 0)
        }
        Argument::Float32(bits) => {
            if read.precision > 6 {
                let cause = Cause::Float32Precision {
                    precision: read.precision,
                };
                if let Some(fallbacks) = &mut out.fallbacks {
                    fallbacks.insert(format!(
                        "Float32 precision {} selects an uninitialized native format; the operand is refused",
                        read.precision
                    ));
                }
                out.cause.get_or_insert(cause);
                return;
            }
            let value = f32::from_bits(bits);
            let shown = if read.percent && !value.is_nan() {
                value * multiplier as f32
            } else {
                value
            };
            (
                Some(float32(shown, read.precision)),
                value > 0.0,
                value < 0.0,
            )
        }
        Argument::Fixed5(value) => {
            let shown = match suffixes {
                Some(suffixes) => {
                    let whole = (value / 100_000) as i32;
                    if whole.wrapping_abs() < 1000 {
                        game_base::fixed5::format_fixed5(value, false, read.precision)
                    } else {
                        scaled(whole, suffixes, read.precision)
                    }
                }
                None => {
                    let shown = if read.percent {
                        i64::from(multiplier).wrapping_mul(value)
                    } else {
                        value
                    };
                    game_base::fixed5::format_fixed5(shown, read.trim, read.precision)
                }
            };
            (Some(shown), value > 0, value < 0)
        }
    };
    if let Some(number) = number
        && (!read.hide_zero || positive || negative)
    {
        let mut text = Vec::new();
        if read.sign {
            text.push(0x11);
            text.push(match (positive || negative, positive == read.minus) {
                (false, _) => b'Y',
                (true, true) => b'R',
                (true, false) => b'G',
            });
        }
        if read.plus && positive {
            text.push(b'+');
        }
        text.extend_from_slice(number.as_bytes());
        if read.percent {
            text.push(b'%');
        }
        if read.sign {
            text.extend_from_slice(b"\x11!");
        }
        if !out.snprintf(&text) {
            return;
        }
    }
    if read.colour.is_some() {
        out.byte(0x11);
        if !out.full() {
            out.byte(b'!');
        }
    }
}

fn float32(value: f32, precision: u8) -> String {
    if value.is_nan() {
        return if value.to_bits() == 0xffc0_0000 {
            "-nan(ind)"
        } else if value.is_sign_negative() {
            "-nan"
        } else {
            "nan"
        }
        .to_owned();
    }
    format!("{:.*}", usize::from(precision), f64::from(value))
}

const METRIC: [&str; 4] = ["", "K", "M", "G"];
const COMPACT: [&str; 4] = ["", "K", "M", "B"];

fn scaled(value: i32, suffixes: [&str; 4], precision: u8) -> String {
    let magnitude = match value.wrapping_neg() {
        negated if negated < 0 => value,
        negated => negated,
    };
    let sign = if value < 0 { "-" } else { "" };
    if magnitude < 1000 {
        return format!("{sign}{magnitude}");
    }
    let mut scale = 1i32;
    let mut power = 0;
    let mut quotient = magnitude as u32;
    loop {
        scale = scale.wrapping_mul(1000);
        power += 1;
        quotient /= 1000;
        if quotient < 1000 {
            break;
        }
    }
    let whole = magnitude / scale;
    let precision = usize::from(precision.min(4));
    if precision < 1 {
        return format!("{sign}{whole}{}", suffixes[power]);
    }
    let remainder = format!("{:0width$}", magnitude % scale, width = 3 * power);
    format!(
        "{sign}{whole}.{}{}",
        &remainder[..precision.min(remainder.len())],
        suffixes[power]
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece<'a> {
    Text(&'a str),
    Colour(char),
    Flag(&'a str),
    Icon(&'a str),
    Control14,
    Control1A(&'a str),
}

impl Piece<'_> {
    pub fn describe(&self) -> String {
        match self {
            Self::Text(_) => "text".into(),
            Self::Colour(code) => format!("the colour code 0x11 {code:?}"),
            Self::Flag(tag) => format!("the inline flag 0x12 {tag:?} (an authored `@`)"),
            Self::Icon(name) => format!("the icon 0x13 {name:?} (an authored `£`)"),
            Self::Control14 => "the control byte 0x14 (an authored `¤`)".into(),
            Self::Control1A(digits) => {
                format!("the control byte 0x1A {digits:?} (an authored `{{`)")
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Plain,
    Scripted,
}

pub fn scripted(text: &str, view: View, offline: bool) -> Result<(String, Option<&'static str>), String> {
    let Some(open) = text.find('[') else {
        return Ok((text.to_owned(), None));
    };
    let closed = text[open + 1..].find(']');
    let country_reason = if offline {
        "recorded country context is unavailable offline"
    } else {
        "this product does not pass that country"
    };
    match (view, closed) {
        (View::Plain, _) => Ok((text.to_owned(), None)),
        (View::Scripted, None) => Ok((String::new(), Some("an unclosed scripted expression; the game omits the text"))),
        (View::Scripted, Some(length)) => Err(format!(
            "the scripted expression {:?}, which the game evaluates for the country the text is shown for, and {country_reason}",
            &text[open..open + length + 2],
        )),
    }
}

pub(crate) const UNRECORDED_NAME: &str = "\u{2039}name\u{203a}";
pub(crate) const UNRECORDED_ADJECTIVE: &str = "\u{2039}adjective\u{203a}";
pub(crate) const UNRECORDED_VALUE: &str = "\u{2039}value\u{203a}";
pub(crate) const UNRECORDED_TEXT: &str = "\u{2039}text\u{203a}";

pub(crate) fn unrecorded_part(expression: &str) -> &'static str {
    let inner = expression.trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
    if inner.starts_with('?') {
        UNRECORDED_VALUE
    } else if inner.contains("getadjective") {
        UNRECORDED_ADJECTIVE
    } else if ["getname", "getleader", "getrulingparty", "getpartyname", "getfactionname"].iter().any(|word| inner.contains(word)) {
        UNRECORDED_NAME
    } else {
        UNRECORDED_TEXT
    }
}

pub fn elide_scripted(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut said = false;
    while let Some(open) = rest.find('[') {
        let close = rest[open..].find(']')?;
        out.push_str(&rest[..open]);
        said |= rest[..open].chars().any(char::is_alphanumeric);
        out.push_str(unrecorded_part(&rest[open..open + close + 1]));
        rest = &rest[open + close + 1..];
    }
    out.push_str(rest);
    let said = said || rest.chars().any(char::is_alphanumeric);
    let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    said.then_some(out)
}

pub fn localised(localisation: &Localisation, key: &str, view: View) -> Result<String, String> {
    localised_with(localisation, key, &[], view)
}

pub fn localised_with(localisation: &Localisation, key: &str, arguments: &[(&str, Argument<'_>)], view: View) -> Result<String, String> {
    let text = localisation.localise_with_fallbacks(key.as_bytes(), arguments).0.map_err(|why| why.to_string())?;
    let (text, _) = scripted(&text, view, false).map_err(|reason| format!("localisation {key} holds {reason}"))?;
    plain_text(&text).map_err(|why| format!("localisation {key} holds {why}"))
}
pub fn plain_text(text: &str) -> Result<String, String> {
    let mut clean = String::new();
    for piece in pieces(text) {
        match piece {
            Piece::Text(text) => clean.push_str(text),
            Piece::Colour(_) | Piece::Icon(_) | Piece::Flag(_) => (),
            Piece::Control14 | Piece::Control1A(_) => {
                return Err(format!(
                    "{}, which plain text cannot show",
                    piece.describe()
                ));
            }
        }
    }
    Ok(clean)
}

pub fn display_text(bytes: &[u8]) -> Result<String, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "is not UTF-8".to_owned())?;
    plain_text(text)
        .map(|text| text.trim().to_owned())
        .map_err(|reason| format!("holds {reason}"))
}

pub fn pieces(text: &str) -> Vec<Piece<'_>> {
    let mut out = Vec::new();
    let mut run = 0;
    let mut at = 0;
    let after = |from: usize, count: usize| {
        text[from..]
            .char_indices()
            .nth(count)
            .map_or(text.len(), |(offset, _)| from + offset)
    };
    while let Some(character) = text[at..].chars().next() {
        let control = at;
        let body = at + character.len_utf8();
        let (piece, next) = match character {
            '\u{11}' => match text[body..].chars().next() {
                Some(code) => (Some(Piece::Colour(code)), body + code.len_utf8()),
                None => (None, body),
            },
            '\u{12}' => {
                let end = after(body, 3);
                (Some(Piece::Flag(&text[body..end])), end)
            }
            '\u{13}' => {
                let mut end = body;
                let mut count = 0;
                let mut next = text.len();
                for (offset, name) in text[body..].char_indices() {
                    if !(name.is_ascii_alphanumeric() || name == '_' || name == '|') {
                        next = body + offset + name.len_utf8();
                        break;
                    }
                    end = body + offset + 1;
                    count += 1;
                    if count == 128 {
                        next = end;
                        break;
                    }
                }
                (Some(Piece::Icon(&text[body..end])), next.max(end))
            }
            '\u{14}' => (Some(Piece::Control14), body),
            '\u{1a}' => {
                let end = after(body, 2);
                (Some(Piece::Control1A(&text[body..end])), end)
            }
            _ => {
                at = body;
                continue;
            }
        };
        if run < control {
            out.push(Piece::Text(&text[run..control]));
        }
        out.extend(piece);
        at = next;
        run = next;
    }
    if run < text.len() {
        out.push(Piece::Text(&text[run..]));
    }
    out
}

impl FromIterator<(String, String)> for Localisation {
    fn from_iter<I: IntoIterator<Item = (String, String)>>(entries: I) -> Self {
        Self {
            entries: entries
                .into_iter()
                .map(|(key, value)| (key, store(&value)))
                .collect(),
            ..Self::default()
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedFile {
    pub entries: Vec<(String, String)>,
    pub logged: Vec<String>,
    pub refused: Vec<String>,
}

#[inline]
fn file_space_ascii(byte: u8) -> bool {
    matches!(byte, b'\t'..=b'\r' | 0x14 | 0x1c..=b' ')
}

#[inline]
fn file_space(character: char) -> bool {
    matches!(character, '\t'..='\r' | '\u{14}' | '\u{1c}'..=' ' | '\u{a0}' | '\u{2007}' | '\u{202f}')
}

#[inline]
fn file_key_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'\'' | b'-' | b'.' | b'_')
}

#[inline]
fn needs_store(text: &str) -> bool {
    text.as_bytes().iter().any(|&b| matches!(b, b'@' | b'{' | 0xC2))
}

fn file_value_str(
    body: &str,
    column: usize,
    line: u32,
    logged: &mut Vec<String>,
    keep: bool,
) -> String {
    let mut decoded = if keep { String::with_capacity(body.len()) } else { String::new() };
    let mut chars = body.chars();
    let mut char_index = 0usize;
    while let Some(character) = chars.next() {
        if character == '\\' {
            if let Some(next) = chars.next() {
                char_index += 1;
                let value = match next {
                    '"' => '"',
                    '\\' => '\\',
                    'n' | 'N' => '\n',
                    't' | 'T' => '\t',
                    other => {
                        logged.push(format!(
                            "{line}: unsupported escape character {} at column {}; escape kept without backslash",
                            other as u32, column + char_index + 1
                        ));
                        other
                    }
                };
                if keep {
                    decoded.push(value);
                }
            } else if keep {
                decoded.push('\\');
            }
        } else if keep {
            decoded.push(character);
        }
        char_index += 1;
    }
    if !keep {
        return String::new();
    }
    let trimmed = decoded.split('\0').next().unwrap_or_default();
    if needs_store(trimmed) {
        store(trimmed)
    } else if trimmed.len() == decoded.len() {
        decoded
    } else {
        trimmed.to_owned()
    }
}

pub fn parse_file(bytes: &[u8], language: &str) -> ParsedFile {
    scan_file(bytes, language, &mut Vec::new())
}

fn scan_file(bytes: &[u8], language: &str, headers: &mut Vec<String>) -> ParsedFile {
    let mut parsed = ParsedFile::default();
    if bytes.is_empty() {
        return parsed;
    }
    let Some(bytes) = bytes.strip_prefix(b"\xef\xbb\xbf") else {
        parsed
            .logged
            .push("1: localisation files require UTF-8 with a leading BOM".into());
        parsed
            .logged
            .push("1: leading UTF-8 BOM is missing; file skipped".into());
        return parsed;
    };
    let mut current: Option<&str> = None;
    let mut keep = false;
    let mut last_text: &str = "";
    let mut rest = bytes;
    let mut number = 0u32;
    while !rest.is_empty() {
        number += 1;
        let end = rest
            .iter()
            .position(|&byte| byte == b'\n')
            .unwrap_or(rest.len());
        let line = &rest[..end];
        rest = rest.get(end + 1..).unwrap_or_default();
        let text = match std::str::from_utf8(line) {
            Ok(text) => {
                last_text = text;
                text
            }
            Err(_) => {
                parsed.logged.push(format!(
                    "{number}: line is not valid UTF-8; previous decoded line reused"
                ));
                last_text
            }
        };
        let bytes_slice = text.as_bytes();
        let mut start_bytes = 0usize;
        let mut start_chars = 0usize;
        while let Some(&b) = bytes_slice.get(start_bytes) {
            if b < 0x80 {
                if !file_space_ascii(b) {
                    break;
                }
                start_bytes += 1;
                start_chars += 1;
            } else {
                let c = text[start_bytes..].chars().next().unwrap();
                if !file_space(c) {
                    break;
                }
                start_bytes += c.len_utf8();
                start_chars += 1;
            }
        }
        if bytes_slice.get(start_bytes) == Some(&b'#') || start_chars == line.len() {
            continue;
        }
        let mut key_end_bytes = start_bytes;
        while let Some(&b) = bytes_slice.get(key_end_bytes) {
            if !file_key_byte(b) {
                break;
            }
            key_end_bytes += 1;
        }
        let key_end_chars = start_chars + (key_end_bytes - start_bytes);
        if key_end_bytes == start_bytes {
            parsed.logged.push(format!(
                "{number}: invalid localisation key at column {}; remainder skipped",
                key_end_chars + 1
            ));
            break;
        }
        if bytes_slice.get(key_end_bytes) != Some(&b':') {
            parsed.logged.push(format!(
                "{number}: key is missing its colon at column {}; remainder skipped",
                key_end_chars + 1
            ));
            break;
        }
        let key_str = &text[start_bytes..key_end_bytes];
        let mut value_start_bytes = key_end_bytes + 1;
        while bytes_slice
            .get(value_start_bytes)
            .is_some_and(u8::is_ascii_digit)
        {
            value_start_bytes += 1;
        }
        while let Some(&b) = bytes_slice.get(value_start_bytes) {
            if b < 0x80 {
                if !file_space_ascii(b) {
                    break;
                }
                value_start_bytes += 1;
            } else {
                let c = text[value_start_bytes..].chars().next().unwrap();
                if !file_space(c) {
                    break;
                }
                value_start_bytes += c.len_utf8();
            }
        }
        if value_start_bytes == text.len() {
            headers.push(key_str.to_owned());
            keep = key_str.strip_prefix("l_") == Some(language);
            current = Some(key_str);
            continue;
        }
        if bytes_slice.get(value_start_bytes) != Some(&b'"') {
            let col = start_chars + text[start_bytes..value_start_bytes].chars().count() + 1;
            parsed.logged.push(format!(
                "{number}: value is missing its opening quote at column {col}; remainder skipped",
            ));
            break;
        }
        if current.is_none() {
            parsed.refused.push(format!("{number}: entry {key_str} precedes any language header; language context is uninitialized and the remainder is refused"));
            break;
        }
        let body_start_bytes = value_start_bytes + 1;
        let body_end_bytes = bytes_slice[body_start_bytes..]
            .iter()
            .rposition(|&b| b == b'"')
            .map_or(body_start_bytes, |rel| body_start_bytes + rel);
        let body = &text[body_start_bytes..body_end_bytes];
        if !body.as_bytes().contains(&b'\\') {
            if keep {
                let trimmed = match body.as_bytes().iter().position(|&b| b == 0) {
                    Some(zero) => &body[..zero],
                    None => body,
                };
                let value = if needs_store(trimmed) {
                    store(trimmed)
                } else {
                    trimmed.to_owned()
                };
                parsed.entries.push((key_str.to_owned(), value));
            }
        } else {
            let body_start_chars = start_chars + text[start_bytes..body_start_bytes].chars().count();
            let value = file_value_str(body, body_start_chars, number, &mut parsed.logged, keep);
            if keep {
                parsed.entries.push((key_str.to_owned(), value));
            }
        }
    }
    parsed
}

fn is_replace(path: impl AsRef<[u8]>) -> bool {
    path.as_ref()
        .split(|byte| *byte == b'/')
        .any(|part| part.eq_ignore_ascii_case(b"replace"))
}

fn load_order(path: impl AsRef<[u8]>, layer: usize) -> (bool, usize, Vec<u8>) {
    let path = path.as_ref();
    (is_replace(path), layer, path.to_vec())
}

fn put_withheld(out: &mut Vec<u8>, withheld: &[(String, String)]) {
    use content_reader_layers::kept::put_texts;
    let (keys, reasons): (Vec<String>, Vec<String>) = withheld.iter().cloned().unzip();
    put_texts(out, &keys);
    put_texts(out, &reasons);
}

fn take_withheld(input: &mut content_reader_layers::kept::Input<'_>) -> io::Result<Vec<(String, String)>> {
    let keys = input.texts()?;
    let reasons = input.texts()?;
    if keys.len() != reasons.len() {
        return Err(invalid("kept localisation withholds texts without their reasons"));
    }
    Ok(keys.into_iter().zip(reasons).collect())
}

pub fn read(layers: &ResolvedLayers, language: &str) -> io::Result<Localisation> {
    let language = carried(layers, language);
    read_with(layers, language, &|bytes| parse_file(bytes, language))
}

pub fn read_packed(layers: &ResolvedLayers, language: &str) -> io::Result<Localisation> {
    let language = carried(layers, language);
    let (mut localisation, map) = read_map(layers, language, &|bytes| parse_file(bytes, language))?;
    let compressed = content_reader_layers::kept::CompressedTable::pack(
        map.into_iter().map(|(key, (_, value))| (key.into_boxed_bytes(), value.into_boxed_bytes())),
    )?;
    localisation.entries = Entries::Compressed(compressed);
    Ok(localisation)
}

static SHARED_LOCALISATION: std::sync::Mutex<
    Vec<([u8; 32], String, std::sync::Weak<Localisation>)>,
> = std::sync::Mutex::new(Vec::new());

pub fn read_shared(
    layers: &ResolvedLayers,
    language: &str,
    build: impl FnOnce(&ResolvedLayers, &str) -> io::Result<Localisation>,
) -> io::Result<std::sync::Arc<Localisation>> {
    let language = carried(layers, language);
    let carried_key = layers.carried_fingerprint();
    if let Some(fp) = carried_key {
        let mut shared = SHARED_LOCALISATION
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        shared.retain(|(_, _, weak)| weak.strong_count() > 0);
        if let Some(existing) = shared
            .iter()
            .find(|(k, lang, _)| *k == fp && lang == language)
            .and_then(|(_, _, weak)| weak.upgrade())
        {
            return Ok(existing);
        }
    }
    let built = layers.retained_product("localisation", 1, language.as_bytes(), |reader| {
        build(reader, language)?.packed()
    })?;
    if let Some(fp) = carried_key {
        let mut shared = SHARED_LOCALISATION
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        shared.retain(|(_, _, weak)| weak.strong_count() > 0);
        if let Some(existing) = shared
            .iter()
            .find(|(k, lang, _)| *k == fp && lang == language)
            .and_then(|(_, _, weak)| weak.upgrade())
        {
            return Ok(existing);
        }
        shared.push((fp, language.to_owned(), std::sync::Arc::downgrade(&built)));
    }
    Ok(built)
}

pub(crate) fn declared_languages(layers: &ResolvedLayers) -> io::Result<Vec<String>> {
    let bytes = layers
        .read(LANGUAGE_LIST)
        .map_err(|error| io::Error::new(error.kind(), format!("{LANGUAGE_LIST}: {error}")))?;
    let mut headers = Vec::new();
    let parsed = scan_file(&bytes, "", &mut headers);
    let mut declared: Vec<String> = Vec::new();
    for header in headers {
        if let Some(name) = header.strip_prefix("l_")
            && !name.is_empty()
            && !declared.iter().any(|known| known == name)
        {
            declared.push(name.to_owned());
        }
    }
    if declared.is_empty() {
        let why = parsed.logged.first().map_or(String::new(), |line| format!(" (line {line})"));
        return Err(invalid(format!("{LANGUAGE_LIST} declares no language{why}")));
    }
    Ok(declared)
}

pub fn selected_language(layers: &ResolvedLayers, requested: Option<&str>) -> io::Result<String> {
    let mut declared = declared_languages(layers)?;
    let entry = |name: &str| requested.and_then(|wanted| wanted.strip_prefix("l_")) == Some(name);
    Ok(match declared.iter().position(|name| entry(name)) {
        Some(at) => declared.swap_remove(at),
        None => declared.swap_remove(0),
    })
}

const LANGUAGE_LIST: &str = "localisation/languages.yml";

fn carried<'a>(layers: &'a ResolvedLayers, language: &'a str) -> &'a str {
    match layers.recorded_language() {
        Some(recorded) if recorded != language => {
            content_reader_layers::content::diagnostics::Diagnostics::note(format!(
                "Text is shown in {recorded}, the language this recording was made in: it carries no {language} text."
            ));
            recorded
        }
        _ => language,
    }
}

fn localisation_files(
    layers: &ResolvedLayers,
    language: &str,
) -> io::Result<Vec<(bool, usize, Vec<u8>)>> {
    if language.is_empty()
        || !language
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
    {
        return Err(invalid(format!("unsupported language name {language:?}")));
    }
    let mut files = Vec::new();
    let unproven = layers.unproven_paths();
    let listed = layers.effective_paths()?.chain(unproven.iter().map(|(path, layer)| (path.as_slice(), *layer)));
    for (path, layer) in listed {
        if path.len() < 17
            || !path[..13].eq_ignore_ascii_case(b"localisation/")
            || !path[path.len() - 4..].eq_ignore_ascii_case(b".yml")
        {
            continue;
        }
        files.push(load_order(path, layer));
    }
    files.sort();
    Ok(files)
}

pub fn observe_files(layers: &ResolvedLayers, language: &str) -> io::Result<()> {
    let language = carried(layers, language);
    let files = localisation_files(layers, language)?;
    let read = content_reader_layers::parallel::map(&files, |(_, layer, path)| {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if layers.unproven_layer(*layer).is_some() {
                return io::Result::Ok(());
            }
            let bytes = layers.read_path(&normalize_path(path)?)?;
            content_reader_layers::content::Generation::release_source(&bytes);
            io::Result::Ok(())
        }))
        .unwrap_or_else(|_| {
            Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Localisation reader worker failed",
            ))
        })
    });
    for result in read {
        result?;
    }
    Ok(())
}

fn read_map(
    layers: &ResolvedLayers,
    language: &str,
    parse: &(dyn Fn(&[u8]) -> ParsedFile + Sync),
) -> io::Result<(Localisation, BTreeMap<Box<str>, (Option<u32>, Box<str>)>)> {
    let files = localisation_files(layers, language)?;
    let mut localisation = Localisation {
        language: language.to_owned(),
        ..Localisation::default()
    };
    let mut map: BTreeMap<Box<str>, (Option<u32>, Box<str>)> = BTreeMap::new();
    let mut unproven: BTreeMap<usize, BTreeSet<Box<str>>> = BTreeMap::new();
    for (chunk_idx, chunk) in files.chunks(16).enumerate() {
        let base_idx = chunk_idx * 16;
        let read = content_reader_layers::parallel::map(chunk, |(_, layer, path)| {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if layers.unproven_layer(*layer).is_some() {
                    let bytes = layers.read_unproven(*layer, &normalize_path(path)?)?;
                    return io::Result::Ok(parse(&bytes));
                }
                let bytes = layers.read_path(&normalize_path(path)?)?;
                let parsed = parse(&bytes);
                content_reader_layers::content::Generation::release_source(&bytes);
                io::Result::Ok(parsed)
            }))
            .unwrap_or_else(|_| {
                Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Localisation reader worker failed",
                ))
            })
        });
        for (offset, ((replace, layer, path), parsed_res)) in chunk.iter().zip(read).enumerate() {
            let file_idx = (base_idx + offset) as u32;
            let parsed = parsed_res?;
            let current = String::from_utf8_lossy(path);
            if layers.unproven_layer(*layer).is_some() {
                unproven.entry(*layer).or_default().extend(parsed.entries.into_iter().map(|(key, _)| key.into_boxed_str()));
                continue;
            }
            for (key, value) in parsed.entries {
                let key = key.into_boxed_str();
                let value = value.into_boxed_str();
                if *replace {
                    match map.get_mut(&key) {
                        Some(slot) => slot.1 = value,
                        None => {
                            map.insert(key, (None, value));
                        }
                    }
                    continue;
                }
                match map.entry(key) {
                    std::collections::btree_map::Entry::Occupied(mut slot) => {
                        if let Some(kept_idx) = slot.get().0 {
                            let kept = String::from_utf8_lossy(&files[kept_idx as usize].2);
                            localisation
                                .duplicates
                                .push(format!("{} {kept} {current}", slot.key()));
                        } else {
                            slot.get_mut().0 = Some(file_idx);
                            slot.get_mut().1 = value;
                        }
                    }
                    std::collections::btree_map::Entry::Vacant(slot) => {
                        slot.insert((Some(file_idx), value));
                    }
                }
            }
            if !parsed.logged.is_empty() {
                localisation
                    .logged
                    .extend(parsed.logged.into_iter().map(|log| format!("{current}:{log}")));
            }
            if !parsed.refused.is_empty() {
                localisation.refused.extend(
                    parsed
                        .refused
                        .into_iter()
                        .map(|refusal| format!("{current}:{refusal}")),
                );
            }
        }
    }
    let reach = layers.unproven_reach();
    for (layer, below, path) in reach.text_copies() {
        let parsed = parse(&layers.read_copy(*below, path)?);
        unproven.entry(*layer).or_default().extend(parsed.entries.into_iter().map(|(key, _)| key.into_boxed_str()));
    }
    let mut withheld = BTreeMap::new();
    for missed in reach.text_misses() {
        use content_reader_layers::content::reach::TextMiss;
        let why = match missed {
            TextMiss::Folder { why } => why,
            TextMiss::File { path, layer, why } => {
                let this_language = layers.read_unproven(layer, path).map_or(true, |bytes| {
                    let mut headers = Vec::new();
                    scan_file(&bytes, language, &mut headers);
                    headers.is_empty() || headers.iter().any(|header| header.strip_prefix("l_") == Some(language))
                });
                if !this_language {
                    continue;
                }
                why
            }
        };
        withheld.entry(String::new()).or_insert_with(|| format!("the text is not recorded: {why}"));
    }
    for (layer, keys) in unproven {
        let name = layers.layers.get(layer).map_or("", |layer| layer.display_name().unwrap_or(&layer.id));
        let why = layers.unproven_layer(layer).unwrap_or_default();
        for key in &keys {
            map.remove(key);
            withheld.entry(key.to_string()).or_insert_with(|| format!("the text {key} is withheld: {name} defines it, and {why}"));
        }
        localisation.refused.push(format!("{} texts that {name} defines are withheld: {why}", keys.len()));
    }
    localisation.withheld = withheld.into_iter().collect();
    Ok((localisation, map))
}

fn read_with(
    layers: &ResolvedLayers,
    language: &str,
    parse: &(dyn Fn(&[u8]) -> ParsedFile + Sync),
) -> io::Result<Localisation> {
    let (mut localisation, map) = read_map(layers, language, parse)?;
    let sorted: Vec<(String, String)> = map
        .into_iter()
        .map(|(key, (_, value))| (key.into_string(), value.into_string()))
        .collect();
    localisation.entries = Entries::Sorted(sorted);
    Ok(localisation)
}

const MEMO_MAGIC: &[u8; 8] = b"HOI4LP\x00\x01";

const PACKED_LOC_VERSION: u32 = 4;

fn packed_cache_key(
    context: &[u8; 32],
    build: (u64, u128),
    language: &str,
) -> content_reader_layers::disk_cache::Digest {
    let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
    hasher.update_str("localisation/packed/v2");
    hasher.update_fixed(context);
    hasher.update_u64(build.0);
    hasher.update_fixed(&build.1.to_le_bytes());
    hasher.update_str(language);
    hasher.finish()
}

fn packed_path(layers: &ResolvedLayers, cache_dir: &std::path::Path) -> std::path::PathBuf {
    let saved = layers.saved_in(cache_dir);
    if layers.recorded_cache_digest() == layers.context_digest() {
        saved.entry("localisation", "packed")
    } else {
        saved.recorded_entry("localisation", "packed")
    }
}

fn load_packed_localisation(
    layers: &ResolvedLayers,
    cache_dir: &std::path::Path,
    key: content_reader_layers::disk_cache::Digest,
) -> Option<Localisation> {
    let path = packed_path(layers, cache_dir);
    layers.cached_entry_at(&path, PACKED_LOC_VERSION, key, |arc, offset| {
        let (loc, end) = Localisation::from_kept_compressed(arc, offset).ok()?;
        (end == arc.len()).then_some(loc)
    })
}

fn save_packed_localisation(
    layers: &ResolvedLayers,
    cache_dir: &std::path::Path,
    key: content_reader_layers::disk_cache::Digest,
    witnesses: &content_reader_layers::disk_cache::Witnesses,
    loc: &Localisation,
) {
    let path = packed_path(layers, cache_dir);
    let mut payload = Vec::new();
    if loc.keep_compressed(&mut payload).is_ok() {
        content_reader_layers::disk_cache::write_witnessed(path, PACKED_LOC_VERSION, key, witnesses, &payload);
    }
}

pub fn read_cached(
    layers: &ResolvedLayers,
    language: &str,
    cache_dir: &std::path::Path,
) -> io::Result<Localisation> {
    let language = carried(layers, language);
    let Some((program, build)) = build().filter(|_| !cache_dir.as_os_str().is_empty()) else {
        return read(layers, language);
    };
    let build = *build;
    let context = layers.recorded_cache_digest();
    let use_packed = context != [0u8; 32] && !layers.shows_visual_mods();
    let packed_key = use_packed.then(|| packed_cache_key(&context, build, language));
    if let Some(key) = packed_key {
        if let Some(hit) = load_packed_localisation(layers, cache_dir, key) {
            return Ok(hit);
        }
        let (built, witnesses) = layers.witnessed(|layers| read(layers, language));
        let packed = built?.packed()?;
        save_packed_localisation(layers, cache_dir, key, &witnesses, &packed);
        return Ok(packed);
    }
    let path = cache_dir.join(format!("localisation-{language}-{program}.bin"));
    let memo = std::fs::read(&path)
        .ok()
        .and_then(|bytes| decode_memo(&bytes, build, language))
        .unwrap_or_default();
    let used = std::sync::Mutex::new(BTreeMap::<[u8; 32], Option<ParsedFile>>::new());
    let localisation = read_with(layers, language, &|bytes| {
        let digest = *blake3::hash(bytes).as_bytes();
        let kept = memo.get(&digest).cloned();
        let parsed = kept.clone().unwrap_or_else(|| parse_file(bytes, language));
        let mut used = used.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let entry = used.entry(digest).or_default();
        if kept.is_none() {
            *entry = Some(parsed.clone());
        }
        parsed
    })?;
    let used = used
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if used.values().any(Option::is_some) || used.len() != memo.len() {
        let kept: BTreeMap<[u8; 32], ParsedFile> = used
            .into_iter()
            .filter_map(|(digest, parsed)| {
                Some((digest, parsed.or_else(|| memo.get(&digest).cloned())?))
            })
            .collect();
        let _ = write_memo(&path, build, language, &kept);
    }
    Ok(localisation)
}

fn build() -> Option<&'static (String, (u64, u128))> {
    static BUILD: std::sync::OnceLock<Option<(String, (u64, u128))>> = std::sync::OnceLock::new();
    BUILD
        .get_or_init(|| {
            let executable = std::env::current_exe().ok()?;
            let program = executable.file_stem()?.to_str()?.to_owned();
            let metadata = executable.metadata().ok()?;
            let modified = metadata
                .modified()
                .ok()?
                .duration_since(std::time::UNIX_EPOCH)
                .ok()?;
            Some((program, (metadata.len(), modified.as_nanos())))
        })
        .as_ref()
}

fn put_text(out: &mut Vec<u8>, text: &str) {
    out.extend((text.len() as u64).to_le_bytes());
    out.extend(text.as_bytes());
}

fn put_texts(out: &mut Vec<u8>, texts: &[String]) {
    out.extend((texts.len() as u64).to_le_bytes());
    for text in texts {
        put_text(out, text);
    }
}

fn write_memo(
    path: &std::path::Path,
    build: (u64, u128),
    language: &str,
    kept: &BTreeMap<[u8; 32], ParsedFile>,
) -> io::Result<()> {
    let mut out = Vec::new();
    out.extend(MEMO_MAGIC);
    out.extend(build.0.to_le_bytes());
    out.extend(build.1.to_le_bytes());
    put_text(&mut out, language);
    out.extend((kept.len() as u64).to_le_bytes());
    for (digest, parsed) in kept {
        out.extend(digest);
        out.extend((parsed.entries.len() as u64).to_le_bytes());
        for (key, value) in &parsed.entries {
            put_text(&mut out, key);
            put_text(&mut out, value);
        }
        put_texts(&mut out, &parsed.logged);
        put_texts(&mut out, &parsed.refused);
    }
    let checksum = *blake3::hash(&out).as_bytes();
    out.extend(checksum);
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let temporary = path.with_extension(format!(
        "{}-{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::write(&temporary, &out)
        .and_then(|()| std::fs::rename(&temporary, path))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&temporary);
        })
}

fn decode_memo(
    bytes: &[u8],
    build: (u64, u128),
    language: &str,
) -> Option<std::collections::HashMap<[u8; 32], ParsedFile>> {
    struct Input<'a>(&'a [u8]);
    impl<'a> Input<'a> {
        fn take(&mut self, length: usize) -> Option<&'a [u8]> {
            let (head, rest) = self.0.split_at_checked(length)?;
            self.0 = rest;
            Some(head)
        }
        fn count(&mut self, least: usize) -> Option<usize> {
            let count = usize::try_from(u64::from_le_bytes(self.take(8)?.try_into().ok()?)).ok()?;
            (count <= self.0.len() / least.max(1)).then_some(count)
        }
        fn text(&mut self) -> Option<String> {
            let length = self.count(1)?;
            String::from_utf8(self.take(length)?.to_vec()).ok()
        }
        fn texts(&mut self) -> Option<Vec<String>> {
            let count = self.count(8)?;
            (0..count).map(|_| self.text()).collect()
        }
    }
    let (payload, checksum) = bytes.split_at_checked(bytes.len().checked_sub(32)?)?;
    if blake3::hash(payload).as_bytes() != checksum {
        return None;
    }
    let mut input = Input(payload);
    if input.take(MEMO_MAGIC.len())? != MEMO_MAGIC
        || u64::from_le_bytes(input.take(8)?.try_into().ok()?) != build.0
        || u128::from_le_bytes(input.take(16)?.try_into().ok()?) != build.1
        || input.text()? != language
    {
        return None;
    }
    let count = input.count(32)?;
    let mut memo = std::collections::HashMap::with_capacity(count);
    for _ in 0..count {
        let digest: [u8; 32] = input.take(32)?.try_into().ok()?;
        let entries = input.count(16)?;
        let entries = (0..entries)
            .map(|_| Some((input.text()?, input.text()?)))
            .collect::<Option<Vec<_>>>()?;
        let parsed = ParsedFile {
            entries,
            logged: input.texts()?,
            refused: input.texts()?,
        };
        memo.insert(digest, parsed);
    }
    input.0.is_empty().then_some(memo)
}

pub fn icon_lookup(name: &str) -> ([Vec<u8>; 2], Option<i32>) {
    let (stem, suffix) = match name.split_once('|') {
        Some((stem, suffix)) => (stem, Some(suffix)),
        None => (name, None),
    };
    let frame = suffix.map(|suffix| {
        let mut value: i32 = 0;
        for byte in suffix.bytes() {
            if !byte.is_ascii_digit() {
                return 0;
            }
            value = value.wrapping_mul(10).wrapping_add(i32::from(byte - b'0'));
        }
        if value < 0 { 0 } else { value - 1 }
    });
    (
        [format!("GFX_{stem}").into_bytes(), stem.as_bytes().to_vec()],
        frame,
    )
}

impl localisation_lookup::Lookup for Localisation {
    fn defines(&self, key: &str) -> bool {
        Localisation::defines(self, key)
    }
    fn withheld(&self, key: &str) -> Option<&str> {
        Localisation::withheld(self, key)
    }
    fn is_empty(&self) -> bool {
        Localisation::is_empty(self)
    }
    fn localise(&self, key: &[u8]) -> Result<String, String> {
        Localisation::localise(self, key).map_err(|why| why.to_string())
    }
    fn localise_texts(
        &self,
        key: &[u8],
        texts: &[(&str, &str)],
        deferred: &[&str],
    ) -> Result<Result<String, String>, usize> {
        let arguments: Vec<_> = texts.iter().map(|&(name, value)| (name, Argument::Text(value))).collect();
        Localisation::localise_with_deferred(self, key, &arguments, deferred).map(|text| text.map_err(|why| why.to_string()))
    }
}
