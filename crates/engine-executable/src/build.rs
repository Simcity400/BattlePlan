use crate::availability::{Verified, Withheld};

pub use engine_build::*;

pub const FIXED_MODIFIER_GAP: u32 = 0x29a;

pub(crate) fn version_banner(read_only_data: &[&[u8]]) -> Verified<String> {
    let mut found = None;
    for data in read_only_data {
        for at in memchr::memmem::find_iter(data, b" v") {
            let start = data[..at].iter().rposition(|&byte| byte == 0).map_or(0, |nul| nul + 1);
            let Some(length) = data[start..].iter().position(|&byte| byte == 0) else {
                continue;
            };
            let text = &data[start..start + length];
            if is_banner(text, at - start) {
                if found.replace(text).is_some_and(|previous| previous != text) {
                    return Err(Withheld::new(
                        "game version text",
                        "the executable holds more than one version-shaped string",
                    ));
                }
            }
        }
    }
    let text = found.ok_or_else(|| {
        Withheld::new(
            "game version text",
            "the executable holds no version-shaped string",
        )
    })?;
    Ok(String::from_utf8(text.to_vec()).expect("banner shape is ASCII"))
}

fn is_banner(text: &[u8], separator: usize) -> bool {
    let (title, version) = (&text[..separator], &text[separator + 2..]);
    if title.len() > 64
        || !title.first().is_some_and(u8::is_ascii_uppercase)
        || !title.iter().all(|&byte| byte.is_ascii_alphabetic() || byte == b' ')
    {
        return false;
    }
    let parts: Vec<_> = version.split(|&byte| byte == b'.').collect();
    let Some((build, numbers)) = parts.split_last() else {
        return false;
    };
    numbers.len() >= 3
        && numbers
            .iter()
            .all(|part| !part.is_empty() && part.len() <= 4 && part.iter().all(u8::is_ascii_digit))
        && (1..=8).contains(&build.len())
        && build.iter().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(byte))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_text_is_the_one_banner_shaped_string() {
        let data: &[u8] = b"\0x v1\0Synthetic Label v2.31.4.0.9af3\0lower v1.2.3.ab\0Two v1.2\0";
        assert_eq!(
            version_banner(&[data]).unwrap(),
            "Synthetic Label v2.31.4.0.9af3"
        );
        assert_eq!(
            version_banner(&[data, b"\0Other Label v2.31.4.0.9af4\0"])
                .unwrap_err()
                .reason,
            "the executable holds more than one version-shaped string"
        );
        assert!(version_banner(&[b"\0Title v1.2.zz\0"]).is_err());
    }
}
