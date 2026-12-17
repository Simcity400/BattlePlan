pub fn victory_point_keys(province: u32, tag: Option<&str>) -> Vec<String> {
    let mut keys = Vec::with_capacity(2);
    if let Some(tag) = tag {
        keys.push(format!("{tag}_VICTORY_POINTS_{province}"));
    }
    keys.push(format!("VICTORY_POINTS_{province}"));
    keys
}
