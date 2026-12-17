
use crate::crt::{Scanned, scan_i32, scan_i64};

pub use game_base::fixed5::{fixed5_percent, fixed5_to_string, format_fixed5};

pub fn script_fixed5(bytes: &[u8]) -> Option<i64> {
    let bytes = crate::parser::c_string(bytes);
    let whole = match scan_i64(bytes) {
        Scanned::Stored(value) => value,
        Scanned::End => 0,
        Scanned::NoMatch => return None,
    };
    let Some(dot) = bytes.iter().position(|byte| *byte == b'.') else {
        return Some(whole.wrapping_mul(100_000));
    };
    let mut fraction = [b'0'; 5];
    let suffix = &bytes[dot + 1..];
    let copied = suffix.len().min(5);
    fraction[..copied].copy_from_slice(&suffix[..copied]);
    let start = fraction.iter().position(|byte| *byte != b'0').unwrap_or(5);
    let mut part = match scan_i64(&fraction[start..]) {
        Scanned::Stored(value) => value,
        Scanned::End | Scanned::NoMatch => 0,
    };
    if whole < 0 {
        part = part.wrapping_neg();
    }
    let raw = whole.wrapping_mul(100_000).wrapping_add(part);
    Some(if whole == 0 && bytes.first() == Some(&b'-') {
        raw.wrapping_neg()
    } else {
        raw
    })
}

pub fn authored_fixed5(bytes: &[u8]) -> std::io::Result<i64> {
    let bytes = if let Some(dot) = bytes.iter().position(|byte| *byte == b'.')
        && bytes.len() > dot + 6
        && bytes[dot + 1..].iter().all(u8::is_ascii_digit)
    {
        &bytes[..dot + 6]
    } else {
        bytes
    };
    Ok(crate::parser::decimal::Decimal::parse(bytes)?.raw)
}

pub fn decimal_fixed5(bytes: &[u8]) -> i64 {
    let bytes = crate::parser::c_string(bytes);
    let whole = atoll(bytes);
    let start = bytes
        .iter()
        .position(|byte| *byte == b'.')
        .map_or(bytes.len(), |dot| dot + 1);
    let mut fraction = 0_u64;
    let mut places = 0_u64;
    for byte in &bytes[start..] {
        places += 1;
        let digit = i64::from(*byte as i8) - 0x30;
        fraction = (digit as u64).wrapping_add(fraction.wrapping_mul(10));
    }
    if places <= 4 {
        for _ in places..5 {
            fraction = fraction.wrapping_mul(10);
        }
    }
    if (bytes.first() == Some(&b'-') && whole == 0) || whole < 0 {
        fraction = fraction.wrapping_neg();
    }
    let part = if (fraction.wrapping_mul(100_000) as i64) < -0x7fff_ffff_ffff_fffe {
        0xffff_ffff
    } else {
        (fraction.wrapping_mul(10_000_000_000) as i64).wrapping_div(10_000_000_000)
    };
    whole.wrapping_mul(100_000).wrapping_add(part)
}

pub fn decimal_i32(bytes: &[u8]) -> i32 {
    let bytes = crate::parser::c_string(bytes);
    atoll(bytes).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

fn atoll(bytes: &[u8]) -> i64 {
    let mut cursor = 0;
    while bytes
        .get(cursor)
        .is_some_and(|byte| matches!(byte, b' ' | b'\t'..=b'\r'))
    {
        cursor += 1;
    }
    let negative = bytes.get(cursor) == Some(&b'-');
    if matches!(bytes.get(cursor), Some(b'+' | b'-')) {
        cursor += 1;
    }
    let mut magnitude = 0_u64;
    while let Some(digit) = bytes.get(cursor).filter(|byte| byte.is_ascii_digit()) {
        magnitude = magnitude
            .saturating_mul(10)
            .saturating_add(u64::from(digit - b'0'));
        cursor += 1;
    }
    let bound = i64::MAX as u64 + u64::from(negative);
    let signed = magnitude.min(bound);
    if negative {
        (signed as i64).wrapping_neg()
    } else {
        signed as i64
    }
}

pub fn parse_fixed5_string(bytes: &[u8]) -> i64 {
    let whole = atoll(bytes);
    let after = bytes
        .iter()
        .position(|byte| *byte == b'.')
        .map_or(&[][..], |dot| &bytes[dot + 1..]);
    let mut fraction = after.iter().fold(0_i64, |fraction, byte| {
        fraction
            .wrapping_mul(10)
            .wrapping_add(i64::from(*byte as i8) - 0x30)
    });
    if after.len() <= 4 {
        for _ in after.len()..5 {
            fraction = fraction.wrapping_mul(10);
        }
    }
    if (bytes.first() == Some(&b'-') && whole == 0) || whole < 0 {
        fraction = fraction.wrapping_neg();
    }
    let part = if fraction.wrapping_mul(100_000) < -0x7fff_ffff_ffff_fffe {
        0xffff_ffff
    } else {
        fraction.wrapping_mul(10_000_000_000) / 10_000_000_000
    };
    whole.wrapping_mul(100_000).wrapping_add(part)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntOperand {
    Integer(i32),
    Unreadable,
    Constant(i64),
    Empty,
    Scoped,
}

pub fn int_operand(text: &[u8], quoted: bool) -> IntOperand {
    if crate::parser::number_token(text, quoted) {
        return match scan_i32(text) {
            Scanned::Stored(value) => IntOperand::Integer(value),
            Scanned::End => IntOperand::Integer(0),
            Scanned::NoMatch => IntOperand::Unreadable,
        };
    }
    if text.is_empty() {
        IntOperand::Empty
    } else if text.iter().all(|byte| b"-+0123456789.".contains(byte)) {
        IntOperand::Constant(parse_fixed5_string(text))
    } else {
        IntOperand::Scoped
    }
}
