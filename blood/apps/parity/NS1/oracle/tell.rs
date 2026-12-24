//! Any value of the engine as text, one thing a line, made from what `{:?}` writes, so that no field can be forgotten.
//!
//! A line is `LABEL VALUE` behind one space for each level it lies below another. The label is the field's name in Rust, or the place in a list, from 0.
//! - a struct: its label alone, its fields one level below; a tuple likewise, with places for labels
//! - a list or a set: how many, then on the same line the numbers when it holds nothing but numbers, else each below; a map: how many, then below each entry `key` and `value`
//! - bonuses (`Factors`): how many are not 0, then below each of those with the game's name for it
//! - a case of an enum: its name; one plain value it holds stands behind it, anything else below; so an `Option` is `None` or `Some 3`
//! - a range: both ends
//! - a text: as it is up to the end of the line, with `\\`, `\n` and `\r` for a backslash and the ends of lines

use game_naval::factors::Factor;
use std::fmt::{Debug, Write as _};

enum Node<'a> {
    Plain(&'a str),
    Text(String),
    List(Vec<Node<'a>>),
    Map(Vec<(Node<'a>, Node<'a>)>),
    Case(&'a str, Vec<Node<'a>>),
    Fields(Vec<(&'a str, Node<'a>)>),
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Reader<'a> {
    fn next(&self) -> u8 {
        self.text.as_bytes().get(self.at).copied().unwrap_or(0)
    }

    fn takes(&mut self, wanted: &str) -> bool {
        let there = self.text[self.at..].starts_with(wanted);
        if there {
            self.at += wanted.len();
        }
        there
    }

    fn needs(&mut self, wanted: &str) {
        assert!(self.takes(wanted), "{wanted:?} is missing before {:?}", self.text[self.at..].chars().take(80).collect::<String>());
    }

    fn while_in(&mut self, held: impl Fn(u8) -> bool) -> &'a str {
        let from = self.at;
        while held(self.next()) {
            self.at += 1;
        }
        &self.text[from..self.at]
    }

    fn quoted(&mut self) -> String {
        self.needs("\"");
        let mut out = String::new();
        loop {
            let one = self.text[self.at..].chars().next().expect("a text ends");
            self.at += one.len_utf8();
            match one {
                '"' => return out,
                '\\' => {
                    let escaped = self.next();
                    self.at += 1;
                    match escaped {
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'0' => out.push('\0'),
                        b'u' => {
                            self.needs("{");
                            let code = self.while_in(|byte| byte.is_ascii_hexdigit());
                            out.push(u32::from_str_radix(code, 16).ok().and_then(char::from_u32).expect("an escaped character"));
                            self.needs("}");
                        }
                        other => out.push(char::from(other)),
                    }
                }
                _ => out.push(one),
            }
        }
    }

    fn row(&mut self, end: &str) -> Vec<Node<'a>> {
        let mut held = Vec::new();
        while !self.takes(end) {
            held.push(self.node());
            let _ = self.takes(", ") || self.takes(",");
        }
        held
    }

    fn node(&mut self) -> Node<'a> {
        match self.next() {
            b'"' => Node::Text(self.quoted()),
            b'[' => {
                self.at += 1;
                Node::List(self.row("]"))
            }
            b'(' => {
                self.at += 1;
                Node::Case("", self.row(")"))
            }
            b'{' => {
                self.at += 1;
                self.braces()
            }
            b'-' | b'+' | b'.' | b'0'..=b'9' => Node::Plain(self.while_in(|byte| matches!(byte, b'-' | b'+' | b'.' | b'0'..=b'9' | b'e' | b'E'))),
            _ => {
                let name = self.while_in(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b':'));
                assert!(!name.is_empty(), "nothing to read at {:?}", self.text[self.at..].chars().take(80).collect::<String>());
                if self.takes("(") {
                    return Node::Case(name, self.row(")"));
                }
                if !self.takes(" { ") {
                    return Node::Case(name, Vec::new());
                }
                let mut fields = Vec::new();
                while !self.takes(" }") {
                    let field = self.while_in(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
                    self.needs(": ");
                    fields.push((field, self.node()));
                    let _ = self.takes(", ");
                }
                Node::Fields(fields)
            }
        }
    }

    fn braces(&mut self) -> Node<'a> {
        let (mut keys, mut entries) = (Vec::new(), Vec::new());
        while !self.takes("}") {
            let first = self.node();
            if self.takes(": ") {
                entries.push((first, self.node()));
            } else {
                keys.push(first);
            }
            let _ = self.takes(", ");
        }
        if entries.is_empty() { Node::List(keys) } else { Node::Map(entries) }
    }
}

