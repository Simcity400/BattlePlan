use scene_marks::{Key, Painted};
use scene_style::{ColourRole, Tokens};

use crate::chrome_host::Paint;

pub fn probing(tokens: &Tokens, paints: &[Paint]) -> Tokens {
    let roles: Vec<ColourRole> = paints.iter().filter_map(|paint| match paint {
        Paint::Role(role) => Some(*role),
        Paint::Series(_) => None,
    }).collect();
    let series: Vec<usize> = paints.iter().filter_map(|paint| match paint {
        Paint::Series(slot) => Some(*slot),
        Paint::Role(_) => None,
    }).collect();
    tokens.probing(&roles, &series)
}

pub fn used(live: &[Painted], probe: &[Painted]) -> Vec<Key> {
    scene_marks::repainted(live, probe)
}

pub fn merged(uses: impl IntoIterator<Item = crate::chrome_host::Use>) -> Vec<crate::chrome_host::Use> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for one in uses {
        let r = one.rect;
        if seen.insert([r.min.x, r.min.y, r.max.x, r.max.y].map(|v| v.round() as i64)) {
            out.push(one);
        }
    }
    out
}

pub use chrome_controls::scene::roles_drawing as candidates;

pub fn resolve(candidates: &[ColourRole], mut repaints: impl FnMut(ColourRole) -> bool) -> Option<ColourRole> {
    match candidates {
        [] => None,
        [one] => Some(*one),
        many => many.iter().copied().find(|role| repaints(*role)),
    }
}
