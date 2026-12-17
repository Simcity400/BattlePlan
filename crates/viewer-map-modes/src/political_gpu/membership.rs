use super::Province;
use std::collections::HashMap;

pub(super) fn areas(
    region_of: &[u32],
    provinces: &[Province],
    retained: Option<(&HashMap<u32, usize>, &[u64])>,
) -> HashMap<u32, u64> {
    if let Some((keys, areas)) = retained {
        return keys
            .iter()
            .filter_map(|(&key, &slot)| (key != 0).then_some((key, areas[slot])))
            .collect();
    }
    let mut areas = HashMap::new();
    for (province, &key) in region_of.iter().enumerate() {
        if key != 0 {
            *areas.entry(key).or_default() += provinces[province].pixels;
        }
    }
    areas
}
