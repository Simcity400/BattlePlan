#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NamingCountry {
    Origin(u32),
    Creator(u32),
}

pub fn naming_country(creator_link: u32, origin_link: u32) -> NamingCountry {
    if (origin_link as i32) >= 1 { NamingCountry::Origin(origin_link) } else { NamingCountry::Creator(creator_link) }
}

pub fn variant_suffix(append_variant_name: bool, variant_name: &str) -> Option<&str> {
    (append_variant_name && !variant_name.is_empty()).then_some(variant_name)
}

pub fn with_suffix(base: &str, suffix: &str) -> String {
    format!("{base} {suffix}")
}
