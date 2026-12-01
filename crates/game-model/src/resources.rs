pub fn name_key(token: &str) -> String {
    let end = token.find('\0').unwrap_or(token.len());
    let (cased, kept) = token.split_at(end);
    format!("PRODUCTION_MATERIALS_{}{kept}", cased.to_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::name_key;

    #[test]
    fn a_resource_is_named_by_the_interface_key_of_its_token_in_capitals() {
        assert_eq!(name_key("zz_ore"), "PRODUCTION_MATERIALS_ZZ_ORE");
        assert_eq!(name_key("Mixed9"), "PRODUCTION_MATERIALS_MIXED9");
        assert_eq!(name_key("é_x"), "PRODUCTION_MATERIALS_é_X", "only ASCII letters change case, as the game's C runtime does");
        assert_eq!(name_key("ab\0cd"), "PRODUCTION_MATERIALS_AB\0cd", "the game stops changing case at a NUL");
    }
}
