use std::borrow::Cow;

pub fn qualified(tag: &str, key: &str) -> String {
    format!("{tag}_{key}")
}

pub fn chosen<'k>(tag: &str, key: &'k str, defined: impl FnOnce(&str) -> bool) -> Cow<'k, str> {
    let qualified = qualified(tag, key);
    if defined(&qualified) { Cow::Owned(qualified) } else { Cow::Borrowed(key) }
}