impl Node<'_> {
    /// What stands on the label's own line, when the whole value fits there.
    fn plain(&self) -> Option<String> {
        match self {
            Self::Plain(held) => Some(held.replace("..", " ")),
            Self::Text(held) => Some(held.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "\\r")),
            Self::Case(name, held) if held.is_empty() => Some((*name).to_owned()),
            Self::Case(name, held) if held.len() == 1 && matches!(held[0], Self::Plain(_) | Self::Text(_)) && *name != "Factors" => Some(format!("{name} {}", held[0].plain()?)),
            _ => None,
        }
    }

    fn write(&self, out: &mut String, depth: usize, label: &str) {
        let line = |out: &mut String, rest: &str| {
            out.extend(std::iter::repeat_n(' ', depth));
            out.push_str(label);
            if !rest.is_empty() {
                out.push(' ');
                out.push_str(rest);
            }
            out.push('\n');
        };
        if let Some(held) = self.plain() {
            return line(out, &held);
        }
        match self {
            Self::List(held) if held.iter().all(|one| matches!(one, Self::Plain(_))) => {
                let mut row = held.len().to_string();
                for one in held {
                    row.push(' ');
                    row.push_str(&one.plain().unwrap_or_default());
                }
                line(out, &row);
            }
            Self::List(held) => {
                line(out, &held.len().to_string());
                below(out, depth, held);
            }
            Self::Map(held) => {
                line(out, &held.len().to_string());
                for (key, value) in held {
                    key.write(out, depth + 1, "key");
                    value.write(out, depth + 1, "value");
                }
            }
            Self::Fields(held) => {
                line(out, "");
                for (name, value) in held {
                    value.write(out, depth + 1, name);
                }
            }
            Self::Case("Factors", held) => {
                let Some(Self::List(values)) = held.first() else { unreachable!("bonuses are one list") };
                assert_eq!(values.len(), Factor::ALL.len(), "every bonus has a name");
                let there: Vec<_> = Factor::ALL.iter().zip(values).filter(|(_, value)| !matches!(value, Self::Plain("0"))).collect();
                line(out, &there.len().to_string());
                for (factor, value) in there {
                    value.write(out, depth + 1, factor.name());
                }
            }
            Self::Case(name, held) => {
                line(out, name);
                below(out, depth, held);
            }
            Self::Plain(_) | Self::Text(_) => unreachable!("a plain value stands on its line"),
        }
    }
}

fn below(out: &mut String, depth: usize, held: &[Node<'_>]) {
    for (at, one) in held.iter().enumerate() {
        one.write(out, depth + 1, &at.to_string());
    }
}

pub fn lines(label: &str, value: &impl Debug) -> String {
    let mut text = String::new();
    write!(text, "{value:?}").expect("writing to a String cannot fail");
    let mut reader = Reader { text: &text, at: 0 };
    let node = reader.node();
    assert_eq!(reader.at, text.len(), "the whole value is read");
    let mut out = String::with_capacity(text.len());
    node.write(&mut out, 0, label);
    out
}

/// FNV-1a over 64 bits, over the bytes of a text.
pub fn digest(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |held, byte| (held ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3))
}
