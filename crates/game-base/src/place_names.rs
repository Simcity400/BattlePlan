pub fn victory_point_keys(province: u32, tag: Option<&str>) -> Vec<String> {
    let mut keys = Vec::with_capacity(2);
    if let Some(tag) = tag {
        keys.push(format!("{tag}_VICTORY_POINTS_{province}"));
    }
    keys.push(format!("VICTORY_POINTS_{province}"));
    keys
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_victory_point_is_named_first_by_its_owners_own_key_then_by_the_shared_key() {
        assert_eq!(victory_point_keys(812, Some("QZX")), ["QZX_VICTORY_POINTS_812", "VICTORY_POINTS_812"]);
        assert_eq!(victory_point_keys(812, None), ["VICTORY_POINTS_812"]);
    }
}
