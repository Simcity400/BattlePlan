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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_design_is_named_by_its_origin_when_one_is_set_and_by_its_creator_otherwise() {
        assert_eq!(naming_country(4, 7), NamingCountry::Origin(7));
        assert_eq!(naming_country(4, 0), NamingCountry::Creator(4));
        assert_eq!(naming_country(4, u32::MAX), NamingCountry::Creator(4), "an origin past i32 reads as negative, so the creator names it");
        assert_eq!(variant_suffix(true, "Mk II"), Some("Mk II"));
        assert_eq!(variant_suffix(true, ""), None);
        assert_eq!(variant_suffix(false, "Mk II"), None);
        assert_eq!(with_suffix("Field rifle", "Mk II"), "Field rifle Mk II");
    }
}
