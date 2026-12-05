use std::borrow::Cow;

pub fn qualified(tag: &str, key: &str) -> String {
    format!("{tag}_{key}")
}

pub fn chosen<'k>(tag: &str, key: &'k str, defined: impl FnOnce(&str) -> bool) -> Cow<'k, str> {
    let qualified = qualified(tag, key);
    if defined(&qualified) { Cow::Owned(qualified) } else { Cow::Borrowed(key) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_countrys_own_key_is_chosen_when_the_localisation_defines_it_and_the_plain_key_otherwise() {
        assert_eq!(chosen("KRR", "zq_line", |key| key == "KRR_zq_line"), "KRR_zq_line");
        assert_eq!(chosen("MNN", "zq_line", |key| key == "KRR_zq_line"), "zq_line");
        assert_eq!(qualified("KRR", "zq_line"), "KRR_zq_line");
    }
}
