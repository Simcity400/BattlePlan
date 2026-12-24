use std::fmt::{Display, Write as _};

pub struct Tell {
    pub out: String,
    only: Option<Vec<String>>,
    full: bool,
}

pub fn digest(text: &str) -> u64 {
    digest_of(text.as_bytes())
}

pub fn digest_of(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |held, &byte| (held ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3))
}

impl Tell {
    pub fn new(options: &[String]) -> Self {
        let only = word_behind(options, "--only").map(|names| names.split(',').map(str::to_owned).collect());
        Self { out: String::new(), only, full: options.iter().any(|word| word == "--full") }
    }

    pub fn topic(&mut self, at: &str, name: &str, lines: impl FnOnce(&mut Lines)) {
        if self.only.as_ref().is_some_and(|only| !only.iter().any(|one| one == name)) {
            return;
        }
        let mut said = Lines::default();
        lines(&mut said);
        writeln!(self.out, "{at} {name} {} {:016x}", said.count, digest(&said.text)).unwrap();
        if self.full {
            self.out.push_str(&said.text);
        }
    }
}

#[derive(Default)]
pub struct Lines {
    text: String,
    count: u64,
}

impl Lines {
    pub fn say(&mut self, line: impl AsRef<str>) {
        self.text.push_str("  ");
        self.text.push_str(line.as_ref());
        self.text.push('\n');
        self.count += 1;
    }
}

pub fn word_behind<'a>(options: &'a [String], name: &str) -> Option<&'a str> {
    let at = options.iter().position(|word| word == name)?;
    options.get(at + 1).map(String::as_str)
}

pub fn answer<T: Display, E: Display>(held: &Result<T, E>) -> String {
    match held {
        Ok(value) => value.to_string(),
        Err(why) => format!("!{why}"),
    }
}

pub fn yes<E: Display>(held: &Result<bool, E>) -> String {
    match held {
        Ok(value) => bit(*value).to_owned(),
        Err(why) => format!("!{why}"),
    }
}

pub fn bit(held: bool) -> &'static str {
    if held { "1" } else { "0" }
}

pub fn maybe<T: Display>(held: Option<T>) -> String {
    held.map_or_else(|| "-".to_owned(), |value| value.to_string())
}

pub fn answered<T: Display, E: Display>(held: &Result<Option<T>, E>) -> String {
    match held {
        Ok(value) => maybe(value.as_ref()),
        Err(why) => format!("!{why}"),
    }
}

pub fn list<T: Display>(held: impl IntoIterator<Item = T>) -> String {
    let mut text = String::new();
    for value in held {
        if !text.is_empty() {
            text.push(' ');
        }
        write!(text, "{value}").unwrap();
    }
    text
}

pub fn text(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, byte| {
        write!(out, "{byte:02x}").unwrap();
        out
    })
}

pub fn mix(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

pub fn made(a: u64, b: u64) -> u64 {
    mix(mix(a.wrapping_add(0x9e37_79b9_7f4a_7c15)) ^ b.wrapping_mul(0x9e37_79b9_7f4a_7c15))
}
